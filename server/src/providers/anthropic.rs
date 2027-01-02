//! Anthropic Organization Cost Report adapter.
//!
//! Official endpoint:
//! `GET https://api.anthropic.com/v1/organizations/cost_report`
//!
//! Requires an Organization **Admin API Key** (`sk-ant-admin-...`) sent via
//! `x-api-key` along with `anthropic-version: 2023-06-01`.
//!
//! **Critical unit convention:** Anthropic returns `amount` as a decimal string
//! in **USD cents** (lowest currency units, e.g. `"1234.50"` = `$12.345 USD`),
//! so every entry is divided by `100.0`.
//!
//! Because Anthropic has no public endpoint for remaining prepaid credit
//! balance, this adapter reports month-to-date USD spend (`used`), today's UTC
//! spend (`usage_24h_usd`), and per-model breakdown (`model_usage`). When
//! `config_json.monthly_budget` (USD) is set, `limit_total` and
//! `remaining = (budget - used).max(0.0)` are computed from it.
//!
//! There is deliberately **no** `base_url` override. See
//! `docs/provider-research.md` §14.2.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, SecondsFormat, TimeZone, Utc};
use serde_json::{Map, Value};

use super::{
    apply_rate_limit, as_amount, extract_token_split, parse_rate_limit_headers, safe_sub,
    sanitize_error_text, ModelUsage, NormalizedSnapshot, ProviderError, RateLimitInfo, Unit,
};

const BASE_URL: &str = "https://api.anthropic.com";
const COST_REPORT_PATH: &str = "/v1/organizations/cost_report";
const USAGE_REPORT_PATH: &str = "/v1/organizations/usage_report/messages";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const MAX_PAGES: usize = 20;

const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "anthropic";
const MODELS_KEY: &str = "llm_stats_models";

const FORBIDDEN_HINT: &str =
    "Anthropic Organization Admin API key (sk-ant-admin-...) is required for /v1/organizations/cost_report";

#[derive(Debug, Clone, Default)]
struct AnthropicConfig {
    monthly_budget: Option<f64>,
    workspace_id: Option<String>,
}

impl AnthropicConfig {
    fn from_value(config: &Value) -> Result<Self, ProviderError> {
        let monthly_budget = match config.get("monthly_budget") {
            None | Some(Value::Null) => None,
            Some(val) => {
                let amount = as_amount(val).ok_or_else(|| {
                    ProviderError::Config(
                        "config_json.monthly_budget must be a positive number".to_string(),
                    )
                })?;
                if !amount.is_finite() || amount <= 0.0 {
                    return Err(ProviderError::Config(
                        "config_json.monthly_budget must be greater than 0".to_string(),
                    ));
                }
                Some(amount)
            }
        };

        let workspace_id = match config.get("workspace_id") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            }
            Some(other) => {
                return Err(ProviderError::Config(format!(
                    "config_json.workspace_id must be a string, got {other}"
                )));
            }
        };

        Ok(Self {
            monthly_budget,
            workspace_id,
        })
    }
}

struct MonthBounds {
    start: DateTime<Utc>,
    next_start: DateTime<Utc>,
    today_start: DateTime<Utc>,
}

fn month_bounds_utc(now: DateTime<Utc>) -> Result<MonthBounds, ProviderError> {
    let start_of_month = Utc
        .with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
        .single()
        .ok_or_else(|| ProviderError::InvalidResponse("invalid UTC month start".to_string()))?;

    let (next_year, next_month) = if now.month() == 12 {
        let ny = now
            .year()
            .checked_add(1)
            .ok_or_else(|| ProviderError::InvalidResponse("year overflow".to_string()))?;
        (ny, 1)
    } else {
        (now.year(), now.month() + 1)
    };
    let start_of_next_month = Utc
        .with_ymd_and_hms(next_year, next_month, 1, 0, 0, 0)
        .single()
        .ok_or_else(|| ProviderError::InvalidResponse("invalid next UTC month".to_string()))?;

    let start_of_today = Utc
        .with_ymd_and_hms(now.year(), now.month(), now.day(), 0, 0, 0)
        .single()
        .ok_or_else(|| ProviderError::InvalidResponse("invalid UTC day start".to_string()))?;

    Ok(MonthBounds {
        start: start_of_month,
        next_start: start_of_next_month,
        today_start: start_of_today,
    })
}

