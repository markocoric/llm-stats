//! OpenRouter (credits + key usage) adapter.
//!
//! Official endpoints on `https://openrouter.ai`:
//!
//! * `GET /api/v1/credits` — account-level balance (`data.total_credits` and
//!   `data.total_usage`, in USD). Requires a personal or management API key.
//! * `GET /api/v1/key` — key-scoped spending limit and daily/weekly/monthly
//!   usage (`data.limit`, `data.limit_remaining`, `data.limit_reset`,
//!   `data.usage`, `data.usage_daily`, `data.usage_weekly`,
//!   `data.usage_monthly`). Works with any standard `sk-or-v1-*` key.
//!
//! Strategy:
//! 1. Query `/api/v1/credits` first. When it succeeds, the primary metric is
//!    the account-wide remaining USD balance (`total_credits - total_usage`)
//!    and `/api/v1/key` is fetched best-effort for `usage_24h_usd` and
//!    optional key-limit windows.
//! 2. If `/api/v1/credits` returns HTTP `403 Forbidden` (restricted sub-key),
//!    fall back cleanly to `/api/v1/key` and report key-scoped remaining/usage.
//!
//! There is deliberately **no** `base_url` override: `config_json` is writable
//! with any API credential, so a configurable host would let a dashboard write
//! leak the Bearer secret to an attacker-controlled server.

use serde_json::{Map, Value};

use super::{
    as_amount, get_json_keep_forbidden, safe_sub, sanitize_error_text, NormalizedSnapshot,
    ProviderError, QuotaWindow, Unit,
};

const BASE_URL: &str = "https://openrouter.ai";
const CREDITS_PATH: &str = "/api/v1/credits";
const KEY_PATH: &str = "/api/v1/key";

const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "openrouter";
const SURFACE_KEY: &str = "llm_stats_surface";
const KEY_ERROR_KEY: &str = "key_error";
const KEY_DATA_KEY: &str = "key_data";
const CREDITS_DATA_KEY: &str = "credits_data";

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    // No config keys are read on purpose: no `base_url` override.
    let _ = config;
    fetch_with_base(client, BASE_URL, secret).await
}

async fn fetch_with_base(
    client: &reqwest::Client,
    base_url: &str,
    secret: &str,
) -> Result<NormalizedSnapshot, ProviderError> {
    let token = secret.trim();
    if token.is_empty() {
        return Err(ProviderError::Config(
            "an OpenRouter API key is required".to_string(),
        ));
    }

    let credits_url = format!("{base_url}{CREDITS_PATH}");
    let key_url = format!("{base_url}{KEY_PATH}");

    match get_json_keep_forbidden(client, &credits_url, token).await {
        Ok(credits_payload) => {
            let mut snapshot = normalize_credits(&credits_payload)?;
            // Key metadata is a best-effort enrichment (daily spend + key limit window).
            match get_json_keep_forbidden(client, &key_url, token).await {
                Ok(key_payload) => enrich_with_key(&mut snapshot, &key_payload),
                Err(error) => {
                    tracing::warn!(%error, provider = "openrouter", "key endpoint failed");
                    if let Some(map) = snapshot.raw_json.as_object_mut() {
                        map.insert(
                            KEY_ERROR_KEY.to_string(),
                            Value::String(sanitize_error_text(&error.to_string(), 200)),
                        );
                    }
                }
            }
            Ok(snapshot)
        }
        Err(ProviderError::HttpStatus { status: 403, .. }) => {
            // Restricted sub-keys cannot read /api/v1/credits; fall back to /api/v1/key.
            let key_payload = match get_json_keep_forbidden(client, &key_url, token).await {
                Ok(value) => value,
                Err(ProviderError::HttpStatus { status: 403, .. }) => {
                    return Err(ProviderError::Unauthorized);
                }
                Err(error) => return Err(error),
            };
            normalize_key_only(&key_payload)
        }
        Err(error) => Err(error),
    }
}

fn data_object(payload: &Value) -> Option<&Map<String, Value>> {
    payload
        .get("data")
        .and_then(Value::as_object)
        .or_else(|| payload.as_object())
}

fn sanitized_key_data(key_data: &Map<String, Value>) -> Value {
    let mut cleaned = key_data.clone();
    // `label` often carries a partial API key prefix; omit it from stored raw_json.
    cleaned.remove("label");
    Value::Object(cleaned)
}

