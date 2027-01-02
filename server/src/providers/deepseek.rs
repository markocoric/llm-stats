//! DeepSeek `/user/balance` adapter.

use serde::Deserialize;
use serde_json::Value;

use super::{get_json, NormalizedSnapshot, ProviderError, Unit};

const BALANCE_URL: &str = "https://api.deepseek.com/user/balance";

#[derive(Debug, Deserialize)]
struct DeepSeekBalance {
    #[serde(default)]
    is_available: bool,
    #[serde(default)]
    balance_infos: Vec<BalanceInfo>,
}

#[derive(Debug, Deserialize)]
struct BalanceInfo {
    #[serde(default)]
    currency: String,
    #[serde(default)]
    total_balance: String,
    #[serde(default)]
    granted_balance: Option<String>,
    #[serde(default)]
    topped_up_balance: Option<String>,
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
) -> Result<NormalizedSnapshot, ProviderError> {
    let value = get_json(client, BALANCE_URL, secret).await?;
    normalize(&value, secret_is_present(secret))
}

/// Kept as a separate flag so normalization stays pure and testable.
fn secret_is_present(secret: &str) -> bool {
    !secret.trim().is_empty()
}

fn normalize(value: &Value, has_secret: bool) -> Result<NormalizedSnapshot, ProviderError> {
    if !has_secret {
        return Err(ProviderError::Config(
            "a DeepSeek API key is required".to_string(),
        ));
    }

    let balance = DeepSeekBalance::deserialize(value).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "deepseek balance: {}",
            super::sanitize_error_text(&error.to_string(), 200)
        ))
    })?;

    let info = balance
        .balance_infos
        .iter()
        .find(|info| info.currency.eq_ignore_ascii_case("USD"))
        .or_else(|| balance.balance_infos.first())
        .ok_or_else(|| ProviderError::InvalidResponse("balance_infos was empty".to_string()))?;

    let remaining = parse_money(&info.total_balance)?;
    let granted = match info.granted_balance.as_deref() {
        Some(raw) => Some(parse_money(raw)?),
        None => None,
    };
    let topped_up = match info.topped_up_balance.as_deref() {
        Some(raw) => Some(parse_money(raw)?),
        None => None,
    };

    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(
            "llm_stats_is_available".to_string(),
            Value::Bool(balance.is_available),
        );
        if let Some(topped_up) = topped_up {
            object.insert(
                "llm_stats_topped_up_balance".to_string(),
                Value::from(topped_up),
            );
        }
    }

    Ok(NormalizedSnapshot {
        unit: currency_to_unit(&info.currency),
        remaining: Some(remaining),
        limit_total: None,
        used: None,
        secondary_balance: granted,
        secondary_label: granted.map(|_| "granted_balance".to_string()),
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

/// DeepSeek returns money as strings such as `"110.00"`.
pub(crate) fn parse_money(raw: &str) -> Result<f64, ProviderError> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))
        .collect();

    if cleaned.is_empty() {
        return Err(ProviderError::InvalidResponse(format!(
            "balance {:?} is not numeric",
            super::sanitize_error_text(raw, 50)
        )));
    }

    let value: f64 = cleaned.parse().map_err(|_| {
        ProviderError::InvalidResponse(format!(
            "balance {:?} is not numeric",
            super::sanitize_error_text(raw, 50)
        ))
    })?;
    if !value.is_finite() {
        return Err(ProviderError::InvalidResponse(
            "balance was not a finite number".to_string(),
        ));
    }
    Ok(value)
}

fn currency_to_unit(currency: &str) -> Unit {
    match currency.trim().to_ascii_uppercase().as_str() {
        "USD" => Unit::Usd,
        "CNY" => Unit::Cny,
        _ => Unit::Credits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BALANCE_FIXTURE: &str = include_str!("../../tests/fixtures/deepseek_balance.json");

    fn fixture() -> Value {
        serde_json::from_str(BALANCE_FIXTURE).expect("fixture is valid JSON")
    }

    #[test]
    fn normalizes_usd_balance() {
        let snapshot = normalize(&fixture(), true).expect("balance should normalize");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(110.0));
        assert_eq!(snapshot.limit_total, None);
        assert_eq!(snapshot.secondary_balance, Some(10.0));
        assert_eq!(snapshot.secondary_label.as_deref(), Some("granted_balance"));
        assert!(snapshot.raw_json.get("llm_stats_is_available").is_some());
        assert!(snapshot
            .raw_json
            .get("llm_stats_topped_up_balance")
            .is_some());
    }

    #[test]
    fn prefers_usd_entry_in_mixed_response() {
        let value: Value = serde_json::from_str(
            r#"{
                "is_available": true,
                "balance_infos": [
                    {"currency": "CNY", "total_balance": "800.00", "granted_balance": "0.00"},
                    {"currency": "USD", "total_balance": "110.00", "granted_balance": "10.00"}
                ]
            }"#,
        )
        .expect("valid JSON");
        let snapshot = normalize(&value, true).expect("should normalize");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(110.0));
    }

    #[test]
    fn parses_money_strings_with_formatting() {
        assert_eq!(parse_money("110.00").expect("numeric"), 110.0);
        assert_eq!(parse_money(" 1,234.56 ").expect("numeric"), 1234.56);
        assert_eq!(parse_money("$12.30").expect("numeric"), 12.30);
        assert!(parse_money("n/a").is_err());
        assert!(parse_money("").is_err());
    }

    #[test]
    fn parse_money_errors_do_not_echo_secrets() {
        let message = parse_money("abcdef0123456789abcdef--")
            .expect_err("not numeric")
            .to_string();
        assert!(!message.contains("abcdef0123456789abcdef"), "{message}");
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn deserialization_errors_do_not_echo_secrets() {
        let value: Value =
            serde_json::from_str(r#"{"is_available": "9f8e7d6c5b4a39281706f5e4d3c2b1a0"}"#)
                .expect("valid JSON");
        let message = normalize(&value, true)
            .expect_err("wrong shape")
            .to_string();
        assert!(
            !message.contains("9f8e7d6c5b4a39281706f5e4d3c2b1a0"),
            "{message}"
        );
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn rejects_empty_balance_list() {
        let value: Value = serde_json::from_str(r#"{"is_available": false, "balance_infos": []}"#)
            .expect("valid JSON");
        assert!(matches!(
            normalize(&value, true),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn requires_a_secret() {
        assert!(matches!(
            normalize(&fixture(), false),
            Err(ProviderError::Config(_))
        ));
    }
}
