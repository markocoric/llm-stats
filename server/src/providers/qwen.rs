//! QwenCloud Token Plan adapter (Personal, Singapore `ap-southeast-1`).
//!
//! QwenCloud does not expose a public REST endpoint for Token Plan quota. The
//! supported path is the official `bl` CLI:
//!
//! ```text
//! bl usage token-plan --output json
//! ```
//!
//! The CLI keeps an OAuth session per `HOME` directory, so multiple Qwen
//! accounts can be isolated by setting `config_json.home` differently.

use std::process::Stdio;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::Value;

use super::{
    clamp_percent, ratio_to_percent, safe_mul, safe_sub, NormalizedSnapshot, ProviderError,
    QuotaWindow, Unit,
};

const DEFAULT_COMMAND: &str = "bl";
const DEFAULT_TIMEOUT_SECS: u64 = 15;
const MAX_TIMEOUT_SECS: u64 = 60;

/// Internal console action used by `bl usage token-plan`. It returns the same
/// monthly percentage *plus* the plan's credit totals, which the public
/// `usage token-plan` projection drops.
const TOKENPLAN_USAGE_API: &str = "zeldaHttp.apikeyMgr./tokenplan/personal/api/v2/usage";

/// The credit lookup is a best-effort enrichment; never let it eat the whole
/// provider request budget.
const TOKEN_USAGE_TIMEOUT: Duration = Duration::from_secs(5);

/// The only executable the adapter may ever run (matched by file name, so an
/// absolute path such as `/usr/local/bin/bl` is fine). Account config is
/// writable by any API credential, so this must never become arbitrary.
const ALLOWED_COMMAND_NAME: &str = "bl";

/// Allowlist of CLI arguments: the documented quota-read invocation only.
const ALLOWED_ARGS: &[&str] = &[
    "usage",
    "token-plan",
    "--output",
    "json",
    "--console-site",
    "international",
    "china",
];

/// Rejects any executable other than `bl`.
fn validate_command(command: &str) -> Result<(), ProviderError> {
    let name = std::path::Path::new(command)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    if name != ALLOWED_COMMAND_NAME {
        return Err(ProviderError::Config(
            "config.command must be the 'bl' executable".to_string(),
        ));
    }
    Ok(())
}

/// Restricts arguments to the quota-read subcommand and known flags.
fn validate_args(args: &[String]) -> Result<(), ProviderError> {
    match args {
        [first, second, ..] if first.as_str() == "usage" && second.as_str() == "token-plan" => {}
        _ => {
            return Err(ProviderError::Config(
                "config.args must start with [\"usage\", \"token-plan\"]".to_string(),
            ));
        }
    }
    for arg in args {
        if !ALLOWED_ARGS.contains(&arg.as_str()) {
            return Err(ProviderError::Config(format!(
                "config.args contains a disallowed argument {arg:?}"
            )));
        }
    }
    Ok(())
}

