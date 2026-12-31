//! Xiaomi MiMo pay-as-you-go balance adapter.
//!
//! Official endpoint: <https://mimo.mi.com/docs/en-US/api/asset/balance-get>.
//! Unlike the other adapters this API documents an `api-key` header (an
//! `Authorization: Bearer` key is accepted too), so the request is built here
//! instead of through [`super::get_json`].
//!
//! The MiMo *Token Plan* is a separate, undocumented surface
//! (`token-plan-sgp.xiaomimimo.com/v1/tokenPlan/usage`) and is not implemented
//! yet; it needs a captured response first. See `docs/provider-research.md` §3.2
//! and the verification procedure in §7.6.

use serde::Deserialize;
use serde_json::Value;

use super::{as_amount, get_json_with, NormalizedSnapshot, ProviderError, Unit};

const BALANCE_URL: &str = "https://api.xiaomimimo.com/v1/platform/balance";

#[derive(Debug, Deserialize)]
struct BalanceResponse {
    /// `false` when `total_available − frozen_balance` reaches zero (official
    /// docs); in-flight requests then get rejected even while a positive
    /// `total_available` is still reported.
    #[serde(default)]
    is_available: Option<bool>,
    #[serde(default)]
    balance_infos: Vec<BalanceInfo>,
}

#[derive(Debug, Deserialize)]
struct BalanceInfo {
    /// Per entry, so the currency is never guessed from the host.
    #[serde(default)]
    currency: String,
    /// Gross figure: cash plus gift, **including** `frozen_balance` (the docs
    /// define `is_available` as `total_available − frozen_balance > 0`). Not
    /// the spendable amount while `frozen_balance > 0`.
    #[serde(default)]
    total_available: Option<Value>,
    /// Promotional credit that expires; shown as the secondary figure.
    #[serde(default)]
    gift_balance: Option<Value>,
    /// Unfrozen cash credit.
    #[serde(default)]
    cash_balance: Option<Value>,
    /// Committed by in-flight requests; still counted inside `total_available`
    /// but not spendable.
    #[serde(default)]
    frozen_balance: Option<Value>,
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
) -> Result<NormalizedSnapshot, ProviderError> {
    if secret.trim().is_empty() {
        return Err(ProviderError::Config(
            "a Xiaomi MiMo API key is required".to_string(),
        ));
    }

    let value = get_json_with(client, BALANCE_URL, |request| {
        request.header(reqwest::header::HeaderName::from_static("api-key"), secret)
    })
    .await?;
    normalize(&value)
}

/// Turns a MiMo balance payload into a snapshot.
///
/// Pure so the payload handling stays testable without a network.
fn normalize(value: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let response = BalanceResponse::deserialize(value).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "mimo balance: {}",
            super::sanitize_error_text(&error.to_string(), 200)
        ))
    })?;

    // The API returns an array but currently reports a single currency per key.
    let info = response.balance_infos.first().ok_or_else(|| {
        ProviderError::InvalidResponse(
            "mimo balance payload had no balance_infos entry".to_string(),
        )
    })?;

    let total_available = info
        .total_available
        .as_ref()
        .and_then(as_amount)
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "total_available was missing or not a number".to_string(),
            )
        })?;

    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        // The frozen portion is not broken out of `total_available` but explains
        // why `is_available` can be false while a balance is still reported.
        if let Some(frozen) = info.frozen_balance.as_ref().and_then(as_amount) {
            object.insert("llm_stats_frozen_balance".to_string(), Value::from(frozen));
        }
        if let Some(cash) = info.cash_balance.as_ref().and_then(as_amount) {
            object.insert("llm_stats_cash_balance".to_string(), Value::from(cash));
        }
        // A false flag with a positive balance means requests are rejected right
        // now; keep it visible instead of letting the number look healthy.
        if response.is_available == Some(false) {
            object.insert("llm_stats_blocked".to_string(), Value::Bool(true));
        }
    }

    Ok(NormalizedSnapshot {
        unit: currency_to_unit(&info.currency)?,
        // Documented mapping, but `total_available` is the *gross* balance: it
        // still contains `frozen_balance`, which in-flight requests have
        // committed and which cannot be spent. So this is an upper bound on
        // what is spendable, not the spendable amount; the frozen part is
        // exposed separately as `raw_json.llm_stats_frozen_balance`.
        remaining: Some(total_available),
        limit_total: None,
        used: None,
        secondary_balance: info.gift_balance.as_ref().and_then(as_amount),
        secondary_label: info
            .gift_balance
            .as_ref()
            .map(|_| "gift_balance".to_string()),
        reset_at: None,
        usage_24h_usd: None,
        usage_24h_tokens: None,
        input_tokens: None,
        output_tokens: None,
        rate_limit_remaining: None,
        rate_limit_limit: None,
        rate_limit_reset: None,
        raw_json: raw,
    })
}

