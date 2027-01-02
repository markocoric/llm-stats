//! Kimi For Coding (subscription) adapter.
//!
//! The usage endpoint is internal and only observed through community tooling
//! (`MoonshotAI/kimi-cli`, third-party quota trackers); there is no live capture
//! of a success payload yet. See `docs/provider-research.md` §1.2 and §1.3.
//!
//! The payload is parsed defensively because several field shapes are unstable:
//!
//! * numbers arrive as **strings** (`"100"`, `"57"`), so every count is read
//!   through the shared numeric parser;
//! * `usage.used` and `totalQuota.used` may be **absent** (not `"0"`), so a
//!   derived value comes from `limit - remaining` and never from an assumed
//!   zero;
//! * `timeUnit` carries a `TIME_UNIT_` prefix (`TIME_UNIT_MINUTE`), which is
//!   stripped before a duration is turned into a window label;
//! * `resetTime` has several spellings (`reset_at`, `resetAt`, `reset_time`) and
//!   is only kept when it parses as RFC3339;
//! * **`totalQuota` is a freeze flag, not a gauge.** Its `remaining` stays
//!   sticky at `"99"` in both the frozen and the healthy state, so
//!   `limit - remaining` would raise a false alarm. It is surfaced as a
//!   boolean-style window (`remaining = 0`, label "Monthly quota frozen"), never
//!   as a percentage bar.
//!
//! `parallel.limit` is a concurrency cap, not a time window, and is ignored.
//!
//! There is no `base_url` override and no region: `config_json` is writable with
//! any API credential, so a configurable host would let a dashboard write leak
//! the Bearer secret to an arbitrary server.

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;

use super::{
    as_amount, clamp_percent, get_json, ratio_to_percent, safe_div, safe_mul, safe_sub,
    NormalizedSnapshot, ProviderError, QuotaWindow, Unit,
};

const BASE_URL: &str = "https://api.kimi.com";
const USAGES_PATH: &str = "/coding/v1/usages";

/// Raw-payload marker naming the product, mirroring MiniMax's
/// `llm_stats_product`.
const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "coding";
/// Whether the monthly membership quota froze the plan (`totalQuota.used > 0`).
const FROZEN_KEY: &str = "llm_stats_frozen";

/// Reset field spellings seen in the wild, tried in order.
const RESET_KEYS: [&str; 4] = ["resetTime", "reset_at", "resetAt", "reset_time"];

/// The 5h session label, shared by the ratio window and the counts fallback.
const SESSION_LABEL: &str = "Session (5h)";

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    if secret.trim().is_empty() {
        return Err(ProviderError::Config(
            "a Kimi For Coding API key is required".to_string(),
        ));
    }

    // No config keys are read on purpose: no `base_url` override (it would leak
    // the Bearer secret to a host chosen by a dashboard write) and no region.
    let _ = config;

    let url = format!("{BASE_URL}{USAGES_PATH}");
    let value = get_json(client, &url, secret).await?;
    normalize(&value)
}

