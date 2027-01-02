//! Z.ai / Zhipu GLM Coding Plan adapter.
//!
//! The quota endpoint is internal and undocumented, but it is stable and used
//! by several independent tools (Z.ai now ships an official usage-query
//! plugin). The raw payload is always kept so a changed envelope shows up as an
//! error instead of a plausible-looking number. See
//! `docs/provider-research.md` §2.
//!
//! The envelope is `{ "code": 200, "success": true, "data": { "limits": [...] } }`
//! and errors ride inside HTTP 200 (`{ "code": 401, "success": false }`), so the
//! business status is checked before any quota field.
//!
//! `percentage` is the **used** share, never the remaining one; when the counts
//! are present they are authoritative and `percentage` is not used to derive
//! `remaining`.

use std::collections::BTreeMap;

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;

use super::{
    as_amount, clamp_percent, get_json_with, safe_add, safe_div, safe_sub, sanitize_error_text,
    ModelUsage, NormalizedSnapshot, ProviderError, QuotaWindow, Unit,
};

/// International surface.
const BASE_URL_INTL: &str = "https://api.z.ai";
/// China mainland surface (BigModel).
const BASE_URL_CN: &str = "https://open.bigmodel.cn";

const LIMITS_PATH: &str = "/api/monitor/usage/quota/limit";
const ORG_HEADER: &str = "Bigmodel-Organization";
const PROJECT_HEADER: &str = "Bigmodel-Project";

/// Which regional surface a Coding Plan key belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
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

    fn base_url(self) -> &'static str {
        match self {
            Self::Intl => BASE_URL_INTL,
            Self::Cn => BASE_URL_CN,
        }
    }
}

/// Reads the region from `config_json.region`, defaulting to the international
/// surface. Like the Kimi and MiniMax adapters, no `base_url` override is
/// offered: `config_json` is writable with any API credential, so a configurable
/// host would let a dashboard write leak the Bearer secret to an arbitrary
/// server.
fn region(config: &Value) -> Result<Region, ProviderError> {
    let raw = match config.get("region") {
        None | Some(Value::Null) => return Ok(Region::Intl),
        Some(Value::String(text)) => text.trim().to_ascii_lowercase(),
        Some(other) => {
            return Err(ProviderError::Config(format!(
                "config_json.region must be a string, got {other}"
            )))
        }
    };

    match raw.as_str() {
        "" | "intl" | "international" | "global" | "zai" => Ok(Region::Intl),
        "cn" | "china" | "bigmodel" | "bigmodel_cn" => Ok(Region::Cn),
        other => Err(ProviderError::Config(format!(
            "unknown Z.ai region {other:?} (expected \"intl\" or \"cn\")"
        ))),
    }
}

#[cfg(test)]
fn base_url(config: &Value) -> Result<&'static str, ProviderError> {
    region(config).map(Region::base_url)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TeamScope {
    organization_id: String,
    project_id: String,
}

fn optional_team_string(config: &Value, key: &str) -> Result<Option<String>, ProviderError> {
    match config.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
        Some(other) => Err(ProviderError::Config(format!(
            "config_json.{key} must be a string, got {other}"
        ))),
    }
}

fn team_scope(config: &Value) -> Result<Option<TeamScope>, ProviderError> {
    let org = optional_team_string(config, "organization_id")?;
    let proj = optional_team_string(config, "project_id")?;
    match (org, proj) {
        (None, None) => Ok(None),
        (Some(organization_id), Some(project_id)) => Ok(Some(TeamScope {
            organization_id,
            project_id,
        })),
        _ => Err(ProviderError::Config(
            "Z.ai team accounts require both config_json.organization_id and config_json.project_id"
                .to_string(),
        )),
    }
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    let region = region(config)?;
    let team = team_scope(config)?;
    fetch_with_base(client, region.base_url(), region, secret, team.as_ref()).await
}

