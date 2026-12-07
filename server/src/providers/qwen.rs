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
    clamp_percent, ratio_to_percent, safe_sub, NormalizedSnapshot, ProviderError, QuotaWindow, Unit,
};

const DEFAULT_COMMAND: &str = "bl";
const DEFAULT_TIMEOUT_SECS: u64 = 15;
const MAX_TIMEOUT_SECS: u64 = 60;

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
    if args.len() < 2 || args[0] != "usage" || args[1] != "token-plan" {
        return Err(ProviderError::Config(
            "config.args must start with [\"usage\", \"token-plan\"]".to_string(),
        ));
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
    normalize(&value)
}

async fn run_cli(options: &CliOptions) -> Result<Value, ProviderError> {
    let mut command = tokio::process::Command::new(&options.command);
    command
        .args(&options.args)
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
    let output = match tokio::time::timeout(options.timeout, command.output()).await {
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
                options.timeout.as_secs()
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

    serde_json::from_str(trimmed).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "{error} while parsing {}",
            super::sanitize_error_text(trimmed, 200)
        ))
    })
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
    let usage = TokenPlanUsage::deserialize(value)
        .map_err(|error| ProviderError::InvalidResponse(format!("qwen token plan: {error}")))?;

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
        raw_json: value.clone(),
    })
}

fn ms_to_rfc3339(milliseconds: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp_millis(milliseconds)
        .map(|timestamp| timestamp.to_rfc3339_opts(SecondsFormat::Secs, true))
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

    fn fixture() -> Value {
        serde_json::from_str(TOKEN_PLAN_FIXTURE).expect("fixture is valid JSON")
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