/// `CNY` is the only documented currency; an unknown code stays visible as an
/// error instead of being mislabelled as one of the two known units, and a
/// missing code is an error too rather than an assumed `CNY`.
fn currency_to_unit(raw: &str) -> Result<Unit, ProviderError> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "CNY" => Ok(Unit::Cny),
        "USD" => Ok(Unit::Usd),
        "" => Err(ProviderError::InvalidResponse(
            "mimo balance payload had no currency field; refusing to assume CNY".to_string(),
        )),
        other => Err(ProviderError::InvalidResponse(format!(
            "unsupported MiMo balance currency {other:?}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BALANCE_FIXTURE: &str = include_str!("../../tests/fixtures/mimo_balance.json");

    fn fixture() -> Value {
        serde_json::from_str(BALANCE_FIXTURE).expect("fixture is valid JSON")
    }

    #[test]
    fn normalizes_documented_balance() {
        let snapshot = normalize(&fixture()).expect("documented payload");
        assert_eq!(snapshot.unit, Unit::Cny);
        assert_eq!(snapshot.remaining, Some(15.0));
        assert_eq!(snapshot.secondary_balance, Some(2.5));
        assert_eq!(snapshot.secondary_label.as_deref(), Some("gift_balance"));
        assert_eq!(snapshot.reset_at, None);
        assert_eq!(
            snapshot.raw_json["llm_stats_frozen_balance"].as_f64(),
            Some(0.0)
        );
        assert_eq!(
            snapshot.raw_json["llm_stats_cash_balance"].as_f64(),
            Some(12.5)
        );
    }

    #[test]
    fn honors_a_usd_currency_field() {
        let value = json!({
            "balance_infos": [{ "currency": "USD", "total_available": "7.25" }]
        });
        let snapshot = normalize(&value).expect("usd payload");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(7.25));
        // Optional fields must not fabricate a secondary figure.
        assert_eq!(snapshot.secondary_balance, None);
        assert_eq!(snapshot.secondary_label, None);
    }

    #[test]
    fn keeps_the_first_entry_of_the_array() {
        let value = json!({
            "balance_infos": [
                { "currency": "CNY", "total_available": "10.00" },
                { "currency": "USD", "total_available": "99.00" }
            ]
        });
        let snapshot = normalize(&value).expect("first entry");
        assert_eq!(snapshot.remaining, Some(10.0));
        assert_eq!(snapshot.unit, Unit::Cny);
    }

    #[test]
    fn rejects_an_empty_balance_infos() {
        let value = json!({ "object": "balance", "balance_infos": [] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn deserialization_errors_do_not_echo_secrets() {
        let value = json!({ "is_available": "9f8e7d6c5b4a39281706f5e4d3c2b1a0" });
        let message = normalize(&value).expect_err("wrong shape").to_string();
        assert!(
            !message.contains("9f8e7d6c5b4a39281706f5e4d3c2b1a0"),
            "{message}"
        );
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn rejects_a_missing_total() {
        let value = json!({ "balance_infos": [{ "currency": "CNY" }] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn rejects_an_unparseable_amount() {
        let value = json!({ "balance_infos": [{ "total_available": "n/a" }] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn rejects_an_unknown_currency() {
        let value = json!({
            "balance_infos": [{ "currency": "EUR", "total_available": "1.00" }]
        });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn rejects_a_missing_currency() {
        let value = json!({ "balance_infos": [{ "total_available": "1.00" }] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn accepts_plain_numbers_too() {
        let value = json!({
            "balance_infos": [{
                "currency": "CNY",
                "total_available": 15,
                "gift_balance": 2.5,
                "cash_balance": 12.5
            }]
        });
        let snapshot = normalize(&value).expect("numeric payload");
        assert_eq!(snapshot.remaining, Some(15.0));
        assert_eq!(snapshot.secondary_balance, Some(2.5));
        assert_eq!(
            snapshot.raw_json["llm_stats_cash_balance"].as_f64(),
            Some(12.5)
        );
    }

    #[test]
    fn rejects_a_non_numeric_total() {
        let value = json!({ "balance_infos": [{ "total_available": true }] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn zero_balance_is_a_reading_not_an_error() {
        let value = json!({
            "object": "balance",
            "is_available": false,
            "balance_infos": [{ "currency": "CNY", "total_available": "0.00" }]
        });
        let snapshot = normalize(&value).expect("exhausted account");
        assert_eq!(snapshot.remaining, Some(0.0));
        assert_eq!(snapshot.raw_json["llm_stats_blocked"].as_bool(), Some(true));
    }

    #[test]
    fn flags_a_blocked_account_that_still_reports_credit() {
        // Frozen credit can make `is_available` false while the balance is > 0.
        let value = json!({
            "is_available": false,
            "balance_infos": [{
                "currency": "CNY",
                "total_available": "5.00",
                "frozen_balance": "5.00"
            }]
        });
        let snapshot = normalize(&value).expect("frozen account");
        assert_eq!(snapshot.remaining, Some(5.0));
        assert_eq!(snapshot.raw_json["llm_stats_blocked"].as_bool(), Some(true));
        assert_eq!(
            snapshot.raw_json["llm_stats_frozen_balance"].as_f64(),
            Some(5.0)
        );
    }

    #[test]
    fn an_available_account_is_not_flagged() {
        let snapshot = normalize(&fixture()).expect("documented payload");
        assert_eq!(snapshot.raw_json.get("llm_stats_blocked"), None);
    }
}
