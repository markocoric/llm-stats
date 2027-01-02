//! Ollama Cloud `/api/balance` and `/api/usage` adapter.
//!
//! Ollama currently returns two different balance shapes: a standard plan with
//! USD amounts, and a legacy plan with session/weekly percentages. Both are
//! supported through an untagged enum.

use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    apply_rate_limit, clamp_percent, get_json, get_json_meta, safe_sub, used_from_limit,
    NormalizedSnapshot, ProviderError, QuotaBalance, QuotaWindow, Unit,
};

const BALANCE_URL: &str = "https://ollama.com/api/balance";
const USAGE_URL: &str = "https://ollama.com/api/usage?range=24h";

#[derive(Debug, Deserialize)]
struct BalanceResponse {
    included: Included,
    #[serde(default)]
    purchased: Option<Purchased>,
}

#[derive(Debug, Deserialize)]
struct Purchased {
    #[serde(default)]
    balance_usd: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Included {
    Standard(StandardIncluded),
    Legacy(LegacyIncluded),
}

#[derive(Debug, Deserialize)]
struct StandardIncluded {
    balance_usd: f64,
    #[serde(default)]
    allowance_usd: Option<f64>,
    #[serde(default)]
    period: Option<Period>,
}

#[derive(Debug, Deserialize)]
struct Period {
    #[serde(default)]
    until: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LegacyIncluded {
    #[serde(default)]
    session: Option<LegacyWindow>,
    #[serde(default)]
    weekly: Option<LegacyWindow>,
}

#[derive(Debug, Deserialize)]
struct LegacyWindow {
    remaining_percent: f64,
    #[serde(default)]
    resets_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UsageResponse {
    #[serde(default)]
    totals: Option<UsageTotals>,
}

#[derive(Debug, Deserialize)]
struct UsageTotals {
    #[serde(default)]
    usage_usd: Option<f64>,
    #[serde(default)]
    input_tokens: Option<i64>,
    #[serde(default)]
    output_tokens: Option<i64>,
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
) -> Result<NormalizedSnapshot, ProviderError> {
    if secret.trim().is_empty() {
        return Err(ProviderError::Config(
            "an Ollama API key is required".to_string(),
        ));
    }

    let (balance_value, rate_limit) = get_json_meta(client, BALANCE_URL, secret).await?;

    // The 24h usage endpoint is a bonus; a failure there must not hide a valid
    // balance reading. The reason is preserved in `raw_json.usage_error`.
    let (usage_value, usage_error) = match get_json(client, USAGE_URL, secret).await {
        Ok(value) => (Some(value), None),
        Err(error) => {
            tracing::warn!(%error, provider = "ollama", "usage endpoint failed");
            (None, Some(error.to_string()))
        }
    };

    let usage = usage_value.as_ref().and_then(|value| {
        UsageResponse::deserialize(value)
            .map_err(|error| {
                tracing::warn!(%error, provider = "ollama", "usage payload was not usable");
                error
            })
            .ok()
    });

    let mut snapshot = normalize(&balance_value, usage.as_ref())?;
    apply_rate_limit(&mut snapshot, rate_limit);

    let mut raw = json!({ "balance": balance_value, "usage": usage_value });
    if let (Some(object), Some(error)) = (raw.as_object_mut(), usage_error) {
        object.insert("usage_error".to_string(), Value::String(error));
    }
    snapshot.raw_json = raw;
    Ok(snapshot)
}

fn normalize(
    balance_value: &Value,
    usage: Option<&UsageResponse>,
) -> Result<NormalizedSnapshot, ProviderError> {
    let balance = BalanceResponse::deserialize(balance_value).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "ollama balance: {}",
            super::sanitize_error_text(&error.to_string(), 200)
        ))
    })?;

    let purchased = balance
        .purchased
        .as_ref()
        .and_then(|purchased| purchased.balance_usd)
        .filter(|value| value.is_finite());

    let (unit, remaining, limit_total, used, reset_at) = match &balance.included {
        Included::Standard(standard) => {
            if !standard.balance_usd.is_finite() {
                return Err(ProviderError::InvalidResponse(
                    "balance_usd was not finite".to_string(),
                ));
            }
            let allowance = standard.allowance_usd.filter(|value| value.is_finite());
            let used = allowance.and_then(|limit| used_from_limit(limit, standard.balance_usd));
            let reset_at = standard
                .period
                .as_ref()
                .and_then(|period| period.until.clone());
            (
                Unit::Usd,
                Some(standard.balance_usd),
                allowance,
                used,
                reset_at,
            )
        }
        Included::Legacy(legacy) => {
            let window = legacy
                .session
                .as_ref()
                .or(legacy.weekly.as_ref())
                .ok_or_else(|| {
                    ProviderError::InvalidResponse(
                        "legacy balance had neither session nor weekly window".to_string(),
                    )
                })?;
            let remaining = clamp_percent(window.remaining_percent).ok_or_else(|| {
                ProviderError::InvalidResponse(
                    "legacy remaining_percent was not finite".to_string(),
                )
            })?;
            let used = safe_sub(100.0, remaining).and_then(clamp_percent);
            (
                Unit::Percent,
                Some(remaining),
                Some(100.0),
                used,
                window.resets_at.clone(),
            )
        }
    };

    let mut snapshot = NormalizedSnapshot {
        unit,
        remaining,
        limit_total,
        used,
        secondary_balance: purchased,
        secondary_label: purchased.map(|_| "purchased_usd".to_string()),
        reset_at,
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
        raw_json: Value::Null,
    };

    if let Some(totals) = usage.and_then(|usage| usage.totals.as_ref()) {
        snapshot.usage_24h_usd = totals.usage_usd.filter(|value| value.is_finite());
        snapshot.input_tokens = totals.input_tokens.filter(|value| *value >= 0);
        snapshot.output_tokens = totals.output_tokens.filter(|value| *value >= 0);
        snapshot.usage_24h_tokens = match (totals.input_tokens, totals.output_tokens) {
            (Some(input), Some(output)) => input.checked_add(output).filter(|total| *total >= 0),
            (Some(input), None) => Some(input).filter(|total| *total >= 0),
            (None, Some(output)) => Some(output).filter(|total| *total >= 0),
            (None, None) => None,
        };
    }

    Ok(snapshot)
}