fn parse_key_limit_window(key_data: &Map<String, Value>) -> Option<QuotaWindow> {
    let limit = as_amount(key_data.get("limit")?)?;
    if !limit.is_finite() || limit <= 0.0 {
        return None;
    }

    let used = key_data
        .get("usage")
        .and_then(as_amount)
        .filter(|v| v.is_finite() && *v >= 0.0);
    let remaining = key_data
        .get("limit_remaining")
        .and_then(as_amount)
        .filter(|v| v.is_finite())
        .or_else(|| used.and_then(|u| safe_sub(limit, u)))
        .map(|v| v.max(0.0));

    let label = match key_data
        .get("limit_reset")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("daily") => "Key limit (daily)".to_string(),
        Some("weekly") => "Key limit (weekly)".to_string(),
        Some("monthly") => "Key limit (monthly)".to_string(),
        _ => "Key limit".to_string(),
    };

    Some(QuotaWindow {
        label,
        unit: Unit::Usd,
        remaining,
        limit_total: Some(limit),
        used,
        reset_at: None,
    })
}

/// Extracts optional key-limit windows from a stored raw OpenRouter payload.
pub fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    let mut windows = Vec::new();
    if let Some(key_data) = raw.get(KEY_DATA_KEY).and_then(Value::as_object) {
        if let Some(window) = parse_key_limit_window(key_data) {
            windows.push(window);
        }
    }
    windows
}

