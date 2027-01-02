//! Kimi (Moonshot) pay-as-you-go balance adapter.
//!
//! Official endpoint: <https://platform.kimi.ai/docs/api/balance>. Keys are
//! platform-bound: a key created on `platform.kimi.ai` only works against
//! `api.moonshot.ai`, and a `platform.kimi.com` (China) key only works against
//! `api.moonshot.cn`. The wrong pair returns `401`, so the account picks the
//! surface through `config_json.region`.
//!
//! The Kimi *For Coding* subscription is a different product on a different
//! host (`api.kimi.com/coding/v1/usages`) with an undocumented payload; it is
//! implemented separately in [`super::kimi_coding`]. See
//! `docs/provider-research.md` §1.2.

use serde::Deserialize;
use serde_json::Value;

use super::{as_amount, NormalizedSnapshot, ProviderError, Unit};

/// International surface (USD).
const BALANCE_URL_INTL: &str = "https://api.moonshot.ai/v1/users/me/balance";
/// China mainland surface (CNY).
const BALANCE_URL_CN: &str = "https://api.moonshot.cn/v1/users/me/balance";

/// Which Kimi platform an account talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    Intl,
    Cn,
}

impl Region {
    fn as_str(self) -> &'static str {
        match self {
            Self::Intl => "intl",
            Self::Cn => "cn",
        }
    }

    fn balance_url(self) -> &'static str {
        match self {
            Self::Intl => BALANCE_URL_INTL,
            Self::Cn => BALANCE_URL_CN,
        }
    }

    /// Currency of the account, not of the endpoint: the docs quote USD for the
    /// international platform and the China platform bills in CNY.
    fn unit(self) -> Unit {
        match self {
            Self::Intl => Unit::Usd,
            Self::Cn => Unit::Cny,
        }
    }

    /// Reads `config_json.region`, defaulting to the international surface.
    ///
    /// Unknown values are a configuration error rather than a silent fallback:
    /// a typo would otherwise produce a confusing `401` from the wrong host.
    fn from_config(config: &Value) -> Result<Self, ProviderError> {
        let raw = match config.get("region") {
            None | Some(Value::Null) => return Ok(Self::Intl),
            Some(Value::String(text)) => text.trim().to_ascii_lowercase(),
            Some(other) => {
                return Err(ProviderError::Config(format!(
                    "config_json.region must be a string, got {other}"
                )))
            }
        };

        match raw.as_str() {
            "" | "intl" | "international" | "global" | "moonshot_ai" => Ok(Self::Intl),
            "cn" | "china" | "moonshot_cn" | "moonshot_cn_com" => Ok(Self::Cn),
            other => Err(ProviderError::Config(format!(
                "unknown Kimi region {other:?} (expected \"intl\" or \"cn\")"
            ))),
        }
    }
}

#[derive(Debug, Deserialize)]
struct BalanceEnvelope {
    /// `0` on success. Some deployments omit it entirely.
    #[serde(default)]
    code: Option<Value>,
    #[serde(default)]
    data: Option<BalanceData>,
}

#[derive(Debug, Deserialize)]
struct BalanceData {
    /// Cash plus vouchers. Inference stops working when this reaches `0`.
    #[serde(default)]
    available_balance: Option<Value>,
    /// Never negative.
    #[serde(default)]
    voucher_balance: Option<Value>,
    /// Can be negative, which means the account owes money.
    #[serde(default)]
    cash_balance: Option<Value>,
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    if secret.trim().is_empty() {
        return Err(ProviderError::Config(
            "a Kimi (Moonshot) API key is required".to_string(),
        ));
    }

    let region = Region::from_config(config)?;
    let value = super::get_json(client, region.balance_url(), secret).await?;
    normalize(&value, region)
}

/// Turns a Moonshot balance payload into a snapshot.
///
/// Pure so the payload handling stays testable without a network.
fn normalize(value: &Value, region: Region) -> Result<NormalizedSnapshot, ProviderError> {
    let envelope = BalanceEnvelope::deserialize(value).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "kimi balance: {}",
            super::sanitize_error_text(&error.to_string(), 200)
        ))
    })?;

    // A non-zero `code` is an application-level failure inside an HTTP 200.
    if let Some(code) = envelope.code.as_ref().and_then(as_integer) {
        if code != 0 {
            return Err(ProviderError::InvalidResponse(format!(
                "kimi balance returned code {code}"
            )));
        }
    }

    let data = envelope.data.as_ref().ok_or_else(|| {
        ProviderError::InvalidResponse("kimi balance payload had no data object".to_string())
    })?;

    let available = data
        .available_balance
        .as_ref()
        .and_then(as_amount)
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "available_balance was missing or not numeric".to_string(),
            )
        })?;

    let voucher = data.voucher_balance.as_ref().and_then(as_amount);
    let cash = data.cash_balance.as_ref().and_then(as_amount);

    // Keep the raw payload for the dashboard and add the cash figure under a
    // namespaced key, because a negative cash balance (debt) is invisible in
    // `available_balance` alone.
    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(
            "llm_stats_region".to_string(),
            Value::String(region.as_str().to_string()),
        );
        if let Some(cash) = cash {
            object.insert("llm_stats_cash_balance".to_string(), Value::from(cash));
        }
    }

    Ok(NormalizedSnapshot {
        unit: region.unit(),
        remaining: Some(available),
        limit_total: None,
        used: None,
        secondary_balance: voucher,
        secondary_label: voucher.map(|_| "voucher_balance".to_string()),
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
        raw_json: raw,
    })
}

