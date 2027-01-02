//! OpenAI Platform API (Organization Costs) adapter.
//!
//! Official endpoint: `GET https://api.openai.com/v1/organization/costs`.
//! Requires an Organization **Admin API Key** (`sk-admin-...`); standard
//! project keys are rejected with HTTP 401/403.
//!
//! OpenAI has no public endpoint for remaining prepaid credit balance, so this
//! adapter reports **month-to-date USD spend (`used`)** and today's UTC spend
//! (`usage_24h_usd`). When an optional `config_json.monthly_budget` (USD) is
//! configured, `limit_total` and `remaining = (budget - used).max(0.0)` are
//! computed from it.
//!
//! There is deliberately **no** `base_url` override: `config_json` is writable
//! with any API credential, so a configurable host would let a dashboard write
//! leak the Admin Bearer key to an attacker-controlled server.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, SecondsFormat, TimeZone, Utc};
use serde_json::{Map, Value};

use super::{
    apply_rate_limit, as_amount, extract_token_split, get_json_keep_forbidden,
    get_json_keep_forbidden_meta, safe_sub, ModelUsage, NormalizedSnapshot, ProviderError,
    RateLimitInfo, Unit,
};

const BASE_URL: &str = "https://api.openai.com";
const COSTS_PATH: &str = "/v1/organization/costs";
const USAGE_PATH: &str = "/v1/organization/usage/completions";
const MAX_PAGES: usize = 20;

const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "openai";
const LINE_ITEMS_KEY: &str = "llm_stats_line_items";

const FORBIDDEN_HINT: &str =
    "OpenAI Admin API key (sk-admin-...) is required for /v1/organization/costs";

#[derive(Debug, Clone, Default)]
struct OpenAiConfig {
    monthly_budget: Option<f64>,
    project_id: Option<String>,
    api_key_id: Option<String>,
}

impl OpenAiConfig {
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

        let project_id = optional_non_empty_string(config, "project_id")?;
        let api_key_id = optional_non_empty_string(config, "api_key_id")?;

        Ok(Self {
            monthly_budget,
            project_id,
            api_key_id,
        })
    }
}

fn optional_non_empty_string(config: &Value, key: &str) -> Result<Option<String>, ProviderError> {
    match config.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(other) => Err(ProviderError::Config(format!(
            "config_json.{key} must be a string, got {other}"
        ))),
    }
}

fn month_bounds_utc(now: DateTime<Utc>) -> Result<(i64, i64, i64), ProviderError> {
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

    Ok((
        start_of_month.timestamp(),
        start_of_next_month.timestamp(),
        start_of_today.timestamp(),
    ))
}