/// Turns a Kimi For Coding usage payload into a snapshot.
///
/// Pure so the parser stays testable without a network.
fn normalize(value: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let primary = primary_window(value).ok_or_else(|| {
        ProviderError::InvalidResponse("kimi coding returned no usable usage windows".to_string())
    })?;

    let frozen = is_frozen(value);

    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
        object.insert(FROZEN_KEY.to_string(), Value::Bool(frozen));
    }

    Ok(NormalizedSnapshot {
        unit: primary.unit,
        remaining: primary.remaining,
        limit_total: primary.limit_total,
        used: primary.used,
        secondary_balance: None,
        secondary_label: None,
        reset_at: primary.reset_at,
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

/// Picks the primary metric: the 5h session ratio, then the 5h counts window,
/// then the tightest remaining percentage window.
fn primary_window(value: &Value) -> Option<QuotaWindow> {
    if let Some(window) = value
        .pointer("/usages/limit_5h")
        .and_then(|block| ratio_window(block, SESSION_LABEL))
    {
        return Some(window);
    }

    if let Some(window) = five_hour_limit_window(value) {
        return Some(window);
    }

    percent_windows(value)
        .into_iter()
        .filter(|window| window.remaining.is_some())
        .min_by(|left, right| {
            left.remaining
                .unwrap_or(f64::MAX)
                .total_cmp(&right.remaining.unwrap_or(f64::MAX))
        })
}

/// Every additional quota window, in a stable order.
///
/// Also used for stored snapshots, so it must never fail: an unusable payload
/// simply yields no windows.
pub(crate) fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    let mut windows = percent_windows(raw);

    if let Some(limits) = raw.get("limits").and_then(Value::as_array) {
        for limit in limits {
            if let Some(window) = credit_window(limit) {
                windows.push(window);
            }
        }
    }

    if let Some(window) = freeze_window(raw) {
        windows.push(window);
    }

    dedupe(windows)
}

/// The percentage windows derived from `usages.*` and the `usage` block.
fn percent_windows(value: &Value) -> Vec<QuotaWindow> {
    let mut windows = Vec::new();

    if let Some(block) = value.pointer("/usages/limit_5h") {
        if let Some(window) = ratio_window(block, SESSION_LABEL) {
            windows.push(window);
        }
    }

    if let Some(window) = usage_weekly_window(value) {
        windows.push(window);
    }

    // Only one weekly block is expected; accept either spelling.
    if let Some(block) = ["limit_week", "limit_weekly"]
        .iter()
        .find_map(|key| value.pointer(&format!("/usages/{key}")))
    {
        if let Some(window) = ratio_window(block, "Weekly") {
            windows.push(window);
        }
    }

    if let Some(block) = value.pointer("/usages/limit_month_total") {
        if let Some(window) = ratio_window(block, "Monthly total") {
            windows.push(window);
        }
    }

    if let Some(block) = value.pointer("/usages/limit_month_code") {
        if let Some(window) = ratio_window(block, "Monthly code") {
            windows.push(window);
        }
    }

    windows
}

/// Builds a percentage window from a `used_ratio` block (0..1).
fn ratio_window(block: &Value, label: &str) -> Option<QuotaWindow> {
    let ratio = block.get("used_ratio").and_then(as_amount)?;
    let used = ratio_to_percent(ratio)?;
    let remaining = safe_sub(100.0, used).and_then(clamp_percent)?;

    Some(QuotaWindow {
        label: label.to_string(),
        unit: Unit::Percent,
        remaining: Some(remaining),
        limit_total: Some(100.0),
        used: Some(used),
        reset_at: reset_field(block),
    })
}

/// The `usage` block is a weekly window expressed as `remaining / limit`.
fn usage_weekly_window(value: &Value) -> Option<QuotaWindow> {
    let usage = value.get("usage")?;
    let limit = usage.get("limit").and_then(as_amount)?;
    if limit <= 0.0 {
        return None;
    }

    // `remaining` is authoritative; when it is absent the used count is only a
    // fallback, and a missing used count must never be read as zero usage.
    let remaining_count = usage.get("remaining").and_then(as_amount).or_else(|| {
        usage
            .get("used")
            .and_then(as_amount)
            .and_then(|used| safe_sub(limit, used))
    })?;
    let remaining = counts_to_percent(limit, remaining_count)?;
    let used = safe_sub(100.0, remaining).and_then(clamp_percent);

    Some(QuotaWindow {
        label: "Weekly".to_string(),
        unit: Unit::Percent,
        remaining: Some(remaining),
        limit_total: Some(100.0),
        used,
        reset_at: reset_field(usage),
    })
}

/// Derives a 0..100 percentage from `remaining / limit`.
fn counts_to_percent(limit: f64, remaining: f64) -> Option<f64> {
    if limit <= 0.0 {
        return None;
    }
    let ratio = safe_div(remaining, limit)?;
    clamp_percent(safe_mul(ratio, 100.0)?)
}

/// Fallback for a payload where `usages.limit_5h` is missing: the 5h entry of
/// `limits[]` carries counts instead of a ratio.
fn five_hour_limit_window(value: &Value) -> Option<QuotaWindow> {
    let limits = value.get("limits").and_then(Value::as_array)?;

    for limit in limits {
        let Some(window) = limit.get("window") else {
            continue;
        };
        if !is_five_hour(window) {
            continue;
        }
        let Some(detail) = limit.get("detail") else {
            continue;
        };
        let Some(total) = detail.get("limit").and_then(as_amount) else {
            continue;
        };
        if total <= 0.0 {
            continue;
        }
        let Some(used_count) = detail.get("used").and_then(as_amount).or_else(|| {
            let remaining = detail.get("remaining").and_then(as_amount)?;
            safe_sub(total, remaining)
        }) else {
            continue;
        };
        let Some(used) = safe_div(used_count, total)
            .and_then(|ratio| safe_mul(ratio, 100.0))
            .and_then(clamp_percent)
        else {
            continue;
        };
        let Some(remaining) = safe_sub(100.0, used).and_then(clamp_percent) else {
            continue;
        };

        return Some(QuotaWindow {
            label: SESSION_LABEL.to_string(),
            unit: Unit::Percent,
            remaining: Some(remaining),
            limit_total: Some(100.0),
            used: Some(used),
            reset_at: reset_field(detail),
        });
    }

    None
}

/// Builds a request/token count window from one `limits[]` entry.
///
/// The unit is credits: these are counts, not percentages.
fn credit_window(limit: &Value) -> Option<QuotaWindow> {
    let label = limit.get("window").and_then(window_label)?;
    let detail = limit.get("detail")?;

    let total = detail.get("limit").and_then(as_amount);
    let used_field = detail.get("used").and_then(as_amount);
    let remaining_field = detail.get("remaining").and_then(as_amount);

    // A missing `used` is derived, never assumed to be zero.
    let used = used_field.or_else(|| {
        let total = total?;
        let remaining = remaining_field?;
        safe_sub(total, remaining)
    });
    let remaining = remaining_field.or_else(|| {
        let total = total?;
        let used = used?;
        safe_sub(total, used)
    });

    if used.is_none() && remaining.is_none() {
        return None;
    }

    Some(QuotaWindow {
        label,
        unit: Unit::Credits,
        remaining,
        limit_total: total,
        used,
        reset_at: reset_field(detail),
    })
}

/// True when the monthly membership cap froze the plan.
///
/// `used` is present and `> 0`; an absent or zero value is healthy. `remaining`
/// is deliberately ignored because it is sticky at `"99"` in both states.
fn is_frozen(value: &Value) -> bool {
    value
        .get("totalQuota")
        .and_then(|quota| quota.get("used"))
        .and_then(as_amount)
        .is_some_and(|used| used > 0.0)
}

/// Surfaces the freeze flag as a zero-remaining window with an explicit label.
fn freeze_window(value: &Value) -> Option<QuotaWindow> {
    if !is_frozen(value) {
        return None;
    }

    Some(QuotaWindow {
        label: "Monthly quota frozen".to_string(),
        unit: Unit::Percent,
        remaining: Some(0.0),
        limit_total: Some(100.0),
        used: Some(100.0),
        reset_at: None,
    })
}

/// Turns a `window` object (`duration` + `timeUnit`) into a stable label.
fn window_label(window: &Value) -> Option<String> {
    let (duration, unit) = window_parts(window)?;
    if (duration == 300.0 && unit == "minute") || (duration == 5.0 && unit == "hour") {
        return Some("Rate (5h)".to_string());
    }
    if duration == 1.0 && unit == "day" {
        return Some("Rate (daily)".to_string());
    }
    if (duration == 7.0 && unit == "day") || (duration == 10_080.0 && unit == "minute") {
        return Some("Rate (weekly)".to_string());
    }
    Some(format!("Rate ({} {unit})", format_duration(duration)))
}

/// Reads `duration` and a `TIME_UNIT_`-stripped, lower-case unit.
fn window_parts(window: &Value) -> Option<(f64, String)> {
    let duration = window.get("duration").and_then(as_amount)?;
    let raw_unit = window.get("timeUnit").and_then(Value::as_str)?.trim();
    let unit = raw_unit
        .strip_prefix("TIME_UNIT_")
        .or_else(|| raw_unit.strip_prefix("time_unit_"))
        .unwrap_or(raw_unit)
        .to_ascii_lowercase();
    Some((duration, unit))
}

fn is_five_hour(window: &Value) -> bool {
    match window_parts(window) {
        Some((duration, unit)) => {
            (duration == 300.0 && unit == "minute") || (duration == 5.0 && unit == "hour")
        }
        None => false,
    }
}

fn format_duration(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < i64::MAX as f64 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

/// Reads the first reset field that parses as RFC3339.
fn reset_field(object: &Value) -> Option<String> {
    RESET_KEYS
        .iter()
        .filter_map(|key| object.get(*key).and_then(Value::as_str))
        .find_map(normalize_rfc3339)
}

/// Normalizes an RFC3339 timestamp; an unparseable value is dropped rather than
/// stored as an unusable reset.
fn normalize_rfc3339(raw: &str) -> Option<String> {
    DateTime::parse_from_rfc3339(raw.trim())
        .ok()
        .map(|timestamp| {
            timestamp
                .with_timezone(&Utc)
                .to_rfc3339_opts(SecondsFormat::Secs, true)
        })
}

/// Drops windows that are indistinguishable (label, unit, remaining and reset),
/// which can happen when both `usage` and a `usages.limit_week` block are
/// present. `remaining` is compared with a tolerance because the two sources
/// can differ by an ulp after their percentage conversions.
fn dedupe(windows: Vec<QuotaWindow>) -> Vec<QuotaWindow> {
    let mut unique: Vec<QuotaWindow> = Vec::with_capacity(windows.len());
    for window in windows {
        let duplicate = unique.iter().any(|seen| {
            seen.label == window.label
                && seen.unit == window.unit
                && match (seen.remaining, window.remaining) {
                    (Some(left), Some(right)) => (left - right).abs() < 1e-6,
                    (None, None) => true,
                    _ => false,
                }
                && seen.reset_at == window.reset_at
        });
        if !duplicate {
            unique.push(window);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Synthetic stand-in for the community-documented shape; this is **not** a
    /// live capture. `docs/provider-research.md` §1.2 describes the envelope.
    const USAGES_FIXTURE: &str = include_str!("../../tests/fixtures/kimi_coding_usages.json");

    fn fixture(raw: &str) -> Value {
        serde_json::from_str(raw).expect("fixture is valid JSON")
    }

    fn assert_close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("expected a numeric value");
        assert!(
            (actual - expected).abs() < 1e-9,
            "{actual} is not close to {expected}"
        );
    }

    /// Field-level fingerprint, so two payloads can be compared without
    /// deriving `PartialEq` on `QuotaWindow`.
    type WindowFingerprint = (
        String,
        Unit,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<String>,
    );

    fn fingerprint(windows: &[QuotaWindow]) -> Vec<WindowFingerprint> {
        windows
            .iter()
            .map(|window| {
                (
                    window.label.clone(),
                    window.unit,
                    window.remaining,
                    window.limit_total,
                    window.used,
                    window.reset_at.clone(),
                )
            })
            .collect()
    }

    #[test]
    fn normalizes_the_five_hour_ratio_as_primary() {
        let snapshot = normalize(&fixture(USAGES_FIXTURE)).expect("usage payload");
        assert_eq!(snapshot.unit, Unit::Percent);
        assert_close(snapshot.used, 15.59);
        assert_close(snapshot.remaining, 84.41);
        assert_eq!(snapshot.limit_total, Some(100.0));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2026-09-23T04:08:05Z"));
        assert_eq!(snapshot.raw_json[PRODUCT_KEY].as_str(), Some("coding"));
        assert_eq!(snapshot.raw_json[FROZEN_KEY].as_bool(), Some(true));
    }

    #[test]
    fn exposes_every_window_with_the_expected_unit() {
        let windows = quota_windows(&fixture(USAGES_FIXTURE));
        let labels: Vec<&str> = windows.iter().map(|window| window.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "Session (5h)",
                "Weekly",
                "Monthly total",
                "Monthly code",
                "Rate (5h)",
                "Monthly quota frozen",
            ]
        );

        let units: Vec<Unit> = windows.iter().map(|window| window.unit).collect();
        assert_eq!(
            units,
            vec![
                Unit::Percent,
                Unit::Percent,
                Unit::Percent,
                Unit::Percent,
                Unit::Credits,
                Unit::Percent,
            ]
        );

        // The limits[] entry is a request/token count window.
        assert_eq!(windows[4].limit_total, Some(100.0));
        assert_eq!(windows[4].used, Some(57.0));
        assert_eq!(windows[4].remaining, Some(43.0));
        assert_eq!(windows[4].reset_at.as_deref(), Some("2026-09-23T04:08:05Z"));

        // The freeze flag never becomes a percentage bar.
        assert_eq!(windows[5].remaining, Some(0.0));
        assert_eq!(windows[5].used, Some(100.0));
        assert_eq!(windows[5].reset_at, None);
    }

    #[test]
    fn monthly_windows_reflect_used_ratio() {
        let windows = quota_windows(&fixture(USAGES_FIXTURE));
        assert_close(windows[2].used, 42.0);
        assert_close(windows[2].remaining, 58.0);
        assert_close(windows[3].used, 0.0);
        assert_close(windows[3].remaining, 100.0);
    }

    #[test]
    fn string_and_number_counts_parse_the_same() {
        let detail = |limit: Value, used: Value, remaining: Value| {
            json!({
                "limits": [{
                    "window": { "duration": 300, "timeUnit": "TIME_UNIT_MINUTE" },
                    "detail": {
                        "limit": limit,
                        "used": used,
                        "remaining": remaining,
                        "resetTime": "2026-09-23T04:08:05Z"
                    }
                }]
            })
        };

        let strings = detail(json!("100"), json!("57"), json!("43"));
        let numbers = detail(json!(100), json!(57), json!(43));

        assert_eq!(
            fingerprint(&quota_windows(&strings)),
            fingerprint(&quota_windows(&numbers))
        );
        let string_snapshot = normalize(&strings).expect("string counts");
        let number_snapshot = normalize(&numbers).expect("number counts");
        assert_close(string_snapshot.used, 57.0);
        assert_close(number_snapshot.used, 57.0);
        assert_close(string_snapshot.remaining, 43.0);
        assert_close(number_snapshot.remaining, 43.0);
    }

    #[test]
    fn usage_used_is_derived_from_limit_minus_remaining() {
        // `used` is absent, not `"0"`; the used percentage must be 15, not 0.
        let value = json!({
            "usage": {
                "limit": "100",
                "remaining": "85",
                "resetTime": "2026-09-23T04:08:05Z"
            }
        });
        let windows = quota_windows(&value);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Weekly");
        assert_close(windows[0].remaining, 85.0);
        assert_close(windows[0].used, 15.0);

        let snapshot = normalize(&value).expect("weekly fallback");
        assert_close(snapshot.used, 15.0);
        assert_close(snapshot.remaining, 85.0);
    }

    #[test]
    fn sticky_total_quota_remaining_does_not_freeze() {
        for used in [json!(null), json!("0"), json!(0)] {
            let mut quota = json!({ "limit": "100", "remaining": "99" });
            if !used.is_null() {
                quota["used"] = used;
            }
            let value = json!({
                "totalQuota": quota,
                "usages": { "limit_5h": { "used_ratio": 0.1 } }
            });

            let windows = quota_windows(&value);
            assert!(
                !windows.iter().any(|window| window.label.contains("frozen")),
                "a healthy totalQuota must not freeze"
            );
            let snapshot = normalize(&value).expect("healthy payload");
            assert_eq!(snapshot.raw_json[FROZEN_KEY].as_bool(), Some(false));
        }
    }

    #[test]
    fn five_hour_minute_window_is_labelled_rate_5h() {
        let value = json!({
            "limits": [{
                "window": { "duration": 300, "timeUnit": "TIME_UNIT_MINUTE" },
                "detail": { "limit": "100", "used": "57", "remaining": "43" }
            }]
        });
        let windows = quota_windows(&value);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Rate (5h)");
        assert_eq!(windows[0].unit, Unit::Credits);
    }

    #[test]
    fn rate_labels_cover_daily_weekly_and_other_units() {
        let cases = [
            (
                json!({ "duration": 1, "timeUnit": "TIME_UNIT_DAY" }),
                "Rate (daily)",
            ),
            (
                json!({ "duration": 7, "timeUnit": "TIME_UNIT_DAY" }),
                "Rate (weekly)",
            ),
            (
                json!({ "duration": 10080, "timeUnit": "TIME_UNIT_MINUTE" }),
                "Rate (weekly)",
            ),
            (
                json!({ "duration": 2, "timeUnit": "TIME_UNIT_HOUR" }),
                "Rate (2 hour)",
            ),
        ];
        for (window, expected) in cases {
            let value = json!({
                "limits": [{ "window": window, "detail": { "limit": 10, "remaining": 5 } }]
            });
            let windows = quota_windows(&value);
            assert_eq!(windows[0].label, expected);
        }
    }

    #[test]
    fn reset_field_variants_are_accepted() {
        for key in RESET_KEYS {
            let mut block = json!({ "used_ratio": 0.1 });
            block[key] = json!("2026-09-23T04:08:05Z");
            let value = json!({ "usages": { "limit_5h": block } });
            let snapshot = normalize(&value).expect("reset variant");
            assert_eq!(
                snapshot.reset_at.as_deref(),
                Some("2026-09-23T04:08:05Z"),
                "{key}"
            );
        }
    }

    #[test]
    fn an_unparseable_reset_is_dropped() {
        let value = json!({
            "usages": { "limit_5h": { "used_ratio": 0.1, "reset_time": "not a timestamp" } }
        });
        let snapshot = normalize(&value).expect("ratio still usable");
        assert_eq!(snapshot.reset_at, None);
    }

    #[test]
    fn parallel_is_not_a_window() {
        let value = json!({
            "parallel": { "limit": "20" },
            "usages": { "limit_5h": { "used_ratio": 0.1 } }
        });
        let windows = quota_windows(&value);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, SESSION_LABEL);
        assert!(!windows
            .iter()
            .any(|window| window.label.to_ascii_lowercase().contains("parallel")));
    }

    #[test]
    fn no_windows_is_an_error() {
        for value in [
            json!({}),
            json!({ "parallel": { "limit": "20" }, "totalQuota": { "used": "0" } }),
        ] {
            let error = normalize(&value).expect_err("must fail");
            assert!(matches!(error, ProviderError::InvalidResponse(_)));
            assert!(error.to_string().contains("no usable usage windows"));
            assert!(quota_windows(&value).is_empty());
        }
    }

    #[test]
    fn used_ratio_above_one_is_clamped() {
        let value = json!({ "usages": { "limit_5h": { "used_ratio": 1.5 } } });
        let snapshot = normalize(&value).expect("clamped ratio");
        assert_eq!(snapshot.used, Some(100.0));
        assert_eq!(snapshot.remaining, Some(0.0));
    }

    #[test]
    fn weekly_ratio_block_is_exposed() {
        let value = json!({
            "usages": {
                "limit_5h": { "used_ratio": 0.2, "reset_time": "2026-09-23T04:08:05Z" },
                "limit_week": { "used_ratio": 0.5, "reset_time": "2026-09-28T00:00:00Z" }
            }
        });
        let windows = quota_windows(&value);
        let weekly = windows
            .iter()
            .find(|window| window.label == "Weekly")
            .expect("weekly window");
        assert_close(weekly.used, 50.0);
        assert_close(weekly.remaining, 50.0);
        assert_eq!(weekly.reset_at.as_deref(), Some("2026-09-28T00:00:00Z"));
    }

    #[test]
    fn dedupe_tolerates_float_noise() {
        let window = |remaining: f64| QuotaWindow {
            label: "Weekly".to_string(),
            unit: Unit::Percent,
            remaining: Some(remaining),
            limit_total: Some(100.0),
            used: Some(100.0 - remaining),
            reset_at: Some("2026-09-28T00:00:00Z".to_string()),
        };

        let deduped = dedupe(vec![window(50.0), window(50.0 + 1e-9)]);
        assert_eq!(deduped.len(), 1);

        // A difference above the tolerance is a genuinely distinct window.
        let distinct = dedupe(vec![window(50.0), window(50.1)]);
        assert_eq!(distinct.len(), 2);
    }

    #[test]
    fn duplicate_weekly_windows_are_collapsed() {
        let value = json!({
            "usage": { "limit": "100", "remaining": "100", "resetTime": "2026-09-28T00:00:00Z" },
            "usages": {
                "limit_week": { "used_ratio": 0, "reset_time": "2026-09-28T00:00:00Z" }
            }
        });
        let weekly = quota_windows(&value)
            .into_iter()
            .filter(|window| window.label == "Weekly")
            .count();
        assert_eq!(weekly, 1);
    }
}