pub fn normalize_credits(payload: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let data = data_object(payload).ok_or_else(|| {
        ProviderError::InvalidResponse(
            "OpenRouter credits payload is not a JSON object".to_string(),
        )
    })?;

    let total_credits = data
        .get("total_credits")
        .and_then(as_amount)
        .filter(|v| v.is_finite())
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "OpenRouter credits payload missing numeric total_credits".to_string(),
            )
        })?;

    let total_usage = data
        .get("total_usage")
        .and_then(as_amount)
        .filter(|v| v.is_finite())
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "OpenRouter credits payload missing numeric total_usage".to_string(),
            )
        })?;

    let remaining = safe_sub(total_credits, total_usage)
        .ok_or_else(|| {
            ProviderError::InvalidResponse("OpenRouter credits balance overflow".to_string())
        })?
        .max(0.0);

    let mut raw = Map::new();
    raw.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    raw.insert(
        SURFACE_KEY.to_string(),
        Value::String("credits".to_string()),
    );
    raw.insert(CREDITS_DATA_KEY.to_string(), Value::Object(data.clone()));

    Ok(NormalizedSnapshot {
        unit: Unit::Usd,
        remaining: Some(remaining),
        limit_total: Some(total_credits),
        used: Some(total_usage),
        secondary_balance: None,
        secondary_label: None,
        reset_at: None,
        usage_24h_usd: None,
        usage_24h_tokens: None,
        input_tokens: None,
        output_tokens: None,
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

fn enrich_with_key(snapshot: &mut NormalizedSnapshot, key_payload: &Value) {
    let Some(key_data) = data_object(key_payload) else {
        return;
    };

    if let Some(daily) = key_data
        .get("usage_daily")
        .and_then(as_amount)
        .filter(|v| v.is_finite() && *v >= 0.0)
    {
        snapshot.usage_24h_usd = Some(daily);
    }

    if let Some(map) = snapshot.raw_json.as_object_mut() {
        map.insert(KEY_DATA_KEY.to_string(), sanitized_key_data(key_data));
    }
}

pub fn normalize_key_only(payload: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let key_data = data_object(payload).ok_or_else(|| {
        ProviderError::InvalidResponse("OpenRouter key payload is not a JSON object".to_string())
    })?;

    let limit = key_data
        .get("limit")
        .and_then(as_amount)
        .filter(|v| v.is_finite() && *v > 0.0);

    let used = key_data
        .get("usage")
        .and_then(as_amount)
        .filter(|v| v.is_finite() && *v >= 0.0);

    let remaining = key_data
        .get("limit_remaining")
        .and_then(as_amount)
        .filter(|v| v.is_finite())
        .or_else(|| match (limit, used) {
            (Some(l), Some(u)) => safe_sub(l, u),
            _ => None,
        })
        .map(|v| v.max(0.0));

    let usage_daily = key_data
        .get("usage_daily")
        .and_then(as_amount)
        .filter(|v| v.is_finite() && *v >= 0.0);

    if remaining.is_none() && used.is_none() {
        return Err(ProviderError::InvalidResponse(
            "OpenRouter key payload missing both limit_remaining and usage".to_string(),
        ));
    }

    let mut raw = Map::new();
    raw.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    raw.insert(SURFACE_KEY.to_string(), Value::String("key".to_string()));
    raw.insert(KEY_DATA_KEY.to_string(), sanitized_key_data(key_data));

    Ok(NormalizedSnapshot {
        unit: Unit::Usd,
        remaining,
        limit_total: limit,
        used,
        secondary_balance: None,
        secondary_label: None,
        reset_at: None,
        usage_24h_usd: usage_daily,
        usage_24h_tokens: None,
        input_tokens: None,
        output_tokens: None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CREDITS_FIXTURE: &str = include_str!("../../tests/fixtures/openrouter_credits.json");
    const KEY_FIXTURE: &str = include_str!("../../tests/fixtures/openrouter_key.json");

    #[test]
    fn normalizes_credits_fixture() {
        let payload: Value = serde_json::from_str(CREDITS_FIXTURE).expect("valid fixture");
        let snapshot = normalize_credits(&payload).expect("normalize credits");

        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(74.75));
        assert_eq!(snapshot.limit_total, Some(100.5));
        assert_eq!(snapshot.used, Some(25.75));
        assert_eq!(snapshot.raw_json[PRODUCT_KEY].as_str(), Some("openrouter"));
        assert_eq!(snapshot.raw_json[SURFACE_KEY].as_str(), Some("credits"));
    }

    #[test]
    fn normalizes_key_fixture_and_extracts_window() {
        let payload: Value = serde_json::from_str(KEY_FIXTURE).expect("valid fixture");
        let snapshot = normalize_key_only(&payload).expect("normalize key");

        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(74.5));
        assert_eq!(snapshot.limit_total, Some(100.0));
        assert_eq!(snapshot.used, Some(25.5));
        assert_eq!(snapshot.usage_24h_usd, Some(2.1));
        assert!(snapshot.raw_json[KEY_DATA_KEY].get("label").is_none());

        let windows = quota_windows(&snapshot.raw_json);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Key limit (monthly)");
        assert_eq!(windows[0].unit, Unit::Usd);
        assert_eq!(windows[0].remaining, Some(74.5));
        assert_eq!(windows[0].limit_total, Some(100.0));
    }

    #[test]
    fn clamps_overspent_credits_remaining_to_zero() {
        let payload = json!({
            "data": {
                "total_credits": 10.0,
                "total_usage": 12.5
            }
        });
        let snapshot = normalize_credits(&payload).expect("normalize overspent");
        assert_eq!(snapshot.remaining, Some(0.0));
        assert_eq!(snapshot.used, Some(12.5));
    }

    #[test]
    fn key_without_limit_reports_spend_only() {
        let payload = json!({
            "data": {
                "limit": null,
                "limit_remaining": null,
                "usage": 4.25,
                "usage_daily": 0.75
            }
        });
        let snapshot = normalize_key_only(&payload).expect("normalize unlimited key");
        assert_eq!(snapshot.remaining, None);
        assert_eq!(snapshot.limit_total, None);
        assert_eq!(snapshot.used, Some(4.25));
        assert_eq!(snapshot.usage_24h_usd, Some(0.75));
        assert!(quota_windows(&snapshot.raw_json).is_empty());
    }

    #[test]
    fn rejects_credits_payload_missing_fields() {
        let payload = json!({ "data": { "total_credits": 10.0 } });
        let err = normalize_credits(&payload).expect_err("missing total_usage must fail");
        assert!(matches!(err, ProviderError::InvalidResponse(_)));
    }

    #[tokio::test]
    async fn fetch_uses_credits_and_enriches_from_key() {
        use axum::{routing::get, Router};

        let app = Router::new()
            .route(CREDITS_PATH, get(|| async { CREDITS_FIXTURE }))
            .route(KEY_PATH, get(|| async { KEY_FIXTURE }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let snapshot = fetch_with_base(&client, &format!("http://{addr}"), "sk-or-v1-test")
            .await
            .expect("fetch ok");
        assert_eq!(snapshot.remaining, Some(74.75));
        assert_eq!(snapshot.usage_24h_usd, Some(2.1));
        assert_eq!(quota_windows(&snapshot.raw_json).len(), 1);

        server.abort();
    }

    #[tokio::test]
    async fn fetch_falls_back_to_key_when_credits_returns_403() {
        use axum::{http::StatusCode, routing::get, Router};

        let app = Router::new()
            .route(
                CREDITS_PATH,
                get(|| async {
                    (
                        StatusCode::FORBIDDEN,
                        r#"{"error":{"message":"forbidden"}}"#,
                    )
                }),
            )
            .route(KEY_PATH, get(|| async { KEY_FIXTURE }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let snapshot = fetch_with_base(&client, &format!("http://{addr}"), "sk-or-v1-subkey")
            .await
            .expect("fallback ok");
        assert_eq!(snapshot.remaining, Some(74.5));
        assert_eq!(snapshot.raw_json[SURFACE_KEY].as_str(), Some("key"));

        server.abort();
    }
}