async fn fetch_with_base(
    client: &reqwest::Client,
    base: &str,
    region: Region,
    secret: &str,
    team: Option<&TeamScope>,
) -> Result<NormalizedSnapshot, ProviderError> {
    let token = secret.trim();
    if token.is_empty() {
        return Err(ProviderError::Config(
            "a Z.ai API key is required".to_string(),
        ));
    }

    let url = match team {
        Some(_) => format!("{base}{LIMITS_PATH}?type=2"),
        None => format!("{base}{LIMITS_PATH}"),
    };
    let value = get_json_with(client, &url, |request| {
        let req = request.bearer_auth(token);
        match team {
            Some(scope) => req
                .header(ORG_HEADER, &scope.organization_id)
                .header(PROJECT_HEADER, &scope.project_id),
            None => req,
        }
    })
    .await?;
    normalize(&value, region)
}

/// Turns a Z.ai quota payload into a snapshot.
///
/// Pure so the parser stays testable without a network.
fn normalize(value: &Value, region: Region) -> Result<NormalizedSnapshot, ProviderError> {
    check_business_error(value)?;

    let has_limits = value
        .pointer("/data/limits")
        .and_then(Value::as_array)
        .is_some_and(|limits| !limits.is_empty());
    if !has_limits {
        // Team accounts need `Bigmodel-Organization` / `Bigmodel-Project`
        // headers, and a missing header silently yields `data: {}` rather than
        // an error. An empty list is therefore incomplete configuration, never a
        // "0% used" reading.
        return Err(ProviderError::Config(
            "Z.ai returned no quota limits; the plan may not be active or the \
             account is missing the team headers (Bigmodel-Organization / \
             Bigmodel-Project)"
                .to_string(),
        ));
    }

    let windows = limit_windows(value);
    let primary = primary_window(&windows).ok_or_else(|| {
        ProviderError::InvalidResponse("zai quota limits had no usable numeric window".to_string())
    })?;

    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(
            "llm_stats_region".to_string(),
            Value::String(region.as_str().to_string()),
        );
        if let Some(level) = value.pointer("/data/level").and_then(Value::as_str) {
            object.insert(
                "llm_stats_level".to_string(),
                Value::String(level.to_string()),
            );
        }
    }

    Ok(NormalizedSnapshot {
        unit: primary.unit,
        remaining: primary.remaining,
        limit_total: primary.limit_total,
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

/// Rejects the `code` / `success` errors that ride inside HTTP 200.
fn check_business_error(value: &Value) -> Result<(), ProviderError> {
    let code = value.get("code").and_then(as_integer);

    // Exhausted plan: 1308 = 5h/weekly limit, 1310 = weekly/monthly limit.
    // The quota is spent, not the request rate, so this is not `RateLimited`.
    if matches!(code, Some(1308) | Some(1310)) {
        return Err(ProviderError::QuotaExhausted);
    }

    let success = value.get("success").and_then(Value::as_bool);
    let code_ok = matches!(code, Some(0) | Some(200));
    if success != Some(false) && code_ok {
        return Ok(());
    }

    let message = value.get("msg").and_then(Value::as_str).unwrap_or("no msg");
    let code_text = code.map_or_else(|| "unknown".to_string(), |code| code.to_string());
    Err(ProviderError::InvalidResponse(format!(
        "zai returned code {code_text}: {}",
        sanitize_error_text(message, 200)
    )))
}

/// One `data.limits[]` entry: the raw type drives unit and primary selection,
/// `percentage` is a fallback when the counts are absent, and the `QuotaWindow`
/// carries the display fields.
struct ZaiWindow {
    raw_type: String,
    percentage: Option<f64>,
    window: QuotaWindow,
}

/// Extracts every limit window with its raw type.
fn limit_windows(value: &Value) -> Vec<ZaiWindow> {
    let limits = match value.pointer("/data/limits").and_then(Value::as_array) {
        Some(limits) => limits,
        None => return Vec::new(),
    };

    limits.iter().filter_map(limit_to_window).collect()
}

fn limit_to_window(limit: &Value) -> Option<ZaiWindow> {
    let mut raw_type = limit
        .get("rawType")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();

    // Some payloads put the enum value in `type` instead of `rawType`. Only the
    // known spellings qualify, because `type` normally holds a human label.
    if raw_type.is_empty() {
        if let Some(text) = limit.get("type").and_then(Value::as_str) {
            let candidate = text.trim().to_ascii_uppercase();
            if matches!(
                candidate.as_str(),
                "TOKENS_LIMIT" | "CREDIT_LIMIT" | "TIME_LIMIT"
            ) {
                raw_type = candidate;
            }
        }
    }

    // `type` is already a human label ("5h Token"); `unit` / `number` describe
    // the window duration and must not be turned into one.
    let label = limit
        .get("type")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| raw_type.clone());
    if label.is_empty() {
        return None;
    }

    let unit = match raw_type.as_str() {
        "TIME_LIMIT" => Unit::Credits,
        // TOKENS_LIMIT and CREDIT_LIMIT are both token-denominated; an unknown
        // raw type is still rendered as tokens but never selected as primary.
        _ => Unit::Tokens,
    };

    let usage = limit.get("usage").and_then(as_amount);
    let current_value = limit.get("currentValue").and_then(as_amount);
    let remaining = limit.get("remaining").and_then(as_amount).or_else(|| {
        let usage = usage?;
        let current_value = current_value?;
        safe_sub(usage, current_value)
    });
    let used = current_value.or_else(|| {
        let usage = usage?;
        let remaining = remaining?;
        safe_sub(usage, remaining)
    });

    Some(ZaiWindow {
        raw_type,
        percentage: limit.get("percentage").and_then(as_amount),
        window: QuotaWindow {
            label,
            unit,
            remaining,
            limit_total: usage,
            used,
            reset_at: limit
                .get("nextResetTime")
                .and_then(as_millis)
                .and_then(ms_to_rfc3339),
        },
    })
}

/// Picks the tightest token window, falling back to a percentage-only token
/// window and then to a credit or time window.
fn primary_window(windows: &[ZaiWindow]) -> Option<QuotaWindow> {
    let tightest_tokens = windows
        .iter()
        .filter_map(|entry| {
            if entry.raw_type != "TOKENS_LIMIT" || entry.window.unit != Unit::Tokens {
                return None;
            }
            let total = entry.window.limit_total?;
            let remaining = entry.window.remaining?;
            if total <= 0.0 {
                return None;
            }
            let ratio = safe_div(remaining, total)?;
            Some((ratio, &entry.window))
        })
        .min_by(|(left, _), (right, _)| left.total_cmp(right))
        .map(|(_, window)| window.clone());

    if tightest_tokens.is_some() {
        return tightest_tokens;
    }

    // Fallback: a token window that only carries the *used* percentage.
    if let Some(entry) = windows
        .iter()
        .find(|entry| entry.raw_type == "TOKENS_LIMIT" && entry.percentage.is_some())
    {
        let used = clamp_percent(entry.percentage?)?;
        let remaining = safe_sub(100.0, used).and_then(clamp_percent)?;
        return Some(QuotaWindow {
            label: entry.window.label.clone(),
            unit: Unit::Percent,
            remaining: Some(remaining),
            limit_total: Some(100.0),
            used: Some(used),
            reset_at: entry.window.reset_at.clone(),
        });
    }

    ["CREDIT_LIMIT", "TIME_LIMIT"].iter().find_map(|raw_type| {
        windows
            .iter()
            .find(|entry| entry.raw_type == *raw_type && has_usable_numbers(&entry.window))
            .map(|entry| entry.window.clone())
    })
}

fn has_usable_numbers(window: &QuotaWindow) -> bool {
    window.remaining.is_some() || window.limit_total.is_some() || window.used.is_some()
}

pub(crate) fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    limit_windows(raw)
        .into_iter()
        .map(|entry| entry.window)
        .collect()
}

