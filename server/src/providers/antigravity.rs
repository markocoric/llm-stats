//! Google Antigravity CLI adapter (`agy usage --json`).
//!
//! Runs the official `agy` CLI (`agy usage --json` by default) and parses the
//! JSON quota summary. Mirrors [`super::qwen`]'s security boundaries:
//!
//! * Only the `agy` executable may ever be run (matched by file name).
//! * Arguments are strictly allowlisted to the documented usage-JSON forms.
//! * Optional `config_json.home` must be an absolute path without `..`
//!   segments so per-account sessions can be isolated safely.
//! * Execution is bounded by an explicit timeout (`default 15s`, `max 60s`)
//!   with `kill_on_drop(true)`.
//!
//! See `docs/provider-research.md` §6.3.

use std::path::{Component, Path};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Map, Value};

use super::{
    as_amount, clamp_percent, ratio_to_percent, sanitize_error_text, NormalizedSnapshot,
    ProviderError, QuotaWindow, Unit,
};

const DEFAULT_COMMAND: &str = "agy";
const ALLOWED_COMMAND_NAME: &str = "agy";
const DEFAULT_TIMEOUT_SECS: u64 = 15;
const MAX_TIMEOUT_SECS: u64 = 60;

const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "antigravity";

/// Rejects any executable other than `agy`.
fn validate_command(command: &str) -> Result<(), ProviderError> {
    let name = Path::new(command)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if name != ALLOWED_COMMAND_NAME {
        return Err(ProviderError::Config(
            "config.command must be the 'agy' executable".to_string(),
        ));
    }
    Ok(())
}

/// Restricts arguments to the documented JSON usage-read invocations only.
fn validate_args(args: &[String]) -> Result<(), ProviderError> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let allowed = matches!(
        refs.as_slice(),
        ["usage", "--json"]
            | ["usage", "--output-format", "json"]
            | ["-p", "/usage", "--output-format", "json"]
    );
    if !allowed {
        return Err(ProviderError::Config(
            "config.args must be [\"usage\", \"--json\"] or [\"usage\", \"--output-format\", \"json\"]".to_string(),
        ));
    }
    Ok(())
}

fn validate_home(home: &str) -> Result<(), ProviderError> {
    let path = Path::new(home);
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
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
            .filter(|v| !v.is_empty())
            .unwrap_or(DEFAULT_COMMAND)
            .to_string();
        validate_command(&command)?;

        let args = match config.get("args") {
            None | Some(Value::Null) => vec!["usage".to_string(), "--json".to_string()],
            Some(Value::Array(items)) => {
                let mut parsed = Vec::with_capacity(items.len());
                for item in items {
                    let text = item.as_str().ok_or_else(|| {
                        ProviderError::Config("config.args entries must be strings".to_string())
                    })?;
                    parsed.push(text.to_string());
                }
                parsed
            }
            Some(_) => {
                return Err(ProviderError::Config(
                    "config.args must be an array of strings".to_string(),
                ));
            }
        };
        validate_args(&args)?;

        let home = match config.get("home") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    validate_home(trimmed)?;
                    Some(trimmed.to_string())
                }
            }
            Some(_) => {
                return Err(ProviderError::Config(
                    "config.home must be a string".to_string(),
                ));
            }
        };

        let timeout_secs = config
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_TIMEOUT_SECS);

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
    let mut cmd = tokio::process::Command::new(&options.command);
    cmd.args(&options.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(home) = options.home.as_deref() {
        cmd.env("HOME", home);
    }

    let output = tokio::time::timeout(options.timeout, cmd.output())
        .await
        .map_err(|_| {
            ProviderError::Unavailable(format!(
                "agy CLI timed out after {}s",
                options.timeout.as_secs()
            ))
        })?
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                ProviderError::Unavailable(
                    "agy CLI not found in PATH; install Antigravity CLI or set config.command"
                        .to_string(),
                )
            } else {
                ProviderError::Io(err)
            }
        })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() {
        let combined = if stderr.trim().is_empty() {
            stdout.as_ref()
        } else {
            stderr.as_ref()
        };
        let lower = combined.to_ascii_lowercase();
        if lower.contains("not signed in")
            || lower.contains("login")
            || lower.contains("reauth")
            || lower.contains("unauthenticated")
            || lower.contains("unauthorized")
        {
            return Err(ProviderError::ReauthRequired(
                "Antigravity CLI is not signed in; run `agy login` on the server".to_string(),
            ));
        }
        return Err(ProviderError::Unavailable(format!(
            "agy CLI exited with {}: {}",
            output.status,
            sanitize_error_text(combined.trim(), 240)
        )));
    }

    let value: Value = serde_json::from_str(stdout.trim()).map_err(|err| {
        ProviderError::InvalidResponse(format!(
            "agy CLI output was not valid JSON: {}",
            sanitize_error_text(&err.to_string(), 200)
        ))
    })?;

    normalize(&value)
}