/// Extracts additional quota windows for the dashboard.
///
/// The standard/credit plan is fully described by the primary metric, so it
/// yields no extra windows. The legacy plan yields both the session and weekly
/// windows; the API layer removes whichever one became the primary metric.
pub(crate) fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    let balance_value = raw.get("balance").unwrap_or(raw);
    let balance = match BalanceResponse::deserialize(balance_value) {
        Ok(balance) => balance,
        Err(_) => {
            tracing::debug!(
                provider = "ollama",
                "quota_windows: balance payload was not usable"
            );
            return Vec::new();
        }
    };

    let windows = match &balance.included {
        Included::Standard(_) => Vec::new(),
        Included::Legacy(legacy) => {
            let mut windows = Vec::new();
            if let Some(session) = &legacy.session {
                if let Some(window) = legacy_window("Session", session) {
                    windows.push(window);
                }
            }
            if let Some(weekly) = &legacy.weekly {
                if let Some(window) = legacy_window("Weekly", weekly) {
                    windows.push(window);
                }
            }
            windows
        }
    };

    tracing::debug!(
        provider = "ollama",
        windows_count = windows.len(),
        "quota_windows called"
    );
    for window in &windows {
        tracing::debug!(
            provider = "ollama",
            label = %window.label,
            remaining = ?window.remaining,
            reset_at = ?window.reset_at,
            "quota window"
        );
    }
    windows
}

/// Independently tracked legacy Ollama quotas: session and weekly percentages.
///
/// The standard USD plan is fully described by its primary metric and yields
/// no per-quota balances.
pub(crate) fn quota_balances(raw: &Value) -> Vec<QuotaBalance> {
    let balance_value = raw.get("balance").unwrap_or(raw);
    let balance = match BalanceResponse::deserialize(balance_value) {
        Ok(balance) => balance,
        Err(_) => return Vec::new(),
    };

    let Included::Legacy(legacy) = &balance.included else {
        return Vec::new();
    };

    let mut balances = Vec::new();
    if let Some(remaining) = legacy
        .session
        .as_ref()
        .and_then(|session| clamp_percent(session.remaining_percent))
    {
        balances.push(QuotaBalance {
            quota_type: "session".to_string(),
            quota_label: "Session".to_string(),
            remaining: Some(remaining),
        });
    }
    if let Some(remaining) = legacy
        .weekly
        .as_ref()
        .and_then(|weekly| clamp_percent(weekly.remaining_percent))
    {
        balances.push(QuotaBalance {
            quota_type: "weekly".to_string(),
            quota_label: "Weekly".to_string(),
            remaining: Some(remaining),
        });
    }
    balances
}