/// Per-tool usage from the `data.limits[].usageDetails[]` breakdown.
///
/// `TIME_LIMIT` windows (MCP usage) count credits, everything else counts
/// tokens. Entries with the same `modelCode` are summed, and the result is
/// sorted from most to least used.
pub(crate) fn model_usage(raw: &Value) -> Vec<ModelUsage> {
    let Some(limits) = raw.pointer("/data/limits").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut totals: BTreeMap<String, (f64, Unit)> = BTreeMap::new();
    for limit in limits {
        let raw_type = limit
            .get("rawType")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let unit = if raw_type == "TIME_LIMIT" {
            Unit::Credits
        } else {
            Unit::Tokens
        };

        let Some(details) = limit.get("usageDetails").and_then(Value::as_array) else {
            continue;
        };
        for detail in details {
            let Some(name) = detail
                .get("modelCode")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            let Some(usage) = detail
                .get("usage")
                .and_then(as_amount)
                .filter(|usage| *usage >= 0.0)
            else {
                continue;
            };

            let entry = totals.entry(name.to_string()).or_insert((0.0, unit));
            if let Some(sum) = safe_add(entry.0, usage) {
                entry.0 = sum;
            }
        }
    }

    let mut usage: Vec<ModelUsage> = totals
        .into_iter()
        .map(|(model_name, (usage, unit))| ModelUsage {
            model_name,
            usage,
            unit,
        })
        .collect();
    usage.sort_by(|left, right| right.usage.total_cmp(&left.usage));
    usage
}