fn build_costs_url(
    base_url: &str,
    start_time: i64,
    cfg: &OpenAiConfig,
    next_page: Option<&str>,
) -> Result<String, ProviderError> {
    let mut url = reqwest::Url::parse(&format!("{base_url}{COSTS_PATH}"))
        .map_err(|err| ProviderError::Config(format!("invalid OpenAI URL: {err}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("start_time", &start_time.to_string());
        pairs.append_pair("bucket_width", "1d");
        pairs.append_pair("limit", "31");
        pairs.append_pair("group_by", "line_item");
        if let Some(project_id) = cfg.project_id.as_deref() {
            pairs.append_pair("project_ids", project_id);
        }
        if let Some(api_key_id) = cfg.api_key_id.as_deref() {
            pairs.append_pair("api_key_ids", api_key_id);
        }
        if let Some(page) = next_page {
            pairs.append_pair("page", page);
        }
    }
    Ok(url.into())
}

fn build_usage_url(
    base_url: &str,
    start_time: i64,
    end_time: i64,
    cfg: &OpenAiConfig,
    next_page: Option<&str>,
) -> Result<String, ProviderError> {
    let mut url = reqwest::Url::parse(&format!("{base_url}{USAGE_PATH}"))
        .map_err(|err| ProviderError::Config(format!("invalid OpenAI usage URL: {err}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("start_time", &start_time.to_string());
        pairs.append_pair("end_time", &end_time.to_string());
        pairs.append_pair("bucket_width", "1d");
        pairs.append_pair("limit", "31");
        if let Some(project_id) = cfg.project_id.as_deref() {
            pairs.append_pair("project_ids", project_id);
        }
        if let Some(api_key_id) = cfg.api_key_id.as_deref() {
            pairs.append_pair("api_key_ids", api_key_id);
        }
        if let Some(page) = next_page {
            pairs.append_pair("page", page);
        }
    }
    Ok(url.into())
}

/// Best-effort fetch of today's token split from the organization usage API.
///
/// The costs endpoint only exposes billed USD amounts, so token counts come
/// from the sibling usage endpoint. A failure here never hides a valid costs
/// reading.
async fn fetch_today_tokens(
    client: &reqwest::Client,
    base_url: &str,
    token: &str,
    cfg: &OpenAiConfig,
    month_start: i64,
    next_month_start: i64,
    today_start: i64,
) -> Result<Option<(Option<i64>, Option<i64>)>, ProviderError> {
    let mut total_input: Option<i64> = None;
    let mut total_output: Option<i64> = None;
    let mut next_page: Option<String> = None;

    for _ in 0..MAX_PAGES {
        let url = build_usage_url(
            base_url,
            month_start,
            next_month_start,
            cfg,
            next_page.as_deref(),
        )?;
        let page = get_json_keep_forbidden(client, &url, token).await?;

        let Some(buckets) = page.get("data").and_then(Value::as_array) else {
            let split = extract_token_split(&page);
            if split.0.is_some() || split.1.is_some() {
                return Ok(Some(split));
            }
            return Ok(None);
        };

        for bucket in buckets {
            let bucket_start = bucket
                .get("start_time")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            if bucket_start < today_start {
                continue;
            }
            let Some(results) = bucket.get("results").and_then(Value::as_array) else {
                continue;
            };
            for result in results {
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

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    let cfg = OpenAiConfig::from_value(config)?;
    fetch_with_base(client, BASE_URL, secret, &cfg, Utc::now()).await
}

async fn fetch_with_base(
    client: &reqwest::Client,
    base_url: &str,
    secret: &str,
    cfg: &OpenAiConfig,
    now: DateTime<Utc>,
) -> Result<NormalizedSnapshot, ProviderError> {
    let token = secret.trim();
    if token.is_empty() {
        return Err(ProviderError::Config(
            "an OpenAI Admin API key (sk-admin-...) is required".to_string(),
        ));
    }

    let (month_start, next_month_start, today_start) = month_bounds_utc(now)?;
    let mut all_buckets = Vec::new();
    let mut next_page: Option<String> = None;
    let mut rate_limit: Option<RateLimitInfo> = None;

    for _ in 0..MAX_PAGES {
        let url = build_costs_url(base_url, month_start, cfg, next_page.as_deref())?;
        let page = match get_json_keep_forbidden_meta(client, &url, token).await {
            Ok((value, page_rate_limit)) => {
                if page_rate_limit.is_some() {
                    rate_limit = page_rate_limit;
                }
                value
            }
            Err(ProviderError::HttpStatus { status: 403, .. }) => {
                return Err(ProviderError::Config(FORBIDDEN_HINT.to_string()));
            }
            Err(error) => return Err(error),
        };

        let buckets = page.get("data").and_then(Value::as_array).ok_or_else(|| {
            ProviderError::InvalidResponse("OpenAI costs response missing data array".to_string())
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
        month_start,
        next_month_start,
        today_start,
    )
    .await
    {
        Ok(split) => split,
        Err(error) => {
            tracing::debug!(%error, provider = "openai", "usage endpoint failed");
            None
        }
    };

    let mut snapshot = normalize_buckets(
        &all_buckets,
        cfg.monthly_budget,
        next_month_start,
        today_start,
        token_split,
    )?;
    apply_rate_limit(&mut snapshot, rate_limit);
    Ok(snapshot)
}

fn normalize_buckets(
    buckets: &[Value],
    monthly_budget: Option<f64>,
    next_month_start: i64,
    today_start: i64,
    token_split: Option<(Option<i64>, Option<i64>)>,
) -> Result<NormalizedSnapshot, ProviderError> {
    let mut total_usd = 0.0_f64;
    let mut today_usd = 0.0_f64;
    let mut line_items: BTreeMap<String, f64> = BTreeMap::new();

    for bucket in buckets {
        let bucket_start = bucket
            .get("start_time")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let is_today = bucket_start >= today_start;

        let Some(results) = bucket.get("results").and_then(Value::as_array) else {
            continue;
        };

        for result in results {
            let Some(amount_obj) = result.get("amount").and_then(Value::as_object) else {
                continue;
            };
            if let Some(currency) = amount_obj.get("currency").and_then(Value::as_str) {
                if !currency.trim().eq_ignore_ascii_case("usd") {
                    return Err(ProviderError::InvalidResponse(format!(
                        "unsupported OpenAI costs currency {currency:?}"
                    )));
                }
            }
            let Some(value) = amount_obj.get("value").and_then(as_amount) else {
                continue;
            };
            if !value.is_finite() || value < 0.0 {
                continue;
            }

            total_usd += value;
            if is_today {
                today_usd += value;
            }

            if let Some(line_item) = result
                .get("line_item")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let entry = line_items.entry(line_item.to_string()).or_insert(0.0);
                *entry += value;
            }
        }
    }

    let remaining = match monthly_budget {
        Some(budget) => Some(
            safe_sub(budget, total_usd)
                .ok_or_else(|| {
                    ProviderError::InvalidResponse("OpenAI budget arithmetic overflow".to_string())
                })?
                .max(0.0),
        ),
        None => None,
    };

    let reset_at = DateTime::from_timestamp(next_month_start, 0)
        .map(|dt| dt.to_rfc3339_opts(SecondsFormat::Secs, true));

    let mut line_items_json = Map::new();
    for (name, spend) in &line_items {
        line_items_json.insert(name.clone(), Value::from(*spend));
    }

    let mut raw = Map::new();
    raw.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    raw.insert(
        "bucket_count".to_string(),
        Value::from(u64::try_from(buckets.len()).unwrap_or(u64::MAX)),
    );
    raw.insert("total_usd".to_string(), Value::from(total_usd));
    raw.insert("today_usd".to_string(), Value::from(today_usd));
    raw.insert(LINE_ITEMS_KEY.to_string(), Value::Object(line_items_json));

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
        limit_total: monthly_budget,
        used: Some(total_usd),
        secondary_balance: None,
        secondary_label: None,
        reset_at,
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

/// Extracts per-line-item USD spend from a stored OpenAI raw snapshot.
pub fn model_usage(raw: &Value) -> Vec<ModelUsage> {
    let Some(items) = raw.get(LINE_ITEMS_KEY).and_then(Value::as_object) else {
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
    use serde_json::json;

    const COSTS_FIXTURE: &str = include_str!("../../tests/fixtures/openai_costs.json");

    #[test]
    fn normalizes_costs_fixture_spend_only_and_with_budget() {
        let page: Value = serde_json::from_str(COSTS_FIXTURE).expect("valid fixture");
        let buckets = page["data"].as_array().expect("data array");

        // 2026-12-31T00:00:00Z = 1798675200, 2027-01-01T00:00:00Z = 1798761600
        let snap = normalize_buckets(buckets, None, 1_798_761_600, 1_798_675_200, None)
            .expect("spend-only snapshot");
        assert_eq!(snap.unit, Unit::Usd);
        assert_eq!(snap.remaining, None);
        assert_eq!(snap.limit_total, None);
        assert_eq!(snap.used, Some(2.4));
        assert_eq!(snap.usage_24h_usd, Some(0.4));
        assert_eq!(snap.reset_at.as_deref(), Some("2027-01-01T00:00:00Z"));
        assert_eq!(snap.raw_json[PRODUCT_KEY].as_str(), Some("openai"));

        let breakdown = model_usage(&snap.raw_json);
        assert_eq!(breakdown.len(), 3);

        let budgeted = normalize_buckets(buckets, Some(50.0), 1_798_761_600, 1_798_675_200, None)
            .expect("budgeted snapshot");
        assert_eq!(budgeted.limit_total, Some(50.0));
        assert_eq!(budgeted.remaining, Some(47.6));
    }

    #[test]
    fn rejects_non_usd_currency_and_invalid_budget() {
        let buckets = vec![json!({
            "start_time": 1798675200,
            "results": [{ "amount": { "value": 1.0, "currency": "eur" } }]
        })];
        assert!(matches!(
            normalize_buckets(&buckets, None, 1_798_761_600, 1_798_675_200, None),
            Err(ProviderError::InvalidResponse(_))
        ));

        assert!(matches!(
            OpenAiConfig::from_value(&json!({"monthly_budget": -5})),
            Err(ProviderError::Config(_))
        ));
    }

    #[tokio::test]
    async fn fetch_follows_pagination_and_maps_403_to_admin_key_hint() {
        use axum::{extract::Query, http::StatusCode, routing::get, Router};
        use std::collections::HashMap;

        let app = Router::new()
            .route(
                COSTS_PATH,
                get(|Query(params): Query<HashMap<String, String>>| async move {
                    if params.get("page").map(String::as_str) == Some("page2") {
                        json!({
                            "object": "page",
                            "data": [{
                                "start_time": 1798675200,
                                "results": [{ "amount": { "value": 1.5, "currency": "usd" }, "line_item": "gpt-4o" }]
                            }],
                            "has_more": false,
                            "next_page": null
                        })
                        .to_string()
                    } else {
                        json!({
                            "object": "page",
                            "data": [{
                                "start_time": 1796083200,
                                "results": [{ "amount": { "value": 2.5, "currency": "usd" }, "line_item": "gpt-4o" }]
                            }],
                            "has_more": true,
                            "next_page": "page2"
                        })
                        .to_string()
                    }
                }),
            )
            .route(
                "/forbidden/v1/organization/costs",
                get(|| async { (StatusCode::FORBIDDEN, r#"{"error":{"message":"admin only"}}"#) }),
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
        let cfg = OpenAiConfig {
            monthly_budget: Some(10.0),
            ..Default::default()
        };
        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            "sk-admin-test",
            &cfg,
            now,
        )
        .await
        .expect("paginated fetch ok");
        assert_eq!(snap.used, Some(4.0));
        assert_eq!(snap.remaining, Some(6.0));
        assert_eq!(snap.usage_24h_usd, Some(1.5));

        let err = fetch_with_base(
            &client,
            &format!("http://{addr}/forbidden"),
            "sk-proj-wrong",
            &cfg,
            now,
        )
        .await
        .expect_err("403 must map to Config");
        assert!(matches!(err, ProviderError::Config(_)));

        server.abort();
    }

    #[tokio::test]
    async fn fetch_merges_today_usage_endpoint_token_split() {
        use axum::{routing::get, Router};
        use serde_json::json;

        let app = Router::new()
            .route(
                COSTS_PATH,
                get(|| async {
                    json!({
                        "object": "page",
                        "data": [{
                            "start_time": 1798675200,
                            "results": [{
                                "amount": { "value": 1.0, "currency": "usd" },
                                "line_item": "gpt-4o"
                            }]
                        }],
                        "has_more": false
                    })
                    .to_string()
                }),
            )
            .route(
                USAGE_PATH,
                get(|| async {
                    json!({
                        "object": "page",
                        "data": [
                            {
                                "start_time": 1798675200,
                                "results": [{
                                    "input_tokens": 300,
                                    "output_tokens": 120
                                }]
                            },
                            {
                                "start_time": 1796083200,
                                "results": [{
                                    "input_tokens": 999,
                                    "output_tokens": 999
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
        let cfg = OpenAiConfig::default();
        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            "sk-admin-test",
            &cfg,
            now,
        )
        .await
        .expect("fetch ok");
        assert_eq!(snap.input_tokens, Some(300));
        assert_eq!(snap.output_tokens, Some(120));
        assert_eq!(snap.usage_24h_tokens, Some(420));
        assert_eq!(snap.raw_json["llm_stats_usage"]["input_tokens"], 300);

        server.abort();
    }

    #[tokio::test]
    async fn fetch_captures_rate_limit_headers() {
        use axum::{http::HeaderMap, routing::get, Router};

        let app = Router::new().route(
            COSTS_PATH,
            get(|| async {
                let mut headers = HeaderMap::new();
                headers.insert(
                    "x-ratelimit-remaining-requests",
                    "45".parse().expect("header"),
                );
                headers.insert("x-ratelimit-limit-requests", "60".parse().expect("header"));
                headers.insert("x-ratelimit-reset-requests", "30".parse().expect("header"));
                headers.insert(
                    "x-ratelimit-remaining-tokens",
                    "9000".parse().expect("header"),
                );
                headers.insert("x-ratelimit-limit-tokens", "10000".parse().expect("header"));
                headers.insert("x-ratelimit-reset-tokens", "12".parse().expect("header"));
                (
                    headers,
                    json!({
                        "object": "page",
                        "data": [],
                        "has_more": false
                    })
                    .to_string(),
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
        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            "sk-admin-test",
            &OpenAiConfig::default(),
            now,
        )
        .await
        .expect("fetch ok");
        assert_eq!(snap.rate_limit_remaining, Some(45));
        assert_eq!(snap.rate_limit_limit, Some(60));
        assert_eq!(snap.rate_limit_reset, Some(30));
        assert_eq!(snap.rate_limit_remaining_requests, Some(45));
        assert_eq!(snap.rate_limit_limit_requests, Some(60));
        assert_eq!(snap.rate_limit_remaining_tokens, Some(9000));
        assert_eq!(snap.rate_limit_limit_tokens, Some(10000));

        server.abort();
    }
}