/// `HOME` isolates OAuth sessions; require an absolute path without `..` so
/// config cannot point the CLI at arbitrary relative locations.
fn validate_home(home: &str) -> Result<(), ProviderError> {
    let path = std::path::Path::new(home);
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(ProviderError::Config(
            "config.home must be an absolute path without '..' segments".to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct CliOptions {
    command: String,
    args: Vec<String>,
    home: Option<String>,
    timeout: Duration,
}

impl CliOptions {
    fn from_config(config: &Value) -> Result<Self, ProviderError> {
        let command = config
            .get("command")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_COMMAND)
            .to_string();

        let args = match config.get("args") {
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str().map(str::to_string).ok_or_else(|| {
                        ProviderError::Config("config.args must be an array of strings".to_string())
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => {
                return Err(ProviderError::Config(
                    "config.args must be an array of strings".to_string(),
                ))
            }
            None => ["usage", "token-plan", "--output", "json"]
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
        };

        let home = config
            .get("home")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);

        let timeout_secs = config
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_TIMEOUT_SECS);

        validate_command(&command)?;
        validate_args(&args)?;
        if let Some(home) = &home {
            validate_home(home)?;
        }

        Ok(Self {
            command,
            args,
            home,
            timeout: Duration::from_secs(timeout_secs),
        })
    }
}

pub async fn fetch(config: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let options = CliOptions::from_config(config)?;
    let value = run_cli(&options).await?;
    let mut snapshot = normalize(&value)?;

    // Token/credit totals are optional: `token_limit` in the account config is
    // the fallback when the undocumented console action is unavailable.
    let token_limit = parse_token_limit(config)?;
    match fetch_token_credits(&options).await {
        Ok(credits) => attach_token_plan(&mut snapshot, credits.total, credits.used, "api"),
        Err(error) => {
            tracing::warn!(
                %error,
                provider = "qwen_token_plan",
                "token plan credit lookup failed"
            );
            if let Some(limit) = token_limit {
                attach_token_plan_from_percent(&mut snapshot, limit);
            }
            if let Some(object) = snapshot.raw_json.as_object_mut() {
                object.insert(
                    "token_plan_error".to_string(),
                    Value::String(error.to_string()),
                );
            }
        }
    }

    Ok(snapshot)
}

async fn run_cli(options: &CliOptions) -> Result<Value, ProviderError> {
    run_json(options, &options.args, options.timeout).await
}

async fn run_json(
    options: &CliOptions,
    args: &[String],
    timeout: Duration,
) -> Result<Value, ProviderError> {
    let mut command = tokio::process::Command::new(&options.command);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    if let Some(home) = &options.home {
        command.env("HOME", home);
    }

    // `kill_on_drop` guarantees the child is terminated when the timeout drops
    // the future, so a hung `bl` process cannot leak. A missing executable is
    // reported clearly instead of a bare "No such file or directory".
    let output = match tokio::time::timeout(timeout, command.output()).await {
        Ok(Ok(result)) => result,
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ProviderError::Cli(format!(
                "{} was not found; install bailian-cli or set config.command to an absolute path",
                options.command
            )))
        }
        Ok(Err(error)) => return Err(ProviderError::Io(error)),
        Err(_) => {
            return Err(ProviderError::Cli(format!(
                "{} timed out after {}s",
                options.command,
                timeout.as_secs()
            )))
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = super::sanitize_error_text(stderr.trim(), 400);
        let lowered = stderr.to_ascii_lowercase();
        let looks_like_auth_failure = [
            "auth",
            "login",
            "log in",
            "oauth",
            "expired",
            "unauthorized",
            "credential",
        ]
        .iter()
        .any(|keyword| lowered.contains(keyword));

        if looks_like_auth_failure {
            return Err(ProviderError::ReauthRequired(if message.is_empty() {
                "run `bl auth login --oauth --console-site international`".to_string()
            } else {
                message
            }));
        }

        return Err(ProviderError::Cli(format!(
            "{} exited with {}: {}",
            options.command, output.status, message
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err(ProviderError::InvalidResponse(
            "qwen cli returned empty stdout".to_string(),
        ));
    }

    parse_cli_stdout(trimmed)
}

/// Reads the payload from whatever the CLI printed.
///
/// A strict `from_str` on the whole stream is the fast path, but the CLI can put
/// noise on the same descriptor: `bl` 2.18.2 emits an `UPDATE_AVAILABLE` notice next
/// to the payload, and a leading progress line is just as plausible. Without this,
/// a cosmetic banner would surface as a broken account.
///
/// Deliberately permissive about *framing*, never about content: the first JSON
/// object found is handed to `normalize`, which still rejects a payload that has no
/// quota fields, so a banner alone cannot produce a bogus reading.
fn parse_cli_stdout(trimmed: &str) -> Result<Value, ProviderError> {
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Ok(value);
    }

    let invalid = |error: serde_json::Error| {
        ProviderError::InvalidResponse(format!(
            "{error} while parsing {}",
            super::sanitize_error_text(trimmed, 200)
        ))
    };

    let Some(start) = trimmed.find('{') else {
        return Err(ProviderError::InvalidResponse(format!(
            "no JSON object found while parsing {}",
            super::sanitize_error_text(trimmed, 200)
        )));
    };

    let mut deserializer =
        serde_json::Deserializer::from_str(&trimmed[start..]).into_iter::<Value>();
    match deserializer.next() {
        Some(Ok(value)) => Ok(value),
        Some(Err(error)) => Err(invalid(error)),
        None => Err(ProviderError::InvalidResponse(format!(
            "no JSON object found while parsing {}",
            super::sanitize_error_text(trimmed, 200)
        ))),
    }
}

#[derive(Debug, Deserialize)]
struct TokenPlanUsage {
    #[serde(rename = "per1MonthPercentage", default)]
    per_1_month_percentage: Option<f64>,
    #[serde(rename = "per1MonthResetTime", default)]
    per_1_month_reset_time: Option<i64>,
    #[serde(rename = "hasQuotaData", default)]
    has_quota_data: Option<bool>,
    #[serde(rename = "per5HourPercentage", default)]
    per_5_hour_percentage: Option<f64>,
    #[serde(rename = "per7DayPercentage", default)]
    per_7_day_percentage: Option<f64>,
    #[serde(rename = "per1WeekPercentage", default)]
    per_1_week_percentage: Option<f64>,
}

fn normalize(value: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let usage = TokenPlanUsage::deserialize(value).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "qwen token plan: {}",
            super::sanitize_error_text(&error.to_string(), 200)
        ))
    })?;

    if usage.has_quota_data == Some(false) {
        return Err(ProviderError::Unavailable(
            "Qwen reported no token plan quota data".to_string(),
        ));
    }

    let (ratio, reset_ms) = if let Some(ratio) = usage.per_1_month_percentage {
        (ratio, usage.per_1_month_reset_time)
    } else if let Some(ratio) = usage.per_5_hour_percentage {
        (ratio, None)
    } else if let Some(ratio) = usage.per_7_day_percentage {
        (ratio, None)
    } else if let Some(ratio) = usage.per_1_week_percentage {
        (ratio, None)
    } else {
        return Err(ProviderError::InvalidResponse(
            "qwen token plan payload had no percentage fields".to_string(),
        ));
    };

    let used = ratio_to_percent(ratio).ok_or_else(|| {
        ProviderError::InvalidResponse("qwen token plan percentage was not finite".to_string())
    })?;
    let remaining = safe_sub(100.0, used).and_then(clamp_percent);

    Ok(NormalizedSnapshot {
        unit: Unit::Percent,
        remaining,
        limit_total: Some(100.0),
        used: Some(used),
        secondary_balance: None,
        secondary_label: None,
        reset_at: reset_ms.and_then(ms_to_rfc3339),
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
        raw_json: value.clone(),
    })
}

