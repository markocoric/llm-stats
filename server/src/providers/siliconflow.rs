//! SiliconFlow prepaid balance adapter (`GET /v1/user/info`).
//!
//! Official endpoints:
//! * Global (`region = "intl"`, USD): `https://api.siliconflow.com/v1/user/info`
//! * China mainland (`region = "cn"`, CNY): `https://api.siliconflow.cn/v1/user/info`
//!
//! Financial amounts (`balance`, `chargeBalance`, `totalBalance`) are returned
//! as numeric strings. Business errors can ride inside HTTP 200 (`code != 20000`
//! or `status == false`). PII fields (`email`, `id`, `name`, `image`,
//! `introduction`) are stripped before persisting `raw_json`.
//!
//! There is deliberately **no** `base_url` override. See
//! `docs/provider-research.md` §14.1.

use serde_json::{Map, Value};

use super::{as_amount, get_json, sanitize_error_text, NormalizedSnapshot, ProviderError, Unit};

const BASE_URL_INTL: &str = "https://api.siliconflow.com";
const BASE_URL_CN: &str = "https://api.siliconflow.cn";
const USER_INFO_PATH: &str = "/v1/user/info";

const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "siliconflow";
const REGION_KEY: &str = "llm_stats_region";
const CHARGE_BALANCE_KEY: &str = "llm_stats_charge_balance";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Intl,
    Cn,
}

impl Region {
    fn resolve(config: &Value) -> Result<Self, ProviderError> {
        match config.get("region") {
            None | Some(Value::Null) => Ok(Self::Intl),
            Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
                "" | "intl" | "international" | "global" => Ok(Self::Intl),
                "cn" | "china" => Ok(Self::Cn),
                other => Err(ProviderError::Config(format!(
                    "unknown SiliconFlow region {other:?} (expected \"intl\" or \"cn\")"
                ))),
            },
            Some(other) => Err(ProviderError::Config(format!(
                "config_json.region must be a string, got {other}"
            ))),
        }
    }

    fn base_url(self) -> &'static str {
        match self {
            Self::Intl => BASE_URL_INTL,
            Self::Cn => BASE_URL_CN,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Intl => "intl",
            Self::Cn => "cn",
        }
    }

    fn unit(self) -> Unit {
        match self {
            Self::Intl => Unit::Usd,
            Self::Cn => Unit::Cny,
        }
    }
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    let region = Region::resolve(config)?;
    fetch_with_base(client, region.base_url(), region, secret).await
}

async fn fetch_with_base(
    client: &reqwest::Client,
    base_url: &str,
    region: Region,
    secret: &str,
) -> Result<NormalizedSnapshot, ProviderError> {
    let token = secret.trim();
    if token.is_empty() {
        return Err(ProviderError::Config(
            "a SiliconFlow API key is required".to_string(),
        ));
    }

    let url = format!("{base_url}{USER_INFO_PATH}");
    let value = get_json(client, &url, token).await?;
    normalize(&value, region)
}

fn normalize(value: &Value, region: Region) -> Result<NormalizedSnapshot, ProviderError> {
    let status_flag = value.get("status").and_then(Value::as_bool);
    let code = value.get("code").and_then(Value::as_i64);
    if status_flag == Some(false) || code.is_some_and(|c| c != 20000 && c != 0) {
        let msg = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Err(ProviderError::InvalidResponse(format!(
            "siliconflow error (code {}): {}",
            code.unwrap_or(-1),
            sanitize_error_text(msg, 200)
        )));
    }

    let data = value
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "siliconflow user/info payload missing data object".to_string(),
            )
        })?;

    let total_balance = data
        .get("totalBalance")
        .or_else(|| data.get("total_balance"))
        .and_then(as_amount)
        .filter(|v| v.is_finite())
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "siliconflow payload missing numeric totalBalance".to_string(),
            )
        })?;

    let gift_balance = data
        .get("balance")
        .and_then(as_amount)
        .filter(|v| v.is_finite());

    let charge_balance = data
        .get("chargeBalance")
        .or_else(|| data.get("charge_balance"))
        .and_then(as_amount)
        .filter(|v| v.is_finite());

    let mut cleaned_data = data.clone();
    cleaned_data.remove("email");
    cleaned_data.remove("id");
    cleaned_data.remove("name");
    cleaned_data.remove("image");
    cleaned_data.remove("introduction");

    let mut raw = Map::new();
    raw.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    raw.insert(
        REGION_KEY.to_string(),
        Value::String(region.as_str().to_string()),
    );
    if let Some(charge) = charge_balance {
        raw.insert(CHARGE_BALANCE_KEY.to_string(), Value::from(charge));
    }
    raw.insert("data".to_string(), Value::Object(cleaned_data));

    Ok(NormalizedSnapshot {
        unit: region.unit(),
        remaining: Some(total_balance),
        limit_total: None,
        used: None,
        secondary_balance: gift_balance,
        secondary_label: gift_balance.map(|_| "gift_balance".to_string()),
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

    const FIXTURE: &str = include_str!("../../tests/fixtures/siliconflow_user_info.json");

    #[test]
    fn normalizes_documented_user_info_and_scrubs_pii() {
        let payload: Value = serde_json::from_str(FIXTURE).expect("valid fixture");
        let snap = normalize(&payload, Region::Intl).expect("normalize intl");

        assert_eq!(snap.unit, Unit::Usd);
        assert_eq!(snap.remaining, Some(88.88));
        assert_eq!(snap.secondary_balance, Some(0.88));
        assert_eq!(snap.secondary_label.as_deref(), Some("gift_balance"));
        assert_eq!(snap.raw_json[CHARGE_BALANCE_KEY].as_f64(), Some(88.0));
        assert!(snap.raw_json["data"].get("email").is_none());
        assert!(snap.raw_json["data"].get("id").is_none());
        assert!(snap.raw_json["data"].get("name").is_none());

        let cn_snap = normalize(&payload, Region::Cn).expect("normalize cn");
        assert_eq!(cn_snap.unit, Unit::Cny);
    }

    #[test]
    fn rejects_business_error_and_unknown_region() {
        let err_payload = json!({ "code": 30001, "status": false, "message": "invalid token" });
        assert!(matches!(
            normalize(&err_payload, Region::Intl),
            Err(ProviderError::InvalidResponse(_))
        ));
        assert!(matches!(
            Region::resolve(&json!({ "region": "eu" })),
            Err(ProviderError::Config(_))
        ));
    }

    #[tokio::test]
    async fn fetch_sends_bearer_token() {
        use axum::{http::HeaderMap, routing::get, Router};

        let app = Router::new().route(
            USER_INFO_PATH,
            get(|headers: HeaderMap| async move {
                assert_eq!(
                    headers
                        .get(reqwest::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok()),
                    Some("Bearer sf-test-key")
                );
                FIXTURE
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
        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            Region::Intl,
            "sf-test-key",
        )
        .await
        .expect("fetch ok");
        assert_eq!(snap.remaining, Some(88.88));

        server.abort();
    }
}