fn legacy_window(label: &str, window: &LegacyWindow) -> Option<QuotaWindow> {
    let remaining = clamp_percent(window.remaining_percent)?;
    let used = safe_sub(100.0, remaining).and_then(clamp_percent);
    Some(QuotaWindow {
        label: label.to_string(),
        unit: Unit::Percent,
        remaining: Some(remaining),
        limit_total: Some(100.0),
        used,
        reset_at: window.resets_at.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STANDARD_BALANCE: &str =
        include_str!("../../tests/fixtures/ollama_balance_standard.json");
    const LEGACY_BALANCE: &str = include_str!("../../tests/fixtures/ollama_balance_legacy.json");
    const USAGE: &str = include_str!("../../tests/fixtures/ollama_usage_24h.json");

    fn value(raw: &str) -> Value {
        serde_json::from_str(raw).expect("fixture is valid JSON")
    }

    #[test]
    fn normalizes_standard_plan() {
        let snapshot = normalize(&value(STANDARD_BALANCE), None).expect("standard plan");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(72.5));
        assert_eq!(snapshot.limit_total, Some(100.0));
        assert_eq!(snapshot.used, Some(27.5));
        assert_eq!(snapshot.secondary_balance, Some(25.0));
        assert_eq!(snapshot.secondary_label.as_deref(), Some("purchased_usd"));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2026-10-15T09:30:00Z"));
    }

    #[test]
    fn normalizes_legacy_plan() {
        let snapshot = normalize(&value(LEGACY_BALANCE), None).expect("legacy plan");
        assert_eq!(snapshot.unit, Unit::Percent);
        assert_eq!(snapshot.remaining, Some(75.0));
        assert_eq!(snapshot.limit_total, Some(100.0));
        assert_eq!(snapshot.used, Some(25.0));
        assert_eq!(snapshot.secondary_balance, Some(25.0));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2026-10-01T07:00:00Z"));
    }

    #[test]
    fn merges_usage_totals() {
        let usage: UsageResponse =
            UsageResponse::deserialize(&value(USAGE)).expect("usage fixture");
        let snapshot = normalize(&value(STANDARD_BALANCE), Some(&usage)).expect("standard plan");
        assert_eq!(snapshot.usage_24h_usd, Some(0.01718));
        assert_eq!(snapshot.usage_24h_tokens, Some(119_600));
    }

    #[test]
    fn rejects_balance_without_plan_window() {
        let raw = value(r#"{"included": {}}"#);
        assert!(matches!(
            normalize(&raw, None),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn deserialization_errors_do_not_echo_secrets() {
        let raw = value(
            r#"{"included": {}, "purchased": {"balance_usd": "9f8e7d6c5b4a39281706f5e4d3c2b1a0"}}"#,
        );
        let message = normalize(&raw, None).expect_err("wrong shape").to_string();
        assert!(
            !message.contains("9f8e7d6c5b4a39281706f5e4d3c2b1a0"),
            "{message}"
        );
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn extracts_legacy_session_and_weekly_windows() {
        let windows = quota_windows(&value(LEGACY_BALANCE));
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].label, "Session");
        assert_eq!(windows[0].remaining, Some(75.0));
        assert_eq!(windows[0].reset_at.as_deref(), Some("2026-10-01T07:00:00Z"));
        assert_eq!(windows[1].label, "Weekly");
        assert_eq!(windows[1].remaining, Some(40.0));
        assert_eq!(windows[1].used, Some(60.0));
        assert_eq!(windows[1].reset_at.as_deref(), Some("2026-10-05T00:00:00Z"));
    }

    #[test]
    fn standard_plan_has_no_extra_windows() {
        assert!(quota_windows(&value(STANDARD_BALANCE)).is_empty());
    }

    #[test]
    fn extracts_windows_from_wrapped_raw_json() {
        let wrapped = json!({ "balance": value(LEGACY_BALANCE) });
        assert_eq!(quota_windows(&wrapped).len(), 2);
    }
}
