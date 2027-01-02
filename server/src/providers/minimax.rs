//! MiniMax adapter for both surfaces: pay-as-you-go balance and Token Plan.
//!
//! Which endpoint to call depends on the credential type, and MiniMax's own CLI
//! routes on the key prefix, so this adapter does the same instead of asking the
//! user to configure it. `sk-api-*` keys are pay-as-you-go; anything else is
//! treated as a subscription key. Set `config_json.product` to `payg` or
//! `token_plan` to override the guess.
//!
//! Neither endpoint is in the public API reference: the balance call is used by
//! the official CLI and the Token Plan call by community tooling, so the raw
//! payload is always kept and a changed envelope shows up as an error rather
//! than a plausible-looking number. See `docs/provider-research.md` §4.

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;

use super::{
    as_amount, clamp_percent, get_json, safe_div, safe_sub, ModelUsage, NormalizedSnapshot,
    ProviderError, QuotaWindow, Unit,
};

/// International surface.
const BASE_URL_INTL: &str = "https://api.minimax.io";
/// China mainland surface. It has repeatedly rejected Bearer keys with
/// `1004 "cookie is missing"`; keep it opt-in.
const BASE_URL_CN: &str = "https://api.minimaxi.com";

const BALANCE_PATH: &str = "/account/query_balance";
const TOKEN_PLAN_PATH: &str = "/v1/token_plan/remains";

/// Pay-as-you-go keys carry this prefix in both regions.
const PAYG_KEY_PREFIX: &str = "sk-api-";

/// Which MiniMax product an account uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Payg,
    TokenPlan,
}

impl Product {
    fn as_str(self) -> &'static str {
        match self {
            Self::Payg => "payg",
            Self::TokenPlan => "token_plan",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Payg => BALANCE_PATH,
            Self::TokenPlan => TOKEN_PLAN_PATH,
        }
    }

    /// `config_json.product` wins; otherwise the key prefix decides, matching
    /// the behaviour of the official CLI.
    fn resolve(secret: &str, config: &Value) -> Result<Self, ProviderError> {
        match config.get("product") {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) => {
                return match text.trim().to_ascii_lowercase().as_str() {
                    "payg" | "pay_as_you_go" | "balance" => Ok(Self::Payg),
                    "token_plan" | "token-plan" | "plan" | "subscription" => Ok(Self::TokenPlan),
                    other => Err(ProviderError::Config(format!(
                        "unknown MiniMax product {other:?} (expected \"payg\" or \"token_plan\")"
                    ))),
                };
            }
            Some(other) => {
                return Err(ProviderError::Config(format!(
                    "config_json.product must be a string, got {other}"
                )))
            }
        }

        if secret.trim().starts_with(PAYG_KEY_PREFIX) {
            Ok(Self::Payg)
        } else {
            Ok(Self::TokenPlan)
        }
    }
}

/// Reads the base URL from `config_json.region`, defaulting to the international
/// surface. Like the Kimi adapter, no `base_url` override is offered:
/// `config_json` is writable with any API credential, so a configurable host
/// would let a dashboard write leak the Bearer secret to an arbitrary server.
fn base_url(config: &Value) -> Result<&'static str, ProviderError> {
    let raw = match config.get("region") {
        None | Some(Value::Null) => return Ok(BASE_URL_INTL),
        Some(Value::String(text)) => text.trim().to_ascii_lowercase(),
        Some(other) => {
            return Err(ProviderError::Config(format!(
                "config_json.region must be a string, got {other}"
            )))
        }
    };

    match raw.as_str() {
        "" | "intl" | "international" | "global" | "minimax_io" => Ok(BASE_URL_INTL),
        "cn" | "china" | "minimaxi" | "minimaxi_com" => Ok(BASE_URL_CN),
        other => Err(ProviderError::Config(format!(
            "unknown MiniMax region {other:?} (expected \"intl\" or \"cn\")"
        ))),
    }
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    if secret.trim().is_empty() {
        return Err(ProviderError::Config(
            "a MiniMax API key is required".to_string(),
        ));
    }

    let product = Product::resolve(secret, config)?;
    let url = format!("{}{}", base_url(config)?, product.path());
    let value = get_json(client, &url, secret).await?;
    normalize(&value, product)
}

/// Turns a MiniMax payload into a snapshot.
///
/// Pure so both surfaces stay testable without a network.
fn normalize(value: &Value, product: Product) -> Result<NormalizedSnapshot, ProviderError> {
    // `base_resp.status_code` is the real error signal on both endpoints; an
    // HTTP 200 with a non-zero status still means failure.
    if let Some(code) = value
        .get("base_resp")
        .and_then(|resp| resp.get("status_code"))
        .and_then(as_integer)
    {
        if code != 0 {
            let message = super::sanitize_error_text(
                value
                    .get("base_resp")
                    .and_then(|resp| resp.get("status_msg"))
                    .and_then(Value::as_str)
                    .unwrap_or("no status_msg"),
                200,
            );
            return Err(ProviderError::InvalidResponse(format!(
                "minimax {} returned status_code {code}: {message}",
                product.as_str()
            )));
        }
    }

    match product {
        Product::Payg => normalize_balance(value, product),
        Product::TokenPlan => normalize_token_plan(value, product),
    }
}