/// Timestamps on this API are epoch milliseconds; a value in seconds would land
/// in 1970, so reject anything that is not plausibly milliseconds.
fn as_millis(value: &Value) -> Option<i64> {
    let raw = match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value as i64)),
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

    const QUOTA_FIXTURE: &str = include_str!("../../tests/fixtures/zai_quota_limits.json");

    fn fixture(raw: &str) -> Value {
        serde_json::from_str(raw).expect("fixture is valid JSON")
    }

    #[test]
    fn normalizes_the_tightest_token_window() {
        let snapshot = normalize(&fixture(QUOTA_FIXTURE), Region::Intl).expect("quota limits");
        assert_eq!(snapshot.unit, Unit::Tokens);
        // Weekly is tighter than the 5h session (2 350 000 / 5 000 000 = 0.47
        // against 928 000 / 1 000 000 = 0.928).
        assert_eq!(snapshot.remaining, Some(2_350_000.0));
        assert_eq!(snapshot.limit_total, Some(5_000_000.0));
        assert_eq!(snapshot.used, Some(2_650_000.0));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2024-04-17T21:20:00Z"));
        assert_eq!(snapshot.raw_json["llm_stats_region"].as_str(), Some("intl"));
        assert_eq!(snapshot.raw_json["llm_stats_level"].as_str(), Some("pro"));
    }

    #[test]
    fn exposes_every_limit_as_a_window() {
        let windows = quota_windows(&fixture(QUOTA_FIXTURE));
        let labels: Vec<&str> = windows.iter().map(|window| window.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["5h Token", "Weekly Token", "MCP usage(1 Month)"]
        );

        let units: Vec<Unit> = windows.iter().map(|window| window.unit).collect();
        assert_eq!(units, vec![Unit::Tokens, Unit::Tokens, Unit::Credits]);

        assert_eq!(windows[2].remaining, Some(958.0));
        assert_eq!(windows[2].limit_total, Some(1000.0));
        assert_eq!(windows[2].reset_at, None);
    }

    #[test]
    fn business_errors_on_http_200_are_rejected() {
        let value = json!({
            "code": 401,
            "msg": "token expired or incorrect",
            "success": false
        });
        let error = normalize(&value, Region::Intl).expect_err("must fail");
        assert!(matches!(error, ProviderError::InvalidResponse(_)));
        assert!(error.to_string().contains("401"));
        assert!(error.to_string().contains("token expired or incorrect"));
    }

    #[test]
    fn exhausted_quota_codes_report_the_plan_as_spent() {
        for code in [1308, 1310] {
            let value = json!({ "code": code, "msg": "quota exhausted", "success": false });
            let error = normalize(&value, Region::Intl).expect_err("must fail");
            assert!(matches!(error, ProviderError::QuotaExhausted));
            assert!(error.to_string().contains("quota exhausted"));
        }
    }

    #[test]
    fn an_error_code_wins_over_a_contradictory_success_flag() {
        let value =
            json!({ "code": 401, "msg": "bad key", "success": true, "data": { "limits": [] } });
        assert!(matches!(
            normalize(&value, Region::Intl),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn empty_limits_is_a_configuration_error() {
        let value = json!({
            "code": 200,
            "success": true,
            "data": { "level": "pro", "limits": [] }
        });
        assert!(matches!(
            normalize(&value, Region::Intl),
            Err(ProviderError::Config(_))
        ));
    }

    #[test]
    fn missing_reset_time_is_not_invented() {
        let value = json!({
            "code": 200,
            "success": true,
            "data": {
                "limits": [{
                    "type": "5h Token",
                    "rawType": "TOKENS_LIMIT",
                    "usage": 100,
                    "currentValue": 25
                }]
            }
        });
        let snapshot = normalize(&value, Region::Intl).expect("limits");
        assert_eq!(snapshot.remaining, Some(75.0));
        assert_eq!(snapshot.used, Some(25.0));
        assert_eq!(snapshot.reset_at, None);
    }

    #[test]
    fn type_field_supplies_the_raw_type_when_it_is_absent() {
        // Payloads observed in the wild may carry the enum in `type` and omit
        // `rawType`; without the fallback the window would not be selectable.
        let value = json!({
            "code": 200,
            "success": true,
            "data": {
                "limits": [{
                    "type": "TOKENS_LIMIT",
                    "usage": 100,
                    "currentValue": 25
                }]
            }
        });
        let snapshot = normalize(&value, Region::Intl).expect("type fallback");
        assert_eq!(snapshot.unit, Unit::Tokens);
        assert_eq!(snapshot.remaining, Some(75.0));
        assert_eq!(snapshot.used, Some(25.0));
    }

    #[test]
    fn a_non_enum_type_does_not_become_a_raw_type() {
        let value = json!({
            "code": 200,
            "success": true,
            "data": { "limits": [{ "type": "5h Token" }] }
        });
        // No usable raw type and no numbers: still an error, not a guess.
        assert!(matches!(
            normalize(&value, Region::Intl),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn percentage_only_token_window_falls_back_to_percent() {
        let value = json!({
            "code": 200,
            "success": true,
            "data": {
                "limits": [{
                    "type": "5h Token",
                    "rawType": "TOKENS_LIMIT",
                    "percentage": 25
                }]
            }
        });
        let snapshot = normalize(&value, Region::Intl).expect("percentage fallback");
        assert_eq!(snapshot.unit, Unit::Percent);
        assert_eq!(snapshot.remaining, Some(75.0));
        assert_eq!(snapshot.limit_total, Some(100.0));
        assert_eq!(snapshot.used, Some(25.0));
    }

    #[test]
    fn counts_win_over_the_used_percentage() {
        // The payload's percentage (90) deliberately disagrees with the counts:
        // counts are authoritative and percentage must never become remaining.
        let value = json!({
            "code": 200,
            "success": true,
            "data": {
                "limits": [{
                    "type": "Weekly Token",
                    "rawType": "TOKENS_LIMIT",
                    "usage": 100,
                    "currentValue": 40,
                    "percentage": 90
                }]
            }
        });
        let snapshot = normalize(&value, Region::Intl).expect("limits");
        assert_eq!(snapshot.remaining, Some(60.0));
        assert_eq!(snapshot.used, Some(40.0));
    }

    #[test]
    fn falls_back_to_time_limit_when_no_token_window_is_usable() {
        let value = json!({
            "code": 200,
            "success": true,
            "data": {
                "limits": [{
                    "type": "MCP usage(1 Month)",
                    "rawType": "TIME_LIMIT",
                    "usage": 1000,
                    "currentValue": 42,
                    "remaining": 958
                }]
            }
        });
        let snapshot = normalize(&value, Region::Intl).expect("fallback");
        assert_eq!(snapshot.unit, Unit::Credits);
        assert_eq!(snapshot.remaining, Some(958.0));
    }

    #[test]
    fn windows_without_numbers_are_an_error() {
        let value = json!({
            "code": 200,
            "success": true,
            "data": { "limits": [{ "type": "5h Token", "rawType": "TOKENS_LIMIT" }] }
        });
        assert!(matches!(
            normalize(&value, Region::Intl),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn base_url_selects_the_regional_host() {
        assert_eq!(base_url(&json!({})).expect("default"), BASE_URL_INTL);
        assert_eq!(
            base_url(&json!({ "region": "intl" })).expect("intl"),
            BASE_URL_INTL
        );
        assert_eq!(
            base_url(&json!({ "region": "cn" })).expect("cn"),
            BASE_URL_CN
        );
        assert!(base_url(&json!({ "region": "eu" })).is_err());
        assert!(base_url(&json!({ "region": 1 })).is_err());
    }

    #[test]
    fn cn_region_uses_the_bigmodel_host() {
        assert_eq!(
            base_url(&json!({ "region": "cn" })).expect("cn"),
            "https://open.bigmodel.cn"
        );
        assert_eq!(
            base_url(&json!({ "region": "bigmodel_cn" })).expect("bigmodel cn"),
            "https://open.bigmodel.cn"
        );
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
    fn model_usage_reads_usage_details_and_aggregates_by_code() {
        let value = json!({
            "code": 200,
            "success": true,
            "data": {
                "limits": [{
                    "type": "MCP usage(1 Month)",
                    "rawType": "TIME_LIMIT",
                    "usage": 1000,
                    "currentValue": 42,
                    "usageDetails": [
                        { "modelCode": "search-prime", "usage": 20 },
                        { "modelCode": "search-prime", "usage": 5 },
                        { "modelCode": "other-tool", "usage": 12 },
                        { "modelCode": "", "usage": 3 }
                    ]
                }]
            }
        });
        let usage = model_usage(&value);
        assert_eq!(usage.len(), 2);
        assert_eq!(usage[0].model_name, "search-prime");
        assert_eq!(usage[0].unit, Unit::Credits);
        assert!((usage[0].usage - 25.0).abs() < 1e-6);
        assert_eq!(usage[1].model_name, "other-tool");
        assert!((usage[1].usage - 12.0).abs() < 1e-6);
    }

    #[test]
    fn model_usage_is_empty_without_usage_details() {
        let value = json!({ "data": { "limits": [{ "rawType": "TOKENS_LIMIT" }] } });
        assert!(model_usage(&value).is_empty());
    }

    #[test]
    fn team_scope_requires_both_ids_when_set() {
        assert_eq!(team_scope(&json!({})).ok(), Some(None));
        assert_eq!(
            team_scope(&json!({"organization_id": "org-1", "project_id": "proj-1"})).ok(),
            Some(Some(TeamScope {
                organization_id: "org-1".to_string(),
                project_id: "proj-1".to_string(),
            }))
        );
        assert!(matches!(
            team_scope(&json!({"organization_id": "org-1"})),
            Err(ProviderError::Config(_))
        ));
        assert!(matches!(
            team_scope(&json!({"project_id": "proj-1"})),
            Err(ProviderError::Config(_))
        ));
    }

    #[tokio::test]
    async fn fetch_sends_team_headers_and_type_query_param() {
        use axum::{extract::Query, http::HeaderMap, routing::get, Router};
        use std::collections::HashMap;

        let app = Router::new().route(
            LIMITS_PATH,
            get(
                |headers: HeaderMap, Query(params): Query<HashMap<String, String>>| async move {
                    assert_eq!(params.get("type").map(String::as_str), Some("2"));
                    assert_eq!(
                        headers.get(ORG_HEADER).and_then(|v| v.to_str().ok()),
                        Some("org-42")
                    );
                    assert_eq!(
                        headers.get(PROJECT_HEADER).and_then(|v| v.to_str().ok()),
                        Some("proj-99")
                    );
                    QUOTA_FIXTURE
                },
            ),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let scope = TeamScope {
            organization_id: "org-42".to_string(),
            project_id: "proj-99".to_string(),
        };
        let snap = fetch_with_base(
            &client,
            &format!("http://{addr}"),
            Region::Intl,
            "test-key",
            Some(&scope),
        )
        .await
        .expect("team fetch ok");
        assert_eq!(snap.unit, Unit::Tokens);

        server.abort();
    }
}
