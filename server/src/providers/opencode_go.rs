//! OpenCode Go (subscription) adapter.
//!
//! The usage endpoint is undocumented and only described by community tooling;
//! there is **no live capture** of a success payload yet. The envelope is
//! therefore parsed defensively: every meter is discovered through a small list
//! of key aliases and anything unrecognised is kept in the raw payload instead
//! of being turned into a plausible-looking number. See
//! `docs/provider-research.md` §5.1 and §5.3.
//!
//! # Direction of the percentage (unconfirmed)
//!
//! Field names seen in the wild are `percent` / `usagePercent`, which read as
//! the **used** share, so that is the assumption:
//!
//! * an explicit *remaining* field (`remainingPercent`, `remaining_percent`,
//!   `remaining`, `availablePercent`) wins and sets `remaining = value`;
//! * otherwise `percent` / `usagePercent` / `usedPercent` / `percentage` is the
//!   **used** share and `remaining = 100 - value`.
//!
//! A live capture can flip the fallback in [`percent_pair`] alone. The
//! assumption is pinned by the
//! `percent_is_treated_as_used_until_live_capture_confirms` test.
//!
//! # Percentages and resets
//!
//! Values are on a **0–100** scale (`1` means 1%, not 100%), so the generic
//! 0–1 ratio parser is deliberately not used. Reset offsets are relative
//! seconds (`resetInSec`); [`normalize`] converts them to an absolute RFC3339
//! timestamp and stores it next to the meter as `llm_stats_reset_at`, because a
//! stored snapshot has no reliable "now" left. [`quota_windows`] only reads
//! that absolute value, so it is deterministic and never mixes in a fresh
//! clock.
//!
//! There is no `base_url` override and no region: `config_json` is writable
//! with any API credential, so a configurable host would let a dashboard write
//! leak the Bearer secret to an arbitrary server.

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;

use super::{
    as_amount, clamp_percent, get_json, safe_sub, sanitize_error_text, NormalizedSnapshot,
    ProviderError, QuotaWindow, Unit,
};

const BASE_URL: &str = "https://opencode.ai";
const USAGE_PATH: &str = "/zen/go/v1/usage";

/// Raw-payload marker naming the OpenCode product, mirroring MiniMax's
/// `llm_stats_product`.
const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "go";
/// Absolute reset written next to each meter by [`normalize`].
const RESET_AT_KEY: &str = "llm_stats_reset_at";

/// Largest reset offset accepted (10 years). Anything above it is a mis-scaled
/// value, not a real quota reset.
const MAX_RESET_SECONDS: f64 = 315_360_000.0;

/// Objects that may hold the meters, most specific interpretation first.
const CONTAINER_POINTERS: [&str; 4] = ["", "/data", "/usage", "/data/usage"];

/// Percent fields that mean "left", tried before [`USED_KEYS`].
const REMAINING_KEYS: [&str; 4] = [
    "remainingPercent",
    "remaining_percent",
    "remaining",
    "availablePercent",
];

/// Percent fields that mean "spent".
const USED_KEYS: [&str; 6] = [
    "percent",
    "usagePercent",
    "usedPercent",
    "usage_percent",
    "used_percent",
    "percentage",
];

/// Relative reset fields, all in seconds.
const RESET_KEYS: [&str; 6] = [
    "resetInSec",
    "reset_in_sec",
    "resetInSeconds",
    "reset_in_seconds",
    "resetAfterSec",
    "reset_after_sec",
];

/// The three quota meters of an OpenCode Go plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MeterKind {
    Rolling,
    Weekly,
    Monthly,
}

impl MeterKind {
    const ALL: [MeterKind; 3] = [Self::Rolling, Self::Weekly, Self::Monthly];

    /// Human label; the rolling (5h) window is the primary metric.
    fn label(self) -> &'static str {
        match self {
            Self::Rolling => "Session (5h)",
            Self::Weekly => "Weekly",
            Self::Monthly => "Monthly",
        }
    }

    /// Key aliases the payload may use for this meter.
    fn keys(self) -> [&'static str; 3] {
        match self {
            Self::Rolling => ["rolling", "rollingUsage", "rolling_usage"],
            Self::Weekly => ["weekly", "weeklyUsage", "weekly_usage"],
            Self::Monthly => ["monthly", "monthlyUsage", "monthly_usage"],
        }
    }
}