fn build_cost_url(
    base_url: &str,
    starting_at: &str,
    ending_at: &str,
    next_page: Option<&str>,
) -> Result<String, ProviderError> {
    let mut url = reqwest::Url::parse(&format!("{base_url}{COST_REPORT_PATH}"))
        .map_err(|err| ProviderError::Config(format!("invalid Anthropic URL: {err}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("starting_at", starting_at);
        pairs.append_pair("ending_at", ending_at);
        pairs.append_pair("bucket_width", "1d");
        pairs.append_pair("limit", "31");
        if let Some(page) = next_page {
            pairs.append_pair("page", page);
        }
    }
    Ok(url.into())
}

fn build_usage_report_url(
    base_url: &str,
    starting_at: &str,
    ending_at: &str,
    next_page: Option<&str>,
) -> Result<String, ProviderError> {
    let mut url = reqwest::Url::parse(&format!("{base_url}{USAGE_REPORT_PATH}"))
        .map_err(|err| ProviderError::Config(format!("invalid Anthropic usage URL: {err}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("starting_at", starting_at);
        pairs.append_pair("ending_at", ending_at);
        pairs.append_pair("bucket_width", "1d");
        pairs.append_pair("limit", "31");
        if let Some(page) = next_page {
            pairs.append_pair("page", page);
        }
    }
    Ok(url.into())
}

/// Best-effort fetch of today's input/output tokens from the usage report.
///
/// The cost report only exposes billed USD amounts, so token counts come from
/// the sibling messages usage report. A failure here never hides a valid cost
/// reading.
async fn fetch_today_tokens(
    client: &reqwest::Client,
    base_url: &str,
    token: &str,
    cfg: &AnthropicConfig,
    starting_at: &str,
    ending_at: &str,
    today_start: DateTime<Utc>,
) -> Result<Option<(Option<i64>, Option<i64>)>, ProviderError> {
    let mut total_input: Option<i64> = None;
    let mut total_output: Option<i64> = None;
    let mut next_page: Option<String> = None;

    for _ in 0..MAX_PAGES {
        let url = build_usage_report_url(base_url, starting_at, ending_at, next_page.as_deref())?;
        let (page, _) = get_anthropic_json(client, &url, token).await?;

        let Some(buckets) = page.get("data").and_then(Value::as_array) else {
            let split = extract_token_split(&page);
            if split.0.is_some() || split.1.is_some() {
                return Ok(Some(split));
            }
            return Ok(None);
        };

        for bucket in buckets {
            let is_today = bucket
                .get("starting_at")
                .and_then(Value::as_str)
                .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
                .is_some_and(|dt| dt.with_timezone(&Utc) >= today_start);
            if !is_today {
                continue;
            }
            let Some(results) = bucket.get("results").and_then(Value::as_array) else {
                continue;
            };
            for result in results {
                if let Some(filter_ws) = cfg.workspace_id.as_deref() {
                    let row_ws = result
                        .get("workspace_id")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if row_ws != filter_ws {
                        continue;
                    }
                }
                let (input, output) = extract_token_split(result);
                if let Some(value) = input {
                    total_input = Some(total_input.unwrap_or(0).saturating_add(value));
                }
                if let Some(value) = output {
                    total_output = Some(total_output.unwrap_or(0).saturating_add(value));
                }
            }
        }

        let has_more = page
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let cursor = page
            .get("next_page")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if has_more {
            if let Some(c) = cursor {
                next_page = Some(c);
                continue;
            }
        }
        break;
    }

    if total_input.is_none() && total_output.is_none() {
        Ok(None)
    } else {
        Ok(Some((total_input, total_output)))
    }
}

async fn get_anthropic_json(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
) -> Result<(Value, Option<RateLimitInfo>), ProviderError> {
    let response = client
        .get(url)
        .header("x-api-key", api_key)
        .header("anthropic-version", ANTHROPIC_VERSION)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await?;

    let status = response.status();
    let rate_limit = parse_rate_limit_headers(response.headers());
    let body = response.text().await?;

    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(ProviderError::Unauthorized);
    }
    if status == reqwest::StatusCode::FORBIDDEN {
        return Err(ProviderError::Config(FORBIDDEN_HINT.to_string()));
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(ProviderError::RateLimited);
    }
    if !status.is_success() {
        return Err(ProviderError::HttpStatus {
            status: status.as_u16(),
            body: sanitize_error_text(&body, 300),
        });
    }

    let value = serde_json::from_str(&body).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "{error} while parsing {}",
            sanitize_error_text(&body, 200)
        ))
    })?;
    Ok((value, rate_limit))
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    let cfg = AnthropicConfig::from_value(config)?;
    fetch_with_base(client, BASE_URL, secret, &cfg, Utc::now()).await
}