fn as_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BALANCE_FIXTURE: &str = include_str!("../../tests/fixtures/kimi_balance.json");

    fn fixture() -> Value {
        serde_json::from_str(BALANCE_FIXTURE).expect("fixture is valid JSON")
    }

    #[test]
    fn normalizes_documented_intl_balance() {
        let snapshot = normalize(&fixture(), Region::Intl).expect("documented payload");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(49.58894));
        assert_eq!(snapshot.limit_total, None);
        assert_eq!(snapshot.used, None);
        assert_eq!(snapshot.secondary_balance, Some(46.58893));
        assert_eq!(snapshot.secondary_label.as_deref(), Some("voucher_balance"));
        assert_eq!(snapshot.reset_at, None);
        assert_eq!(
            snapshot.raw_json["llm_stats_cash_balance"].as_f64(),
            Some(3.00001)
        );
        assert_eq!(snapshot.raw_json["llm_stats_region"].as_str(), Some("intl"));
    }

    #[test]
    fn cn_region_bills_in_cny_and_uses_the_cn_host() {
        let snapshot = normalize(&fixture(), Region::Cn).expect("cn payload");
        assert_eq!(snapshot.unit, Unit::Cny);
        assert!(Region::Cn.balance_url().contains("api.moonshot.cn"));
        assert!(Region::Intl.balance_url().contains("api.moonshot.ai"));
    }

    #[test]
    fn accepts_numeric_strings() {
        let value = json!({
            "code": 0,
            "data": {
                "available_balance": "49.58894",
                "voucher_balance": "46.58893",
                "cash_balance": "3.00001"
            }
        });
        let snapshot = normalize(&value, Region::Intl).expect("string amounts");
        assert_eq!(snapshot.remaining, Some(49.58894));
        assert_eq!(snapshot.secondary_balance, Some(46.58893));
    }

    #[test]
    fn tolerates_a_missing_code_and_vouchers() {
        let value = json!({ "data": { "available_balance": 12.5 } });
        let snapshot = normalize(&value, Region::Intl).expect("minimal payload");
        assert_eq!(snapshot.remaining, Some(12.5));
        assert_eq!(snapshot.secondary_balance, None);
        assert_eq!(snapshot.secondary_label, None);
    }

    #[test]
    fn reports_debt_from_the_cash_field() {
        let value = json!({
            "code": 0,
            "data": { "available_balance": 0.0, "voucher_balance": 0.0, "cash_balance": -3.75 }
        });
        let snapshot = normalize(&value, Region::Intl).expect("debt payload");
        assert_eq!(snapshot.remaining, Some(0.0));
        assert_eq!(
            snapshot.raw_json["llm_stats_cash_balance"].as_f64(),
            Some(-3.75)
        );
    }

    #[test]
    fn rejects_nonzero_code() {
        let value = json!({ "code": 429, "data": { "available_balance": 1.0 } });
        assert!(matches!(
            normalize(&value, Region::Intl),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn rejects_payload_without_data() {
        let value = json!({ "code": 0, "scode": "0x0", "status": true });
        assert!(matches!(
            normalize(&value, Region::Intl),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn rejects_non_numeric_balance() {
        let value = json!({ "code": 0, "data": { "available_balance": "n/a" } });
        assert!(matches!(
            normalize(&value, Region::Intl),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn deserialization_errors_do_not_echo_secrets() {
        let value = json!({
            "code": 0,
            "data": "9f8e7d6c5b4a39281706f5e4d3c2b1a0"
        });
        let message = normalize(&value, Region::Intl)
            .expect_err("wrong shape")
            .to_string();
        assert!(
            !message.contains("9f8e7d6c5b4a39281706f5e4d3c2b1a0"),
            "{message}"
        );
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn region_defaults_to_international() {
        for config in [json!({}), json!(null), json!({"region": null})] {
            assert_eq!(
                Region::from_config(&config).expect("default region"),
                Region::Intl
            );
        }
    }

    #[test]
    fn region_accepts_known_aliases() {
        assert_eq!(
            Region::from_config(&json!({ "region": "China" })).expect("alias"),
            Region::Cn
        );
        assert_eq!(
            Region::from_config(&json!({ "region": " international " })).expect("alias"),
            Region::Intl
        );
    }

    #[test]
    fn unknown_region_is_a_configuration_error() {
        assert!(matches!(
            Region::from_config(&json!({ "region": "eu" })),
            Err(ProviderError::Config(_))
        ));
        assert!(matches!(
            Region::from_config(&json!({ "region": 7 })),
            Err(ProviderError::Config(_))
        ));
    }
}
