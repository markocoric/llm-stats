//! xAI (Grok) Management API prepaid balance adapter.
//!
//! Official endpoint:
//! `GET https://management-api.x.ai/v1/billing/teams/{team_id}/prepaid/balance`
//!
//! Requires a Management API key (`xai-mgmt-...`) and `config_json.team_id`.
//!
//! **Critical ledger convention:** `total.val` is reported as a string in
//! **USD cents** with an **inverted sign** — negative values represent
//! positive remaining credit (e.g. `"-1000"` = `+$10.00 USD` remaining).
//!
//! There is deliberately **no** `base_url` override. See
//! `docs/provider-research.md` §14.3.

use serde_json::{Map, Value};

use super::{as_amount, get_json_keep_forbidden, NormalizedSnapshot, ProviderError, Unit};

const BASE_URL: &str = "https://management-api.x.ai";
const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "xai";

const FORBIDDEN_HINT: &str =
    "xAI Management API key (xai-mgmt-...) with billing permission is required";

/// Strictly validates `config_json.team_id` before interpolating it into the
/// URL path so path traversal or query injection is impossible.
fn validate_team_id(config: &Value) -> Result<String, ProviderError> {
    let raw = match config.get("team_id") {
        Some(Value::String(text)) => text.trim(),
        _ => {
            return Err(ProviderError::Config(
                "config_json.team_id is required for xAI (find it in xAI Console → Team settings)"
                    .to_string(),
            ));
        }
    };
    if raw.is_empty()
        || raw.len() > 128
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(ProviderError::Config(
            "config_json.team_id must contain only ASCII letters, digits, '-' or '_'".to_string(),
        ));
    }
    Ok(raw.to_string())
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    let team_id = validate_team_id(config)?;
    fetch_with_base(client, BASE_URL, &team_id, secret).await
}

async fn fetch_with_base(
    client: &reqwest::Client,
    base_url: &str,
    team_id: &str,
    secret: &str,
) -> Result<NormalizedSnapshot, ProviderError> {
    let token = secret.trim();
    if token.is_empty() {
        return Err(ProviderError::Config(
            "an xAI Management API key (xai-mgmt-...) is required".to_string(),
        ));
    }

    let url = format!("{base_url}/v1/billing/teams/{team_id}/prepaid/balance");
    let value = match get_json_keep_forbidden(client, &url, token).await {
        Ok(v) => v,
        Err(ProviderError::HttpStatus { status: 403, .. }) => {
            return Err(ProviderError::Config(FORBIDDEN_HINT.to_string()));
        }
        Err(error) => return Err(error),
    };

    normalize(&value)
}

fn normalize(value: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let total_cents = value
        .pointer("/total/val")
        .and_then(as_amount)
        .filter(|v| v.is_finite())
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "xAI prepaid balance payload missing numeric total.val".to_string(),
            )
        })?;

    // Inverted ledger: negative cents mean positive remaining balance.
    let remaining_usd = (-total_cents / 100.0).max(0.0);

    let mut raw = Map::new();
    raw.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    raw.insert("total_cents_raw".to_string(), Value::from(total_cents));
    if let Some(changes) = value.get("changes").and_then(Value::as_array) {
        raw.insert(
            "change_count".to_string(),
            Value::from(u64::try_from(changes.len()).unwrap_or(u64::MAX)),
        );
    }

    Ok(NormalizedSnapshot {
        unit: Unit::Usd,
        remaining: Some(remaining_usd),
        limit_total: None,
        used: None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIXTURE: &str = include_str!("../../tests/fixtures/xai_prepaid_balance.json");

    #[test]
    fn normalizes_inverted_cents_fixture() {
        let payload: Value = serde_json::from_str(FIXTURE).expect("valid fixture");
        let snap = normalize(&payload).expect("normalize xai");
        assert_eq!(snap.unit, Unit::Usd);
        assert_eq!(snap.remaining, Some(10.0));
        assert_eq!(snap.raw_json[PRODUCT_KEY].as_str(), Some("xai"));
    }

    #[test]
    fn clamps_positive_debt_ledger_to_zero_remaining() {
        let payload = json!({ "total": { "val": "250" } });
        let snap = normalize(&payload).expect("normalize debt");
        assert_eq!(snap.remaining, Some(0.0));
    }

    #[test]
    fn validates_team_id_against_path_traversal() {
        assert_eq!(
            validate_team_id(&json!({ "team_id": "65c1e471-205f-4566-9c5a-07198bcdf4ce" })).ok(),
            Some("65c1e471-205f-4566-9c5a-07198bcdf4ce".to_string())
        );
        assert!(matches!(
            validate_team_id(&json!({})),
            Err(ProviderError::Config(_))
        ));
        assert!(matches!(
            validate_team_id(&json!({ "team_id": "../admin" })),
            Err(ProviderError::Config(_))
        ));
    }

    #[tokio::test]
    async fn fetch_reads_balance_and_maps_403_to_config_hint() {
        use axum::{http::StatusCode, routing::get, Router};

        let app = Router::new()
            .route(
                "/v1/billing/teams/team-ok/prepaid/balance",
                get(|| async { FIXTURE }),
            )
            .route(
                "/v1/billing/teams/team-403/prepaid/balance",
                get(|| async { (StatusCode::FORBIDDEN, r#"{"error":"forbidden"}"#) }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            "team-ok",
            "xai-mgmt-test",
        )
        .await
        .expect("fetch ok");
        assert_eq!(snap.remaining, Some(10.0));

        let err = fetch_with_base(&client, &format!("http://{addr}"), "team-403", "xai-bad")
            .await
            .expect_err("403 must map to Config");
        assert!(matches!(err, ProviderError::Config(_)));

        server.abort();
    }
}