fn ms_to_rfc3339(milliseconds: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(milliseconds)
        .map(|timestamp| timestamp.to_rfc3339_opts(SecondsFormat::Secs, true))
}

#[derive(Debug, Clone, Copy)]
struct TokenCredits {
    used: f64,
    total: f64,
}

/// Reads the plan's credit totals from the same console action `bl` uses.
///
/// The public `usage token-plan` command projects only percentages, so this
/// deliberately undocumented call is the only way to get exact totals. The
/// arguments are fixed here (never user-provided); the console *site* is reused
/// from the validated primary invocation.
async fn fetch_token_credits(options: &CliOptions) -> Result<TokenCredits, ProviderError> {
    let mut args = vec![
        "console".to_string(),
        "call".to_string(),
        "--api".to_string(),
        TOKENPLAN_USAGE_API.to_string(),
        "--data".to_string(),
        "{}".to_string(),
        "--output".to_string(),
        "json".to_string(),
    ];
    if let Some(site) = console_site(&options.args) {
        args.push("--console-site".to_string());
        args.push(site.to_string());
    }

    let value = run_json(options, &args, options.timeout.min(TOKEN_USAGE_TIMEOUT)).await?;
    parse_token_credits(&value)
}

fn console_site(args: &[String]) -> Option<&str> {
    args.windows(2).find_map(|pair| match pair {
        [flag, value] if flag.as_str() == "--console-site" => Some(value.as_str()),
        _ => None,
    })
}