/// One discovered meter, with the JSON pointer it was found at so the absolute
/// reset can be written back into the same node.
#[derive(Debug, Clone)]
struct Meter {
    kind: MeterKind,
    pointer: String,
    used: f64,
    remaining: f64,
    reset_in_sec: Option<f64>,
}

impl Meter {
    /// Absolute reset derived from the relative offset and a supplied clock.
    fn reset_at(&self, now: DateTime<Utc>) -> Option<String> {
        reset_at_from_offset(now, self.reset_in_sec?)
    }
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    if secret.trim().is_empty() {
        return Err(ProviderError::Config(
            "an OpenCode API key is required".to_string(),
        ));
    }

    // No config keys are read on purpose: no `base_url` override (it would leak
    // the Bearer secret to a host chosen by a dashboard write) and no region.
    let _ = config;

    let url = format!("{BASE_URL}{USAGE_PATH}");
    let value = get_json(client, &url, secret).await?;
    normalize(&value, Utc::now())
}

/// Turns an OpenCode Go usage payload into a snapshot.
///
/// Pure so the parser stays testable without a network or a clock.
fn normalize(value: &Value, now: DateTime<Utc>) -> Result<NormalizedSnapshot, ProviderError> {
    check_business_error(value)?;

    let meters = discover_meters(value);
    let primary = meters.first().ok_or_else(|| {
        ProviderError::InvalidResponse("opencode go returned no usage meters".to_string())
    })?;

    // Persist the derived absolute reset per meter, so re-parsing a stored
    // snapshot does not have to invent a "now".
    let mut primary_reset = None;
    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    }
    for (index, meter) in meters.iter().enumerate() {
        let reset_at = meter.reset_at(now);
        if index == 0 {
            primary_reset = reset_at.clone();
        }
        if let (Some(reset_at), Some(node)) = (
            reset_at,
            raw.pointer_mut(&meter.pointer)
                .and_then(Value::as_object_mut),
        ) {
            node.insert(RESET_AT_KEY.to_string(), Value::String(reset_at));
        }
    }

    Ok(NormalizedSnapshot {
        unit: Unit::Percent,
        remaining: Some(primary.remaining),
        limit_total: Some(100.0),
        used: Some(primary.used),
        secondary_balance: None,
        secondary_label: None,
        reset_at: primary_reset,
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

/// Rejects the business errors that ride inside HTTP 200.
fn check_business_error(value: &Value) -> Result<(), ProviderError> {
    if value.get("success").and_then(Value::as_bool) != Some(false) {
        return Ok(());
    }

    let message = value
        .get("msg")
        .and_then(Value::as_str)
        .or_else(|| value.get("message").and_then(Value::as_str))
        .or_else(|| value.pointer("/error/message").and_then(Value::as_str))
        .unwrap_or("no message");
    Err(ProviderError::InvalidResponse(format!(
        "opencode go returned an error: {}",
        sanitize_error_text(message, 200)
    )))
}

/// Finds every usable meter, in [`MeterKind::ALL`] order (rolling first, so the
/// first entry is always the primary window).
fn discover_meters(value: &Value) -> Vec<Meter> {
    let mut meters = Vec::new();
    for kind in MeterKind::ALL {
        let Some(meter) = find_meter(value, kind) else {
            continue;
        };
        meters.push(meter);
    }
    meters
}

/// Looks for one meter across the known containers and key aliases.
fn find_meter(value: &Value, kind: MeterKind) -> Option<Meter> {
    for container in CONTAINER_POINTERS {
        for key in kind.keys() {
            let pointer = format!("{container}/{key}");
            let Some(node) = value.pointer(&pointer) else {
                continue;
            };
            if node.as_object().is_none() {
                continue;
            }
            let Some((used, remaining)) = percent_pair(node) else {
                continue;
            };
            let reset_in_sec = RESET_KEYS
                .iter()
                .find_map(|reset_key| node.get(*reset_key).and_then(as_seconds));
            return Some(Meter {
                kind,
                pointer,
                used,
                remaining,
                reset_in_sec,
            });
        }
    }
    None
}

/// Reads the used/remaining pair of one meter, clamped to 0..=100.
///
/// An explicit remaining field wins; otherwise the percentage is the **used**
/// share (see the module docs — this is the assumption a live capture may
/// reverse).
fn percent_pair(meter: &Value) -> Option<(f64, f64)> {
    for key in REMAINING_KEYS {
        if let Some(value) = meter.get(key).and_then(as_amount) {
            // `remaining` is only a percentage when it plausibly is one. A
            // meter with a `limit`/`total` sibling counts units instead, so a
            // value above 100 there is a count (for example 8750 of 10000).
            let has_limit = ["limit", "total", "limit_total"]
                .iter()
                .any(|limit_key| meter.get(*limit_key).is_some());
            if !has_limit || value <= 100.0 {
                let remaining = clamp_percent(value)?;
                let used = safe_sub(100.0, remaining).and_then(clamp_percent)?;
                return Some((used, remaining));
            }
        }
    }

    for key in USED_KEYS {
        if let Some(value) = meter.get(key).and_then(as_amount) {
            let used = clamp_percent(value)?;
            let remaining = safe_sub(100.0, used).and_then(clamp_percent)?;
            return Some((used, remaining));
        }
    }

    None
}

/// Reads a relative reset offset in seconds from a number or a numeric string.
fn as_seconds(value: &Value) -> Option<f64> {
    let seconds = as_amount(value)?;
    if !seconds.is_finite() || seconds < 0.0 || seconds > MAX_RESET_SECONDS {
        return None;
    }
    Some(seconds)
}

fn reset_at_from_offset(now: DateTime<Utc>, reset_in_sec: f64) -> Option<String> {
    if !reset_in_sec.is_finite() || !(0.0..=MAX_RESET_SECONDS).contains(&reset_in_sec) {
        return None;
    }
    let millis = (reset_in_sec * 1000.0).round();
    if millis > i64::MAX as f64 {
        return None;
    }
    now.checked_add_signed(chrono::Duration::milliseconds(millis as i64))
        .map(|timestamp| timestamp.to_rfc3339_opts(SecondsFormat::Secs, true))
}

pub(crate) fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    // Every meter is exposed, including the rolling one; `api.rs` drops the
    // window that matches the primary metric. The absolute reset is read from
    // the value `normalize` wrote, never recomputed, so this stays
    // deterministic for a stored snapshot.
    discover_meters(raw)
        .into_iter()
        .map(|meter| {
            let reset_at = raw
                .pointer(&meter.pointer)
                .and_then(|node| node.get(RESET_AT_KEY))
                .and_then(Value::as_str)
                .map(str::to_string);
            QuotaWindow {
                label: meter.kind.label().to_string(),
                unit: Unit::Percent,
                remaining: Some(meter.remaining),
                limit_total: Some(100.0),
                used: Some(meter.used),
                reset_at,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    /// Synthetic stand-in for the community-documented shape; this is **not** a
    /// live capture. `docs/provider-research.md` §5.1 describes the envelope.
    const USAGE_FIXTURE: &str = include_str!("../../tests/fixtures/opencode_go_usage.json");

    fn fixture(raw: &str) -> Value {
        serde_json::from_str(raw).expect("fixture is valid JSON")
    }

    fn fixed_now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 14, 9, 0, 0)
            .single()
            .expect("fixed timestamp")
    }

    #[test]
    fn normalizes_the_rolling_meter_as_primary() {
        let snapshot = normalize(&fixture(USAGE_FIXTURE), fixed_now()).expect("usage payload");
        assert_eq!(snapshot.unit, Unit::Percent);
        // 12.5% of the rolling window is used, so 87.5% is left.
        assert_eq!(snapshot.remaining, Some(87.5));
        assert_eq!(snapshot.used, Some(12.5));
        assert_eq!(snapshot.limit_total, Some(100.0));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2026-12-14T10:00:00Z"));
        assert_eq!(snapshot.raw_json[PRODUCT_KEY].as_str(), Some("go"));
        assert_eq!(
            snapshot
                .raw_json
                .pointer("/usage/rolling")
                .and_then(|meter| meter.get(RESET_AT_KEY))
                .and_then(Value::as_str),
            Some("2026-12-14T10:00:00Z")
        );
    }

    #[test]
    fn percent_is_treated_as_used_until_live_capture_confirms() {
        // The field is named `percent`, which reads as the *used* share. This
        // test pins the assumption: if a live capture proves the opposite, flip
        // the fallback in `percent_pair` and this expectation together.
        let value = json!({ "usage": { "rolling": { "percent": 1 } } });
        let snapshot = normalize(&value, fixed_now()).expect("single meter");
        assert_eq!(snapshot.used, Some(1.0));
        assert_eq!(snapshot.remaining, Some(99.0));
    }

    #[test]
    fn remaining_counts_are_not_mistaken_for_percentages() {
        // `remaining` here is a count (8750 of 10000), not 8750 %. The percent
        // field must win, otherwise 100 % left / 0 % used is reported.
        let value = json!({
            "usage": { "rolling": { "percent": 12.5, "remaining": 8750, "limit": 10000 } }
        });
        let snapshot = normalize(&value, fixed_now()).expect("counts and percent");
        assert_eq!(snapshot.used, Some(12.5));
        assert_eq!(snapshot.remaining, Some(87.5));
    }

    #[test]
    fn remaining_percent_is_not_inverted() {
        let value = json!({
            "usage": { "rolling": { "remainingPercent": 30, "resetInSec": 60 } }
        });
        let snapshot = normalize(&value, fixed_now()).expect("remaining field");
        assert_eq!(snapshot.remaining, Some(30.0));
        assert_eq!(snapshot.used, Some(70.0));
    }

    #[test]
    fn exposes_all_three_meters_as_windows() {
        let windows = quota_windows(&fixture(USAGE_FIXTURE));
        let labels: Vec<&str> = windows.iter().map(|window| window.label.as_str()).collect();
        assert_eq!(labels, vec!["Session (5h)", "Weekly", "Monthly"]);
        assert_eq!(
            windows.iter().map(|window| window.unit).collect::<Vec<_>>(),
            vec![Unit::Percent, Unit::Percent, Unit::Percent]
        );

        let percents = [12.5, 40.0, 55.5];
        for (window, percent) in windows.iter().zip(percents) {
            assert_eq!(window.used, Some(percent));
            assert_eq!(window.remaining, Some(100.0 - percent));
            assert_eq!(window.limit_total, Some(100.0));
        }
    }

    #[test]
    fn windows_have_no_reset_without_a_normalized_payload() {
        // The fixture only carries relative offsets: `quota_windows` must not
        // invent an absolute reset from a fresh clock.
        let windows = quota_windows(&fixture(USAGE_FIXTURE));
        assert!(windows.iter().all(|window| window.reset_at.is_none()));
    }

    #[test]
    fn alternative_envelope_keys_parse_the_same() {
        // Wrapping keys vary in the wild (`rollingUsage.usagePercent`, meter
        // objects under `data`).
        let value = json!({
            "data": {
                "rollingUsage": { "usagePercent": 20, "resetInSec": 600 },
                "weeklyUsage": { "usage_percent": 50 },
                "monthly_usage": { "usedPercent": "75" }
            }
        });
        let snapshot = normalize(&value, fixed_now()).expect("camelCase envelope");
        assert_eq!(snapshot.remaining, Some(80.0));
        assert_eq!(snapshot.used, Some(20.0));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2026-12-14T09:10:00Z"));

        let windows = quota_windows(&value);
        let remaining: Vec<Option<f64>> = windows.iter().map(|window| window.remaining).collect();
        assert_eq!(remaining, vec![Some(80.0), Some(50.0), Some(25.0)]);
    }

    #[test]
    fn reset_offsets_accept_numbers_and_strings() {
        let value = json!({
            "usage": {
                "rolling": { "percent": 10, "resetInSec": 3600 },
                "weekly": { "percent": 20, "resetInSeconds": "7200" },
                "monthly": { "percent": 30, "reset_after_sec": 10_800 }
            }
        });
        let snapshot = normalize(&value, fixed_now()).expect("numeric resets");
        assert_eq!(snapshot.reset_at.as_deref(), Some("2026-12-14T10:00:00Z"));

        let windows = quota_windows(&snapshot.raw_json);
        let resets: Vec<Option<&str>> = windows
            .iter()
            .map(|window| window.reset_at.as_deref())
            .collect();
        assert_eq!(
            resets,
            vec![
                Some("2026-12-14T10:00:00Z"),
                Some("2026-12-14T11:00:00Z"),
                Some("2026-12-14T12:00:00Z"),
            ]
        );
    }

    #[test]
    fn quota_windows_is_deterministic_for_a_stored_payload() {
        let snapshot = normalize(&fixture(USAGE_FIXTURE), fixed_now()).expect("usage payload");
        let first = quota_windows(&snapshot.raw_json);
        let second = quota_windows(&snapshot.raw_json);

        let resets = |windows: &[QuotaWindow]| -> Vec<Option<String>> {
            windows
                .iter()
                .map(|window| window.reset_at.clone())
                .collect()
        };
        assert_eq!(resets(&first), resets(&second));
        // The primary window matches the snapshot exactly, which is what
        // `api.rs` uses to hide it from the secondary list.
        assert_eq!(
            first.first().and_then(|window| window.reset_at.clone()),
            snapshot.reset_at
        );
        assert_eq!(
            first.first().and_then(|window| window.remaining),
            snapshot.remaining
        );
    }

    #[test]
    fn percentages_above_100_are_clamped() {
        let value = json!({
            "usage": {
                "rolling": { "percent": 150, "resetInSec": 60 },
                "weekly": { "remainingPercent": -5 }
            }
        });
        let snapshot = normalize(&value, fixed_now()).expect("out of range");

        let windows = quota_windows(&snapshot.raw_json);
        assert_eq!(windows[0].used, Some(100.0));
        assert_eq!(windows[0].remaining, Some(0.0));
        assert_eq!(windows[1].remaining, Some(0.0));
        assert_eq!(windows[1].used, Some(100.0));
    }

    #[test]
    fn business_errors_on_http_200_are_rejected() {
        let value = json!({
            "success": false,
            "msg": "subscription is not active for this key"
        });
        let error = normalize(&value, fixed_now()).expect_err("must fail");
        assert!(matches!(error, ProviderError::InvalidResponse(_)));
        assert!(error.to_string().contains("subscription is not active"));
    }

    #[test]
    fn missing_meters_is_an_error() {
        let value = json!({ "success": true, "usage": {} });
        let error = normalize(&value, fixed_now()).expect_err("must fail");
        assert!(matches!(error, ProviderError::InvalidResponse(_)));
        assert!(error.to_string().contains("no usage meters"));
        // Stored re-parsing stays non-fatal and simply yields nothing.
        assert!(quota_windows(&value).is_empty());
    }

    #[test]
    fn meters_without_a_percentage_are_ignored() {
        let value = json!({ "usage": { "rolling": { "resetInSec": 60 } } });
        assert!(matches!(
            normalize(&value, fixed_now()),
            Err(ProviderError::InvalidResponse(_))
        ));
        assert!(quota_windows(&value).is_empty());
    }

    #[test]
    fn implausible_reset_offsets_are_dropped() {
        let value =
            json!({ "usage": { "rolling": { "percent": 10, "resetInSec": 99_999_999_999_i64 } } });
        let snapshot = normalize(&value, fixed_now()).expect("percent still usable");
        assert_eq!(snapshot.remaining, Some(90.0));
        assert_eq!(snapshot.reset_at, None);
    }
}