async fn fetch_with_base(
    client: &reqwest::Client,
    base_url: &str,
    secret: &str,
    cfg: &AnthropicConfig,
    now: DateTime<Utc>,
) -> Result<NormalizedSnapshot, ProviderError> {
    let token = secret.trim();
    if token.is_empty() {
        return Err(ProviderError::Config(
            "an Anthropic Admin API key (sk-ant-admin-...) is required".to_string(),
        ));
    }

    let bounds = month_bounds_utc(now)?;
    let starting_at = bounds.start.to_rfc3339_opts(SecondsFormat::Secs, true);
    let ending_at = bounds.next_start.to_rfc3339_opts(SecondsFormat::Secs, true);

    let mut all_buckets = Vec::new();
    let mut next_page: Option<String> = None;
    let mut rate_limit: Option<RateLimitInfo> = None;

    for _ in 0..MAX_PAGES {
        let url = build_cost_url(base_url, &starting_at, &ending_at, next_page.as_deref())?;
        let (page, page_rate_limit) = get_anthropic_json(client, &url, token).await?;
        if page_rate_limit.is_some() {
            rate_limit = page_rate_limit;
        }

        let buckets = page.get("data").and_then(Value::as_array).ok_or_else(|| {
            ProviderError::InvalidResponse(
                "Anthropic cost_report response missing data array".to_string(),
            )
        })?;
        all_buckets.extend(buckets.iter().cloned());

        let has_more = page
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let cursor = page
            .get("next_page")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        if has_more {
            if let Some(c) = cursor {
                next_page = Some(c);
                continue;
            }
        }
        break;
    }

    let token_split = match fetch_today_tokens(
        client,
        base_url,
        token,
        cfg,
        &starting_at,
        &ending_at,
        bounds.today_start,
    )
    .await
    {
        Ok(split) => split,
        Err(error) => {
            tracing::debug!(%error, provider = "anthropic", "usage report endpoint failed");
            None
        }
    };

    let mut snapshot = normalize_buckets(
        &all_buckets,
        cfg,
        bounds.next_start,
        bounds.today_start,
        token_split,
    )?;
    apply_rate_limit(&mut snapshot, rate_limit);
    Ok(snapshot)
}