fn parse_token_credits(value: &Value) -> Result<TokenCredits, ProviderError> {
    let invalid = |message: &str| ProviderError::InvalidResponse(message.to_string());

    if value.get("successResponse").and_then(Value::as_bool) == Some(false) {
        return Err(invalid("qwen console call reported a failed response"));
    }
    if value.pointer("/data/success").and_then(Value::as_bool) == Some(false) {
        return Err(invalid(
            "qwen console call reported a failed gateway response",
        ));
    }

    let body = value
        .pointer("/data/DataV2/data")
        .ok_or_else(|| invalid("qwen console call had no DataV2 body"))?;
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(invalid("qwen token plan usage call was not successful"));
    }

    let data = body
        .get("data")
        .ok_or_else(|| invalid("qwen token plan usage had no data"))?;
    let number = |key: &str| -> Result<f64, ProviderError> {
        data.get(key)
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .ok_or_else(|| invalid(&format!("qwen token plan {key} was missing")))
    };

    let total = number("per1MonthTotalCredits")?;
    if total <= 0.0 {
        return Err(invalid("qwen token plan total credits was not positive"));
    }

    Ok(TokenCredits {
        used: number("per1MonthUsedCredits")?.max(0.0),
        total,
    })
}

/// Validates the optional `token_limit` fallback (e.g. 200000 tokens/month).
fn parse_token_limit(config: &Value) -> Result<Option<f64>, ProviderError> {
    match config.get("token_limit") {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => {
            let value = raw.as_f64().ok_or_else(|| {
                ProviderError::Config("config.token_limit must be a number".to_string())
            })?;
            if !value.is_finite() || value <= 0.0 || value > 1_000_000_000_000.0 {
                return Err(ProviderError::Config(
                    "config.token_limit must be greater than 0".to_string(),
                ));
            }
            Ok(Some(value))
        }
    }
}

/// Stores the token/credit totals inside `raw_json`, where [`quota_windows`]
/// can turn them into a dashboard window without another provider call.
fn attach_token_plan(snapshot: &mut NormalizedSnapshot, total: f64, used: f64, source: &str) {
    let total = total.round();
    if !total.is_finite() || total <= 0.0 {
        return;
    }
    if !used.is_finite() {
        return;
    }
    let used = used.clamp(0.0, total).round();

    if let Some(object) = snapshot.raw_json.as_object_mut() {
        object.insert(
            "llm_stats_token_plan".to_string(),
            serde_json::json!({
                "total": total,
                "used": used,
                "source": source,
            }),
        );
    }
}

fn attach_token_plan_from_percent(snapshot: &mut NormalizedSnapshot, limit: f64) {
    let Some(used_percent) = snapshot.used else {
        return;
    };
    let Some(scaled) = safe_mul(limit, used_percent).filter(|value| value.is_finite()) else {
        return;
    };
    attach_token_plan(snapshot, limit, scaled / 100.0, "config");
}

fn token_plan_window(raw: &Value) -> Option<QuotaWindow> {
    let plan = raw.get("llm_stats_token_plan")?;
    let total = plan
        .get("total")?
        .as_f64()
        .filter(|value| value.is_finite() && *value > 0.0)?;
    let used = plan
        .get("used")?
        .as_f64()
        .filter(|value| value.is_finite())?
        .clamp(0.0, total);

    Some(QuotaWindow {
        label: "Monthly tokens".to_string(),
        unit: Unit::Tokens,
        remaining: safe_sub(total, used).map(|value| value.max(0.0)),
        limit_total: Some(total),
        used: Some(used),
        // The monthly reset is already shown by the primary percentage metric,
        // so repeating it here would duplicate the same "resets in ..." text.
        reset_at: None,
    })
}