fn find_groups(payload: &Value) -> Option<&Vec<Value>> {
    payload
        .get("command")
        .and_then(|c| c.get("data"))
        .and_then(|d| d.get("groups"))
        .and_then(Value::as_array)
        .or_else(|| {
            payload
                .get("data")
                .and_then(|d| d.get("groups"))
                .and_then(Value::as_array)
        })
        .or_else(|| payload.get("groups").and_then(Value::as_array))
}

fn window_display(raw_window: &str) -> Result<&'static str, ProviderError> {
    match raw_window.trim().to_ascii_lowercase().as_str() {
        "weekly" | "week" | "7d" => Ok("Weekly"),
        "5h" | "five_hour" | "five-hour" | "session" => Ok("Session (5h)"),
        other => Err(ProviderError::InvalidResponse(format!(
            "unknown Antigravity quota window {other:?}"
        ))),
    }
}

fn check_bucket_status(bucket: &Value) -> Result<(), ProviderError> {
    let Some(status) = bucket
        .get("status")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
    else {
        return Ok(());
    };
    if status.is_empty() {
        return Ok(());
    }
    match status.as_str() {
        "ok" | "active" | "available" | "normal" | "healthy" | "warning" | "low" | "exhausted"
        | "limit_reached" | "depleted" => Ok(()),
        other => Err(ProviderError::InvalidResponse(format!(
            "Antigravity bucket reported non-healthy status {other:?}"
        ))),
    }
}

fn parse_groups_strict(payload: &Value) -> Result<Vec<QuotaWindow>, ProviderError> {
    let groups = find_groups(payload).ok_or_else(|| {
        ProviderError::InvalidResponse("Antigravity payload missing groups array".to_string())
    })?;

    let mut windows = Vec::new();
    for group in groups {
        let group_name = group
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Models");

        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };

        for bucket in buckets {
            check_bucket_status(bucket)?;
            let raw_window = bucket
                .get("window")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    ProviderError::InvalidResponse(
                        "Antigravity bucket missing window field".to_string(),
                    )
                })?;
            let window_label = window_display(raw_window)?;

            let fraction = bucket
                .get("remaining_fraction")
                .or_else(|| bucket.get("remainingFraction"))
                .and_then(as_amount)
                .ok_or_else(|| {
                    ProviderError::InvalidResponse(
                        "Antigravity bucket missing numeric remaining_fraction".to_string(),
                    )
                })?;
            let remaining = ratio_to_percent(fraction).ok_or_else(|| {
                ProviderError::InvalidResponse(
                    "Antigravity remaining_fraction out of range".to_string(),
                )
            })?;
            let used = clamp_percent(100.0 - remaining).ok_or_else(|| {
                ProviderError::InvalidResponse("Antigravity used percent overflow".to_string())
            })?;

            let reset_at = bucket
                .get("reset_time")
                .or_else(|| bucket.get("resetTime"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            windows.push(QuotaWindow {
                label: format!("{group_name} · {window_label}"),
                unit: Unit::Percent,
                remaining: Some(remaining),
                limit_total: Some(100.0),
                used: Some(used),
                reset_at,
            });
        }
    }

    if windows.is_empty() {
        return Err(ProviderError::InvalidResponse(
            "Antigravity payload contained no usable quota buckets".to_string(),
        ));
    }
    Ok(windows)
}