fn normalize_balance(value: &Value, product: Product) -> Result<NormalizedSnapshot, ProviderError> {
    let available = value
        .get("available_amount")
        .and_then(as_amount)
        .ok_or_else(|| {
            ProviderError::InvalidResponse("minimax balance had no available_amount".to_string())
        })?;

    let voucher = value.get("voucher_balance").and_then(as_amount);
    let owed = value.get("owed_amount").and_then(as_amount);

    // Debt is invisible in `available_amount`, so surface it next to it.
    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(
            "llm_stats_product".to_string(),
            Value::String(product.as_str().to_string()),
        );
        if let Some(owed) = owed {
            object.insert("llm_stats_owed_amount".to_string(), Value::from(owed));
        }
    }

    Ok(NormalizedSnapshot {
        unit: Unit::Usd,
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

fn normalize_token_plan(
    value: &Value,
    product: Product,
) -> Result<NormalizedSnapshot, ProviderError> {
    let windows = token_plan_windows(value);
    let primary = windows.iter().reduce(|best, window| {
        if window.remaining.unwrap_or(f64::MAX) < best.remaining.unwrap_or(f64::MAX) {
            window
        } else {
            best
        }
    });

    let primary = primary.ok_or_else(|| {
        ProviderError::InvalidResponse(
            "minimax token plan had no usable model_remains window".to_string(),
        )
    })?;

    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(
            "llm_stats_product".to_string(),
            Value::String(product.as_str().to_string()),
        );
    }

    Ok(NormalizedSnapshot {
        unit: Unit::Percent,
        remaining: primary.remaining,
        limit_total: Some(100.0),
        used: primary.used,
        secondary_balance: None,
        secondary_label: None,
        reset_at: primary.reset_at.clone(),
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

/// Extracts the session and weekly windows of a Token Plan payload.
///
/// Also used for stored snapshots, so it must never fail: an unusable payload
/// simply yields no windows. Accounts with several rate-limited models get one
/// pair per model, named in the label, because each model has its own counters.
pub(crate) fn token_plan_windows(value: &Value) -> Vec<QuotaWindow> {
    let models = match value.get("model_remains").and_then(Value::as_array) {
        Some(models) => models,
        None => return Vec::new(),
    };

    let mut windows = Vec::new();
    for model in models {
        let name = model
            .get("model_name")
            .and_then(Value::as_str)
            .unwrap_or("MiniMax");
        let suffix = if models.len() > 1 {
            format!(" · {name}")
        } else {
            String::new()
        };

        // Prefer the explicit `*_remaining_percent` fields: `*_usage_count` is
        // mislabelled upstream and holds the *remaining* request count.
        if let Some(window) = percent_window(
            &format!("Session (5h){suffix}"),
            model
                .get("current_interval_remaining_percent")
                .and_then(as_amount),
            model
                .get("current_interval_total_count")
                .and_then(as_amount),
            model
                .get("current_interval_usage_count")
                .and_then(as_amount),
            model.get("end_time").and_then(as_millis),
        ) {
            windows.push(window);
        }

        if let Some(window) = percent_window(
            &format!("Weekly{suffix}"),
            model
                .get("current_weekly_remaining_percent")
                .and_then(as_amount),
            model.get("current_weekly_total_count").and_then(as_amount),
            model.get("current_weekly_usage_count").and_then(as_amount),
            model.get("weekly_end_time").and_then(as_millis),
        ) {
            windows.push(window);
        }
    }

    windows
}

/// Builds one percentage window from either a documented percent field or the
/// request counters.
fn percent_window(
    label: &str,
    percent: Option<f64>,
    total: Option<f64>,
    remaining_count: Option<f64>,
    reset_ms: Option<i64>,
) -> Option<QuotaWindow> {
    let remaining = clamp_percent(percent.or_else(|| {
        let total = total?;
        // The counter field is the REMAINING amount despite its name, so a
        // missing percentage is derived as remaining/total, never the inverse.
        if total <= 0.0 {
            return None;
        }
        let remaining_count = remaining_count?;
        safe_div(remaining_count, total).map(|ratio| ratio * 100.0)
    })?)?;

    let used = safe_sub(100.0, remaining).and_then(clamp_percent);
    Some(QuotaWindow {
        label: label.to_string(),
        unit: Unit::Percent,
        remaining: Some(remaining),
        limit_total: Some(100.0),
        used,
        reset_at: reset_ms.and_then(ms_to_rfc3339),
    })
}

pub(crate) fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    // Pay-as-you-go snapshots carry no windows; only the plan payload does.
    token_plan_windows(raw)
}

/// Per-model usage derived from the Token Plan `model_remains[]` entries.
///
/// The reported figure is the used percentage of each model's session (5h)
/// window, falling back to the weekly window when the session counters are
/// absent. Sorted from most to least used so the chart reads directly.
pub(crate) fn model_usage(value: &Value) -> Vec<ModelUsage> {
    let Some(models) = value.get("model_remains").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut usage = Vec::new();
    for model in models {
        let Some(name) = model
            .get("model_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };

        let used = percent_window(
            name,
            model
                .get("current_interval_remaining_percent")
                .and_then(as_amount),
            model
                .get("current_interval_total_count")
                .and_then(as_amount),
            model
                .get("current_interval_usage_count")
                .and_then(as_amount),
            None,
        )
        .and_then(|window| window.used)
        .or_else(|| {
            percent_window(
                name,
                model
                    .get("current_weekly_remaining_percent")
                    .and_then(as_amount),
                model.get("current_weekly_total_count").and_then(as_amount),
                model.get("current_weekly_usage_count").and_then(as_amount),
                None,
            )
            .and_then(|window| window.used)
        });

        if let Some(used) = used {
            usage.push(ModelUsage {
                model_name: name.to_string(),
                usage: used,
                unit: Unit::Percent,
            });
        }
    }

    usage.sort_by(|left, right| right.usage.total_cmp(&left.usage));
    usage
}

/// Timestamps on this API are epoch milliseconds; a value in seconds would land
/// in 1970, so reject anything that is not plausibly milliseconds.
fn as_millis(value: &Value) -> Option<i64> {
    let raw = match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|v| v as i64)),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }?;
    if (1_000_000_000_000..=4_102_444_800_000).contains(&raw) {
        Some(raw)
    } else {
        None
    }
}

fn as_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn ms_to_rfc3339(milliseconds: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(milliseconds)
        .map(|timestamp| timestamp.to_rfc3339_opts(SecondsFormat::Secs, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BALANCE_FIXTURE: &str = include_str!("../../tests/fixtures/minimax_balance.json");
    const TOKEN_PLAN_FIXTURE: &str = include_str!("../../tests/fixtures/minimax_token_plan.json");

    fn fixture(raw: &str) -> Value {
        serde_json::from_str(raw).expect("fixture is valid JSON")
    }

    #[test]
    fn normalizes_payg_balance() {
        let snapshot = normalize(&fixture(BALANCE_FIXTURE), Product::Payg).expect("balance");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(10.0));
        assert_eq!(snapshot.secondary_balance, Some(2.0));
        assert_eq!(snapshot.secondary_label.as_deref(), Some("voucher_balance"));
        assert_eq!(snapshot.reset_at, None);
        assert_eq!(
            snapshot.raw_json["llm_stats_owed_amount"].as_f64(),
            Some(0.0)
        );
    }

    #[test]
    fn reports_debt_and_rejects_error_codes() {
        let value = json!({
            "available_amount": "0.0000",
            "owed_amount": "3.5000",
            "base_resp": { "status_code": 0 }
        });
        let snapshot = normalize(&value, Product::Payg).expect("debt payload");
        assert_eq!(snapshot.remaining, Some(0.0));
        assert_eq!(
            snapshot.raw_json["llm_stats_owed_amount"].as_f64(),
            Some(3.5)
        );

        let failing = json!({ "available_amount": "1.0", "base_resp": { "status_code": 1008 } });
        assert!(matches!(
            normalize(&failing, Product::Payg),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn balance_requires_an_available_amount() {
        let value = json!({ "cash_balance": "1.0" });
        assert!(matches!(
            normalize(&value, Product::Payg),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn token_plan_prefers_percentage_fields() {
        let snapshot =
            normalize(&fixture(TOKEN_PLAN_FIXTURE), Product::TokenPlan).expect("token plan");
        assert_eq!(snapshot.unit, Unit::Percent);
        // The 5h session is the binding window: 6.5% left against 77.5% weekly.
        assert_eq!(snapshot.remaining, Some(6.5));
        assert_eq!(snapshot.used, Some(93.5));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2024-04-12T21:00:00Z"));
    }

    #[test]
    fn token_plan_exposes_session_and_weekly_windows() {
        let windows = quota_windows(&fixture(TOKEN_PLAN_FIXTURE));
        let labels: Vec<&str> = windows.iter().map(|window| window.label.as_str()).collect();
        assert_eq!(labels, vec!["Session (5h)", "Weekly"]);
        assert_eq!(windows[0].remaining, Some(6.5));
        assert_eq!(windows[1].remaining, Some(77.5));
        assert_eq!(windows[1].unit, Unit::Percent);
    }

    #[test]
    fn token_plan_derives_percentage_from_counters_when_missing() {
        // No percentage fields: `current_interval_usage_count` is the REMAINING
        // count, so 150 of 200 is 75% left.
        let value = json!({
            "model_remains": [{
                "model_name": "MiniMax-M2.7",
                "current_interval_total_count": 200,
                "current_interval_usage_count": 150
            }]
        });
        let windows = quota_windows(&value);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Session (5h)");
        assert_eq!(windows[0].remaining, Some(75.0));
    }

    #[test]
    fn token_plan_labels_models_when_several_are_present() {
        let value = json!({
            "model_remains": [
                { "model_name": "a", "current_interval_remaining_percent": 50.0 },
                { "model_name": "b", "current_interval_remaining_percent": 25.0 }
            ]
        });
        let windows = quota_windows(&value);
        let labels: Vec<&str> = windows.iter().map(|window| window.label.as_str()).collect();
        assert_eq!(labels, vec!["Session (5h) · a", "Session (5h) · b"]);
    }

    #[test]
    fn token_plan_without_windows_is_an_error() {
        let value = json!({ "model_remains": [], "base_resp": { "status_code": 0 } });
        assert!(matches!(
            normalize(&value, Product::TokenPlan),
            Err(ProviderError::InvalidResponse(_))
        ));
        assert!(quota_windows(&json!({ "unrelated": true })).is_empty());
    }

    #[test]
    fn zero_total_counter_does_not_divide() {
        let value = json!({
            "model_remains": [{ "current_interval_total_count": 0, "current_interval_usage_count": 0 }]
        });
        assert!(quota_windows(&value).is_empty());
    }

    #[test]
    fn product_is_routed_by_key_prefix() {
        assert_eq!(
            Product::resolve("sk-api-abcdef", &json!({})).expect("payg key"),
            Product::Payg
        );
        assert_eq!(
            Product::resolve("sk-coding-abcdef", &json!({})).expect("plan key"),
            Product::TokenPlan
        );
    }

    #[test]
    fn explicit_product_overrides_the_prefix() {
        assert_eq!(
            Product::resolve("sk-api-abcdef", &json!({ "product": "token_plan" }))
                .expect("override"),
            Product::TokenPlan
        );
        assert!(matches!(
            Product::resolve("x", &json!({ "product": "other" })),
            Err(ProviderError::Config(_))
        ));
        assert!(matches!(
            Product::resolve("x", &json!({ "product": 3 })),
            Err(ProviderError::Config(_))
        ));
    }

    #[test]
    fn region_selects_the_host() {
        assert_eq!(base_url(&json!({})).expect("default"), BASE_URL_INTL);
        assert_eq!(
            base_url(&json!({ "region": "cn" })).expect("cn"),
            BASE_URL_CN
        );
        assert!(base_url(&json!({ "region": "eu" })).is_err());
        assert!(base_url(&json!({ "region": 1 })).is_err());
    }

    #[test]
    fn epoch_seconds_are_not_mistaken_for_milliseconds() {
        assert_eq!(as_millis(&json!(1712956800)), None);
        assert_eq!(as_millis(&json!(1712956800000_i64)), Some(1712956800000));
        assert_eq!(
            ms_to_rfc3339(1712956800000).as_deref(),
            Some("2024-04-12T21:20:00Z")
        );
    }

    #[test]
    fn model_usage_reads_used_percent_per_model() {
        let value = json!({
            "model_remains": [
                {
                    "model_name": "MiniMax-M2.7",
                    "current_interval_total_count": 200,
                    "current_interval_usage_count": 13,
                    "current_interval_remaining_percent": 6.5
                },
                {
                    "model_name": "MiniMax-M1",
                    "current_interval_remaining_percent": 40.0
                }
            ]
        });
        let usage = model_usage(&value);
        assert_eq!(usage.len(), 2);
        assert_eq!(usage[0].model_name, "MiniMax-M2.7");
        assert_eq!(usage[0].unit, Unit::Percent);
        assert!((usage[0].usage - 93.5).abs() < 1e-6);
        assert_eq!(usage[1].model_name, "MiniMax-M1");
        assert!((usage[1].usage - 60.0).abs() < 1e-6);
    }

    #[test]
    fn model_usage_falls_back_to_weekly_and_skips_unusable_entries() {
        let value = json!({
            "model_remains": [
                {
                    "model_name": "MiniMax-M2.7",
                    "current_weekly_remaining_percent": 77.5
                },
                { "model_name": "" },
                { "current_interval_remaining_percent": 50.0 }
            ]
        });
        let usage = model_usage(&value);
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].model_name, "MiniMax-M2.7");
        assert!((usage[0].usage - 22.5).abs() < 1e-6);
    }
}