/// Extracts every quota window QwenCloud exposes (month, week, 7-day, 5-hour).
pub(crate) fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    let usage = match TokenPlanUsage::deserialize(raw) {
        Ok(usage) => usage,
        Err(_) => return Vec::new(),
    };

    let mut windows = Vec::new();
    if let Some(ratio) = usage.per_1_month_percentage {
        if let Some(window) = window("1 month", ratio, usage.per_1_month_reset_time) {
            windows.push(window);
        }
    }
    if let Some(ratio) = usage.per_1_week_percentage {
        if let Some(window) = window("1 week", ratio, None) {
            windows.push(window);
        }
    }
    if let Some(ratio) = usage.per_7_day_percentage {
        if let Some(window) = window("7 days", ratio, None) {
            windows.push(window);
        }
    }
    if let Some(ratio) = usage.per_5_hour_percentage {
        if let Some(window) = window("5 hours", ratio, None) {
            windows.push(window);
        }
    }
    if let Some(window) = token_plan_window(raw) {
        windows.push(window);
    }
    windows
}

fn window(label: &str, ratio: f64, reset_ms: Option<i64>) -> Option<QuotaWindow> {
    let used = ratio_to_percent(ratio)?;
    let remaining = safe_sub(100.0, used).and_then(clamp_percent);
    Some(QuotaWindow {
        label: label.to_string(),
        unit: Unit::Percent,
        remaining,
        limit_total: Some(100.0),
        used: Some(used),
        reset_at: reset_ms.and_then(ms_to_rfc3339),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN_PLAN_FIXTURE: &str = include_str!("../../tests/fixtures/qwen_token_plan.json");
    const CONSOLE_FIXTURE: &str = include_str!("../../tests/fixtures/qwen_console_token_plan.json");

    fn fixture() -> Value {
        serde_json::from_str(TOKEN_PLAN_FIXTURE).expect("fixture is valid JSON")
    }

    fn console_fixture() -> Value {
        serde_json::from_str(CONSOLE_FIXTURE).expect("fixture is valid JSON")
    }

    #[test]
    fn parses_console_credit_totals() {
        let credits = parse_token_credits(&console_fixture()).expect("credits");
        assert!((credits.total - 200_000.0).abs() < 1e-9);
        assert!((credits.used - 81_290.705_899_166_6).abs() < 1e-6);
    }

    #[test]
    fn rejects_failed_console_responses() {
        assert!(parse_token_credits(&serde_json::json!({
            "successResponse": false
        }))
        .is_err());
        assert!(parse_token_credits(&serde_json::json!({
            "successResponse": true,
            "data": {
                "success": true,
                "DataV2": { "data": { "success": false } }
            }
        }))
        .is_err());
        assert!(parse_token_credits(&serde_json::json!({
            "successResponse": true,
            "data": {
                "success": true,
                "DataV2": { "data": { "success": true, "data": {} } }
            }
        }))
        .is_err());
    }

    #[test]
    fn attaches_rounded_totals_and_exposes_token_window() {
        let mut snapshot = normalize(&fixture()).expect("normalize");
        attach_token_plan(&mut snapshot, 200_000.0, 81_290.705_899_166_6, "api");

        let plan = snapshot
            .raw_json
            .get("llm_stats_token_plan")
            .expect("token plan block");
        assert_eq!(plan.get("total").and_then(Value::as_f64), Some(200_000.0));
        assert_eq!(plan.get("used").and_then(Value::as_f64), Some(81_291.0));
        assert_eq!(plan.get("source").and_then(Value::as_str), Some("api"));

        let window = quota_windows(&snapshot.raw_json)
            .into_iter()
            .find(|window| window.unit == Unit::Tokens)
            .expect("token window");
        assert_eq!(window.label, "Monthly tokens");
        assert_eq!(window.limit_total, Some(200_000.0));
        assert_eq!(window.used, Some(81_291.0));
        assert_eq!(window.remaining, Some(118_709.0));
        assert_eq!(window.reset_at, None);
    }

    #[test]
    fn config_limit_fallback_derives_used_from_percentage() {
        let mut snapshot = normalize(&fixture()).expect("normalize");
        let percent = snapshot.used.expect("used percent");
        attach_token_plan_from_percent(&mut snapshot, 200_000.0);

        let plan = snapshot
            .raw_json
            .get("llm_stats_token_plan")
            .expect("token plan block");
        let expected = (200_000.0 * percent / 100.0).round();
        assert_eq!(plan.get("used").and_then(Value::as_f64), Some(expected));
        assert_eq!(plan.get("source").and_then(Value::as_str), Some("config"));
    }

    #[test]
    fn token_limit_is_optional_and_validated() {
        assert_eq!(parse_token_limit(&Value::Null).expect("none"), None);
        assert_eq!(
            parse_token_limit(&serde_json::json!({})).expect("none"),
            None
        );
        assert_eq!(
            parse_token_limit(&serde_json::json!({ "token_limit": 200000 })).expect("limit"),
            Some(200_000.0)
        );
        assert!(parse_token_limit(&serde_json::json!({ "token_limit": 0 })).is_err());
        assert!(parse_token_limit(&serde_json::json!({ "token_limit": -1 })).is_err());
        assert!(parse_token_limit(&serde_json::json!({ "token_limit": "200000" })).is_err());
    }

    #[test]
    fn console_site_reuses_the_validated_primary_flag() {
        let args = [
            "usage",
            "token-plan",
            "--output",
            "json",
            "--console-site",
            "china",
        ]
        .map(str::to_string);
        assert_eq!(console_site(&args), Some("china"));
        assert_eq!(console_site(&["usage".to_string()]), None);
    }

    #[test]
    fn normalizes_monthly_usage_ratio() {
        let snapshot = normalize(&fixture()).expect("token plan should normalize");
        assert_eq!(snapshot.unit, Unit::Percent);
        assert_eq!(snapshot.limit_total, Some(100.0));
        let used = snapshot.used.expect("used percent");
        assert!((used - 36.755_541_402_814_196).abs() < 1e-9);
        let remaining = snapshot.remaining.expect("remaining percent");
        assert!((remaining - 63.244_458_597_185_804).abs() < 1e-9);
        assert_eq!(snapshot.reset_at.as_deref(), Some("2026-12-26T16:00:00Z"));
    }

    #[test]
    fn flags_missing_quota_data() {
        let raw: Value = serde_json::from_str(r#"{"hasQuotaData": false}"#).expect("valid JSON");
        assert!(matches!(
            normalize(&raw),
            Err(ProviderError::Unavailable(_))
        ));
    }

    #[test]
    fn deserialization_errors_do_not_echo_secrets() {
        let raw: Value =
            serde_json::from_str(r#"{"per1MonthPercentage": "9f8e7d6c5b4a39281706f5e4d3c2b1a0"}"#)
                .expect("valid JSON");
        let message = normalize(&raw).expect_err("wrong shape").to_string();
        assert!(
            !message.contains("9f8e7d6c5b4a39281706f5e4d3c2b1a0"),
            "{message}"
        );
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn rejects_payload_without_percentages() {
        let raw: Value = serde_json::from_str(r#"{"hasQuotaData": true}"#).expect("valid JSON");
        assert!(matches!(
            normalize(&raw),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn clamps_out_of_range_ratios() {
        let raw: Value =
            serde_json::from_str(r#"{"per1MonthPercentage": 1.5, "hasQuotaData": true}"#)
                .expect("valid JSON");
        let snapshot = normalize(&raw).expect("should normalize");
        assert_eq!(snapshot.used, Some(100.0));
        assert_eq!(snapshot.remaining, Some(0.0));
    }

    #[test]
    fn stdout_with_a_trailing_update_banner_still_parses() {
        // Observed live from bailian-cli 2.18.2: a payload plus an
        // UPDATE_AVAILABLE notice. If that notice ever lands on stdout, the
        // account must keep working.
        let noisy = r#"{"per1MonthPercentage": 0.48, "hasQuotaData": true}
{"warning":{"message":"Update available: 2.18.2 -> 2.21.0","code":"UPDATE_AVAILABLE"}}"#;
        let value = parse_cli_stdout(noisy).expect("first JSON object wins");
        assert_eq!(value["per1MonthPercentage"].as_f64(), Some(0.48));
        assert!(value.get("warning").is_none());
    }

    #[test]
    fn stdout_with_a_leading_log_line_still_parses() {
        let noisy = "fetching usage…\n{\"per1MonthPercentage\": 0.25, \"hasQuotaData\": true}";
        let value = parse_cli_stdout(noisy).expect("leading log line is skipped");
        assert_eq!(value["per1MonthPercentage"].as_f64(), Some(0.25));
    }

    #[test]
    fn stdout_without_any_json_object_is_an_error() {
        assert!(matches!(
            parse_cli_stdout("Update available: 2.18.2 -> 2.21.0"),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn cli_defaults_and_overrides() {
        let defaults = CliOptions::from_config(&Value::Null).expect("defaults");
        assert_eq!(defaults.command, "bl");
        assert_eq!(defaults.args, ["usage", "token-plan", "--output", "json"]);
        assert_eq!(defaults.timeout, Duration::from_secs(15));

        let custom = CliOptions::from_config(&serde_json::json!({
            "command": "/usr/local/bin/bl",
            "args": ["usage", "token-plan"],
            "home": "/var/lib/llm-stats/qwen-a",
            "timeout_secs": 999
        }))
        .expect("custom options");
        assert_eq!(custom.command, "/usr/local/bin/bl");
        assert_eq!(custom.home.as_deref(), Some("/var/lib/llm-stats/qwen-a"));
        assert_eq!(custom.timeout, Duration::from_secs(MAX_TIMEOUT_SECS));
    }

    #[test]
    fn rejects_malformed_args_configuration() {
        let raw = serde_json::json!({"args": "usage token-plan"});
        assert!(matches!(
            CliOptions::from_config(&raw),
            Err(ProviderError::Config(_))
        ));
    }

    #[test]
    fn rejects_non_bl_command() {
        for command in ["/bin/sh", "bash", "/usr/bin/curl", "bl.sh"] {
            let raw = serde_json::json!({
                "command": command,
                "args": ["usage", "token-plan", "--output", "json"]
            });
            assert!(
                matches!(CliOptions::from_config(&raw), Err(ProviderError::Config(_))),
                "command {command:?} should be rejected"
            );
        }
    }

    #[test]
    fn rejects_disallowed_args() {
        for args in [
            serde_json::json!(["auth", "login"]),
            serde_json::json!(["usage"]),
            serde_json::json!([]),
            serde_json::json!(["usage", "token-plan", "--exec", "anything"]),
            serde_json::json!(["usage", "token-plan", "--output", "json; rm -rf /"]),
        ] {
            let raw = serde_json::json!({ "args": args });
            assert!(
                matches!(CliOptions::from_config(&raw), Err(ProviderError::Config(_))),
                "args {args} should be rejected"
            );
        }
    }

    #[test]
    fn rejects_unsafe_home() {
        for home in ["relative/path", "/var/lib/../etc", "/tmp/../../etc"] {
            let raw = serde_json::json!({ "home": home });
            assert!(
                matches!(CliOptions::from_config(&raw), Err(ProviderError::Config(_))),
                "home {home:?} should be rejected"
            );
        }
    }

    #[test]
    fn extracts_monthly_window_from_fixture() {
        let windows = quota_windows(&fixture());
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "1 month");
        assert_eq!(windows[0].unit, Unit::Percent);
        let used = windows[0].used.expect("used percent");
        assert!((used - 36.755_541_402_814_196).abs() < 1e-9);
        assert_eq!(windows[0].reset_at.as_deref(), Some("2026-12-26T16:00:00Z"));
    }

    #[test]
    fn extracts_multiple_windows_when_present() {
        let raw = serde_json::json!({
            "per1MonthPercentage": 0.5,
            "per1WeekPercentage": 0.25,
            "per5HourPercentage": 0.1,
            "hasQuotaData": true
        });
        let windows = quota_windows(&raw);
        let labels: Vec<&str> = windows.iter().map(|window| window.label.as_str()).collect();
        assert_eq!(labels, ["1 month", "1 week", "5 hours"]);
        assert_eq!(windows[0].remaining, Some(50.0));
        assert_eq!(windows[1].remaining, Some(75.0));
        assert_eq!(windows[2].remaining, Some(90.0));
    }
}