fn normalize_buckets(
    buckets: &[Value],
    cfg: &AnthropicConfig,
    next_month_start: DateTime<Utc>,
    today_start: DateTime<Utc>,
    token_split: Option<(Option<i64>, Option<i64>)>,
) -> Result<NormalizedSnapshot, ProviderError> {
    let mut total_usd = 0.0_f64;
    let mut today_usd = 0.0_f64;
    let mut models: BTreeMap<String, f64> = BTreeMap::new();

    for bucket in buckets {
        let is_today = bucket
            .get("starting_at")
            .and_then(Value::as_str)
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .is_some_and(|dt| dt.with_timezone(&Utc) >= today_start);

        let Some(results) = bucket.get("results").and_then(Value::as_array) else {
            continue;
        };

        for result in results {
            if let Some(filter_ws) = cfg.workspace_id.as_deref() {
                let row_ws = result
                    .get("workspace_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if row_ws != filter_ws {
                    continue;
                }
            }

            if let Some(currency) = result.get("currency").and_then(Value::as_str) {
                if !currency.trim().eq_ignore_ascii_case("usd") {
                    return Err(ProviderError::InvalidResponse(format!(
                        "unsupported Anthropic cost_report currency {currency:?}"
                    )));
                }
            }

            let Some(amount_cents) = result.get("amount").and_then(as_amount) else {
                continue;
            };
            if !amount_cents.is_finite() || amount_cents < 0.0 {
                continue;
            }
            // Anthropic reports amounts in USD cents (lowest currency units).
            let usd = amount_cents / 100.0;

            total_usd += usd;
            if is_today {
                today_usd += usd;
            }

            if let Some(label) = result
                .get("model")
                .or_else(|| result.get("description"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let entry = models.entry(label.to_string()).or_insert(0.0);
                *entry += usd;
            }
        }
    }

    let remaining = match cfg.monthly_budget {
        Some(budget) => Some(
            safe_sub(budget, total_usd)
                .ok_or_else(|| {
                    ProviderError::InvalidResponse(
                        "Anthropic budget arithmetic overflow".to_string(),
                    )
                })?
                .max(0.0),
        ),
        None => None,
    };

    let mut models_json = Map::new();
    for (name, spend) in &models {
        models_json.insert(name.clone(), Value::from(*spend));
    }

    let mut raw = Map::new();
    raw.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    raw.insert(
        "bucket_count".to_string(),
        Value::from(u64::try_from(buckets.len()).unwrap_or(u64::MAX)),
    );
    raw.insert("total_usd".to_string(), Value::from(total_usd));
    raw.insert("today_usd".to_string(), Value::from(today_usd));
    raw.insert(MODELS_KEY.to_string(), Value::Object(models_json));

    let (input_tokens, output_tokens) = token_split.unwrap_or((None, None));
    let usage_24h_tokens = match (input_tokens, output_tokens) {
        (Some(input), Some(output)) => input.checked_add(output).filter(|total| *total >= 0),
        (Some(input), None) => Some(input),
        (None, Some(output)) => Some(output),
        (None, None) => None,
    };
    if input_tokens.is_some() || output_tokens.is_some() {
        let mut usage = Map::new();
        if let Some(input) = input_tokens {
            usage.insert("input_tokens".to_string(), Value::from(input));
        }
        if let Some(output) = output_tokens {
            usage.insert("output_tokens".to_string(), Value::from(output));
        }
        raw.insert("llm_stats_usage".to_string(), Value::Object(usage));
    }

    Ok(NormalizedSnapshot {
        unit: Unit::Usd,
        remaining,
        limit_total: cfg.monthly_budget,
        used: Some(total_usd),
        secondary_balance: None,
        secondary_label: None,
        reset_at: Some(next_month_start.to_rfc3339_opts(SecondsFormat::Secs, true)),
        usage_24h_usd: Some(today_usd),
        usage_24h_tokens,
        input_tokens,
        output_tokens,
        rate_limit_remaining: None,
        rate_limit_limit: None,
        rate_limit_reset: None,
        rate_limit_remaining_requests: None,
        rate_limit_limit_requests: None,
        rate_limit_remaining_tokens: None,
        rate_limit_limit_tokens: None,
        raw_json: Value::Object(raw),
    })
}

/// Extracts per-model USD spend from a stored Anthropic raw snapshot.
pub fn model_usage(raw: &Value) -> Vec<ModelUsage> {
    let Some(items) = raw.get(MODELS_KEY).and_then(Value::as_object) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|(name, value)| {
            let spend = as_amount(value).filter(|v| v.is_finite() && *v > 0.0)?;
            Some(ModelUsage {
                model_name: name.clone(),
                usage: spend,
                unit: Unit::Usd,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/anthropic_cost_report.json");

    #[test]
    fn normalizes_cents_to_usd_and_extracts_model_usage() {
        let page: Value = serde_json::from_str(FIXTURE).expect("valid fixture");
        let buckets = page["data"].as_array().expect("data array");

        let next_month = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();
        let today = Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();

        let cfg = AnthropicConfig {
            monthly_budget: Some(50.0),
            workspace_id: None,
        };
        let snap = normalize_buckets(buckets, &cfg, next_month, today, None).expect("normalize ok");

        // 1234.50 cents + 250.00 cents = 1484.50 cents = $14.845
        assert_eq!(snap.unit, Unit::Usd);
        assert!((snap.used.unwrap() - 14.845).abs() < 1e-6);
        assert!((snap.usage_24h_usd.unwrap() - 2.5).abs() < 1e-6);
        assert!((snap.remaining.unwrap() - 35.155).abs() < 1e-6);
        assert_eq!(snap.reset_at.as_deref(), Some("2027-01-01T00:00:00Z"));

        let breakdown = model_usage(&snap.raw_json);
        assert_eq!(breakdown.len(), 2);
    }

    #[test]
    fn filters_by_workspace_id() {
        let page: Value = serde_json::from_str(FIXTURE).expect("valid fixture");
        let buckets = page["data"].as_array().expect("data array");
        let next_month = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();
        let today = Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();

        let cfg = AnthropicConfig {
            monthly_budget: None,
            workspace_id: Some("ws_other".to_string()),
        };
        let snap = normalize_buckets(buckets, &cfg, next_month, today, None).expect("filtered ok");
        assert_eq!(snap.used, Some(0.0));
        assert_eq!(snap.remaining, None);
    }

    #[tokio::test]
    async fn fetch_sends_anthropic_headers_and_maps_403_to_admin_hint() {
        use axum::{
            http::{HeaderMap, StatusCode},
            routing::get,
            Router,
        };

        let app = Router::new()
            .route(
                COST_REPORT_PATH,
                get(|headers: HeaderMap| async move {
                    assert_eq!(
                        headers.get("x-api-key").and_then(|v| v.to_str().ok()),
                        Some("sk-ant-admin-test")
                    );
                    assert_eq!(
                        headers
                            .get("anthropic-version")
                            .and_then(|v| v.to_str().ok()),
                        Some(ANTHROPIC_VERSION)
                    );
                    FIXTURE
                }),
            )
            .route(
                "/forbidden/v1/organizations/cost_report",
                get(|| async {
                    (
                        StatusCode::FORBIDDEN,
                        r#"{"error":{"message":"admin only"}}"#,
                    )
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let now = Utc.with_ymd_and_hms(2026, 12, 31, 12, 0, 0).unwrap();
        let cfg = AnthropicConfig::default();

        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            "sk-ant-admin-test",
            &cfg,
            now,
        )
        .await
        .expect("fetch ok");
        assert!((snap.used.unwrap() - 14.845).abs() < 1e-6);

        let err = fetch_with_base(
            &client,
            &format!("http://{addr}/forbidden"),
            "sk-ant-workspace",
            &cfg,
            now,
        )
        .await
        .expect_err("403 must map to Config");
        assert!(matches!(err, ProviderError::Config(_)));

        server.abort();
    }

    #[tokio::test]
    async fn fetch_merges_today_usage_report_token_split() {
        use axum::{routing::get, Router};
        use serde_json::json;

        let app = Router::new()
            .route(COST_REPORT_PATH, get(|| async { FIXTURE }))
            .route(
                USAGE_REPORT_PATH,
                get(|| async {
                    json!({
                        "data": [
                            {
                                "starting_at": "2026-12-31T00:00:00Z",
                                "ending_at": "2027-01-01T00:00:00Z",
                                "results": [{
                                    "uncached_input_tokens": 200,
                                    "cache_creation_input_tokens": 10,
                                    "cache_read_input_tokens": 20,
                                    "output_tokens": 80,
                                    "workspace_id": "ws_redacted"
                                }]
                            },
                            {
                                "starting_at": "2026-12-01T00:00:00Z",
                                "ending_at": "2026-12-02T00:00:00Z",
                                "results": [{
                                    "uncached_input_tokens": 999,
                                    "output_tokens": 999,
                                    "workspace_id": "ws_redacted"
                                }]
                            }
                        ],
                        "has_more": false
                    })
                    .to_string()
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let now = Utc.with_ymd_and_hms(2026, 12, 31, 12, 0, 0).unwrap();
        let cfg = AnthropicConfig::default();
        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            "sk-ant-admin-test",
            &cfg,
            now,
        )
        .await
        .expect("fetch ok");
        assert_eq!(snap.input_tokens, Some(230));
        assert_eq!(snap.output_tokens, Some(80));
        assert_eq!(snap.usage_24h_tokens, Some(310));
        assert_eq!(snap.raw_json["llm_stats_usage"]["output_tokens"], 80);

        server.abort();
    }

    #[tokio::test]
    async fn fetch_captures_rate_limit_headers() {
        use axum::{
            http::{HeaderMap, StatusCode},
            routing::get,
            Router,
        };

        let app = Router::new()
            .route(
                COST_REPORT_PATH,
                get(|| async {
                    let mut headers = HeaderMap::new();
                    headers.insert(
                        "x-ratelimit-remaining-requests",
                        "12".parse().expect("header"),
                    );
                    headers.insert("x-ratelimit-limit-requests", "50".parse().expect("header"));
                    headers.insert("x-ratelimit-reset-requests", "20".parse().expect("header"));
                    headers.insert(
                        "x-ratelimit-remaining-tokens",
                        "4000".parse().expect("header"),
                    );
                    headers.insert(
                        "x-ratelimit-limit-tokens",
                        "80000".parse().expect("header"),
                    );
                    headers.insert("x-ratelimit-reset-tokens", "15".parse().expect("header"));
                    (StatusCode::OK, headers, FIXTURE)
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let now = Utc.with_ymd_and_hms(2026, 12, 31, 12, 0, 0).unwrap();
        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            "sk-ant-admin-test",
            &AnthropicConfig::default(),
            now,
        )
        .await
        .expect("fetch ok");
        assert_eq!(snap.rate_limit_remaining, Some(12));
        assert_eq!(snap.rate_limit_limit, Some(50));
        assert_eq!(snap.rate_limit_reset, Some(20));
        assert_eq!(snap.rate_limit_remaining_requests, Some(12));
        assert_eq!(snap.rate_limit_limit_requests, Some(50));
        assert_eq!(snap.rate_limit_remaining_tokens, Some(4000));
        assert_eq!(snap.rate_limit_limit_tokens, Some(80000));

        server.abort();
    }
}