/// Extracts all group/window quotas from a stored Antigravity raw payload.
pub fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    parse_groups_strict(raw).unwrap_or_default()
}

pub fn normalize(payload: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let windows = parse_groups_strict(payload)?;
    let primary = windows
        .iter()
        .min_by(|a, b| {
            let ra = a.remaining.unwrap_or(f64::INFINITY);
            let rb = b.remaining.unwrap_or(f64::INFINITY);
            ra.total_cmp(&rb)
        })
        .ok_or_else(|| {
            ProviderError::InvalidResponse("Antigravity payload had no quota windows".to_string())
        })?;

    let mut raw = match payload.as_object() {
        Some(obj) => obj.clone(),
        None => Map::new(),
    };
    raw.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));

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
        raw_json: Value::Object(raw),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const USAGE_FIXTURE: &str = include_str!("../../tests/fixtures/antigravity_usage.json");

    #[test]
    fn normalizes_documented_multi_group_fixture() {
        let payload: Value = serde_json::from_str(USAGE_FIXTURE).expect("valid fixture");
        let snapshot = normalize(&payload).expect("normalize fixture");

        assert_eq!(snapshot.unit, Unit::Percent);
        // Tightest bucket is Gemini Models weekly at 81% remaining.
        assert_eq!(snapshot.remaining, Some(81.0));
        assert_eq!(snapshot.used, Some(19.0));
        assert_eq!(snapshot.limit_total, Some(100.0));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2026-12-13T05:29:58Z"));
        assert_eq!(snapshot.raw_json[PRODUCT_KEY].as_str(), Some("antigravity"));

        let windows = quota_windows(&snapshot.raw_json);
        assert_eq!(windows.len(), 4);
        assert_eq!(windows[0].label, "Gemini Models · Weekly");
        assert_eq!(windows[1].label, "Gemini Models · Session (5h)");
        assert_eq!(windows[2].label, "Claude and GPT models · Weekly");
        assert_eq!(windows[3].label, "Claude and GPT models · Session (5h)");
        assert_eq!(windows[3].reset_at, None);
    }

    #[test]
    fn accepts_starter_tier_with_weekly_buckets_only() {
        let payload = json!({
            "groups": [{
                "name": "Gemini Models",
                "buckets": [{
                    "window": "weekly",
                    "remaining_fraction": 0.65,
                    "status": "ok",
                    "reset_time": "2026-12-20T00:00:00Z"
                }]
            }]
        });
        let snapshot = normalize(&payload).expect("starter tier ok");
        assert_eq!(snapshot.remaining, Some(65.0));
        assert_eq!(quota_windows(&snapshot.raw_json).len(), 1);
    }

    #[test]
    fn rejects_unknown_window_and_error_status() {
        let bad_window = json!({
            "groups": [{
                "name": "Gemini Models",
                "buckets": [{ "window": "hourly", "remaining_fraction": 0.5, "status": "ok" }]
            }]
        });
        assert!(matches!(
            normalize(&bad_window),
            Err(ProviderError::InvalidResponse(_))
        ));

        let bad_status = json!({
            "groups": [{
                "name": "Gemini Models",
                "buckets": [{ "window": "weekly", "remaining_fraction": 0.5, "status": "error" }]
            }]
        });
        assert!(matches!(
            normalize(&bad_status),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn validates_cli_allowlist_and_home_path() {
        assert!(CliOptions::from_config(&json!({})).is_ok());
        assert!(CliOptions::from_config(&json!({
            "command": "/usr/local/bin/agy",
            "args": ["usage", "--output-format", "json"],
            "home": "/Users/alice"
        }))
        .is_ok());
        assert!(matches!(
            CliOptions::from_config(&json!({"command": "/bin/sh"})),
            Err(ProviderError::Config(_))
        ));
        assert!(matches!(
            CliOptions::from_config(&json!({"args": ["usage", "--eval", "rm"]})),
            Err(ProviderError::Config(_))
        ));
        assert!(matches!(
            CliOptions::from_config(&json!({"home": "/tmp/../etc"})),
            Err(ProviderError::Config(_))
        ));
    }
}
