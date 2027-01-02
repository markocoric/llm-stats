//! OpenAI Codex / ChatGPT subscription adapter (`chatgpt.com/backend-api/wham/usage`).
//!
//! Uses the internal ChatGPT backend usage endpoint queried by the official
//! Codex CLI (`/usage`). Supports two credential modes:
//!
//! 1. **Local `auth.json` mode** (when `secret` is empty or one of the
//!    placeholder sentinels `"local"`, `"auth.json"`, `"cli"`): reads
//!    `<home>/.codex/auth.json` (where `<home>` defaults to `$HOME` or
//!    `config_json.home`). Never touches `refresh_token`, so it never
//!    invalidates the user's local Codex CLI session.
//! 2. **Secret mode** (for remote/headless servers): accepts either a raw
//!    ChatGPT OAuth `access_token` or a full `auth.json` JSON payload in
//!    `secret`, with an optional `config_json.account_id` override.
//!
//! There is deliberately **no** `base_url` override: `config_json` is writable
//! with any API credential, so a configurable host would let a dashboard write
//! leak the OAuth Bearer token to an attacker-controlled server.

use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, SecondsFormat};
use serde_json::{Map, Value};

use super::{
    as_amount, clamp_percent, get_json_with, sanitize_error_text, NormalizedSnapshot,
    ProviderError, QuotaWindow, Unit,
};

const BASE_URL: &str = "https://chatgpt.com";
const USAGE_PATH: &str = "/backend-api/wham/usage";
const ACCOUNT_ID_HEADER: &str = "ChatGPT-Account-Id";

const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "openai_codex";
const PLAN_KEY: &str = "llm_stats_plan_type";
const LIMIT_REACHED_KEY: &str = "llm_stats_limit_reached";

const REAUTH_HINT: &str =
    "OpenAI Codex session expired or invalid; run `codex login` or update the token";

/// Resolved OAuth credentials for one poll. Never logged or included in errors.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedAuth {
    access_token: String,
    account_id: Option<String>,
}

/// Sentinel values in `accounts.secret` that select local `~/.codex/auth.json`.
fn is_local_sentinel(secret: &str) -> bool {
    let trimmed = secret.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("local")
        || trimmed.eq_ignore_ascii_case("auth.json")
        || trimmed.eq_ignore_ascii_case("cli")
}

/// Validates an optional `config_json.home` path: must be absolute with no `..`
/// segments so dashboard-writable config cannot traverse outside intended dirs.
fn validate_home(home: &str) -> Result<PathBuf, ProviderError> {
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
    Ok(path.to_path_buf())
}

fn config_string<'a>(config: &'a Value, key: &str) -> Option<&'a str> {
    config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Extracts `access_token` and optional `account_id` from a Codex `auth.json`
/// document (supports both nested `tokens.*` and flat top-level keys).
fn parse_auth_json(raw: &str) -> Result<ResolvedAuth, ProviderError> {
    let value: Value = serde_json::from_str(raw).map_err(|error| {
        ProviderError::Config(format!(
            "invalid Codex auth.json: {}",
            sanitize_error_text(&error.to_string(), 160)
        ))
    })?;

    let tokens = value.get("tokens").unwrap_or(&value);
    let access_token = tokens
        .get("access_token")
        .or_else(|| value.get("access_token"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| {
            ProviderError::ReauthRequired(
                "Codex auth.json has no access_token; run `codex login`".to_string(),
            )
        })?
        .to_string();

    let account_id = tokens
        .get("account_id")
        .or_else(|| value.get("account_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string);

    Ok(ResolvedAuth {
        access_token,
        account_id,
    })
}

async fn resolve_auth(secret: &str, config: &Value) -> Result<ResolvedAuth, ProviderError> {
    let config_account_id = config_string(config, "account_id").map(str::to_string);

    let mut auth = if is_local_sentinel(secret) {
        let home_dir = match config_string(config, "home") {
            Some(custom) => validate_home(custom)?,
            None => {
                let env_home = std::env::var("HOME").map_err(|_| {
                    ProviderError::Config(
                        "HOME is not set; set config.home or provide a Codex access token"
                            .to_string(),
                    )
                })?;
                validate_home(&env_home)?
            }
        };

        let auth_path = home_dir.join(".codex").join("auth.json");
        let raw = tokio::fs::read_to_string(&auth_path).await.map_err(|err| {
            ProviderError::ReauthRequired(format!(
                "could not read Codex auth.json ({}): run `codex login` or provide a token",
                sanitize_error_text(&err.to_string(), 160)
            ))
        })?;
        parse_auth_json(&raw)?
    } else {
        let trimmed = secret.trim();
        if trimmed.starts_with('{') {
            parse_auth_json(trimmed)?
        } else {
            ResolvedAuth {
                access_token: trimmed.to_string(),
                account_id: None,
            }
        }
    };

    if config_account_id.is_some() {
        auth.account_id = config_account_id;
    }

    Ok(auth)
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    // Host is fixed to `BASE_URL` on purpose: no `base_url` override.
    let auth = resolve_auth(secret, config).await?;
    fetch_with_base(client, BASE_URL, &auth).await
}

async fn fetch_with_base(
    client: &reqwest::Client,
    base_url: &str,
    auth: &ResolvedAuth,
) -> Result<NormalizedSnapshot, ProviderError> {
    let url = format!("{base_url}{USAGE_PATH}");
    let payload = match get_json_with(client, &url, |request| {
        let req = request.bearer_auth(&auth.access_token);
        match auth.account_id.as_deref() {
            Some(account_id) => req.header(ACCOUNT_ID_HEADER, account_id),
            None => req,
        }
    })
    .await
    {
        Ok(value) => value,
        Err(ProviderError::Unauthorized) => {
            return Err(ProviderError::ReauthRequired(REAUTH_HINT.to_string()));
        }
        Err(error) => return Err(error),
    };

    normalize(&payload)
}

/// Formats a Unix-seconds `reset_at` timestamp as RFC3339 UTC.
fn format_reset_at(window: &Value) -> Option<String> {
    let secs = window.get("reset_at").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
    })?;
    if secs <= 0 {
        return None;
    }
    DateTime::from_timestamp(secs, 0).map(|dt| dt.to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// Derives a human-readable window label from `limit_window_seconds`.
///
/// Observed values:
/// - `18_000` (5h) on paid Plus/Pro plans → `"Session (5h)"`
/// - `604_800` (7d) on paid Plus/Pro plans → `"Weekly"`
/// - `2_592_000` (30d) on Free plan → `"Monthly"`
fn label_for_window(window: &Value, fallback: &str) -> String {
    let Some(secs) = window.get("limit_window_seconds").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().and_then(|i| u64::try_from(i).ok()))
    }) else {
        return fallback.to_string();
    };

    match secs {
        18_000 => "Session (5h)".to_string(),
        86_400 => "Daily".to_string(),
        604_800 => "Weekly".to_string(),
        2_592_000 => "Monthly".to_string(),
        s if s >= 86_400 && s.checked_rem(86_400) == Some(0) => {
            format!("{}d window", s / 86_400)
        }
        s if s >= 3_600 && s.checked_rem(3_600) == Some(0) => {
            format!("{}h window", s / 3_600)
        }
        _ => fallback.to_string(),
    }
}

fn parse_window(window: &Value, fallback_label: &str) -> Option<QuotaWindow> {
    if !window.is_object() {
        return None;
    }
    let used_raw = as_amount(window.get("used_percent")?)?;
    if !used_raw.is_finite() {
        return None;
    }
    let used = clamp_percent(used_raw)?;
    let remaining = clamp_percent(100.0 - used)?;

    Some(QuotaWindow {
        label: label_for_window(window, fallback_label),
        unit: Unit::Percent,
        remaining: Some(remaining),
        limit_total: Some(100.0),
        used: Some(used),
        reset_at: format_reset_at(window),
    })
}

/// Extracts all rate-limit windows from a raw `wham/usage` payload.
pub fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    let Some(rate_limit) = raw.get("rate_limit").filter(|v| v.is_object()) else {
        return Vec::new();
    };

    let mut windows = Vec::new();
    if let Some(primary) = rate_limit
        .get("primary_window")
        .and_then(|w| parse_window(w, "Primary"))
    {
        windows.push(primary);
    }
    if let Some(secondary) = rate_limit
        .get("secondary_window")
        .and_then(|w| parse_window(w, "Secondary"))
    {
        windows.push(secondary);
    }
    windows
}

/// Builds a sanitized copy of the raw payload (removing PII fields like
/// `email`, `user_id`, and `account_id`) and attaches `llm_stats_*` metadata.
fn build_raw_json(payload: &Value, limit_reached: bool) -> Value {
    let mut map = match payload.as_object() {
        Some(obj) => obj.clone(),
        None => Map::new(),
    };
    map.remove("email");
    map.remove("user_id");
    map.remove("account_id");

    map.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    if let Some(plan_type) = payload
        .get("plan_type")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        map.insert(PLAN_KEY.to_string(), Value::String(plan_type.to_string()));
    }
    if limit_reached {
        map.insert(LIMIT_REACHED_KEY.to_string(), Value::Bool(true));
    }
    Value::Object(map)
}

fn parse_credits_balance(payload: &Value) -> Option<f64> {
    let credits = payload.get("credits")?.as_object()?;
    let has_credits = credits
        .get("has_credits")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !has_credits {
        return None;
    }
    let balance = as_amount(credits.get("balance")?)?;
    if balance.is_finite() && balance >= 0.0 {
        Some(balance)
    } else {
        None
    }
}

pub fn normalize(payload: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let windows = quota_windows(payload);
    let primary = windows
        .iter()
        .min_by(|a, b| {
            let ra = a.remaining.unwrap_or(f64::INFINITY);
            let rb = b.remaining.unwrap_or(f64::INFINITY);
            ra.total_cmp(&rb)
        })
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "OpenAI Codex payload missing rate_limit windows".to_string(),
            )
        })?;

    let rate_limit = payload.get("rate_limit");
    let limit_reached = rate_limit
        .and_then(|rl| rl.get("limit_reached"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || rate_limit
            .and_then(|rl| rl.get("allowed"))
            .and_then(Value::as_bool)
            == Some(false);

    let secondary_balance = parse_credits_balance(payload);
    let secondary_label = secondary_balance.map(|_| "credits".to_string());

    Ok(NormalizedSnapshot {
        unit: Unit::Percent,
        remaining: primary.remaining,
        limit_total: Some(100.0),
        used: primary.used,
        reset_at: primary.reset_at.clone(),
        secondary_balance,
        secondary_label,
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
        raw_json: build_raw_json(payload, limit_reached),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const LIVE_FREE_FIXTURE: &str = include_str!("../../tests/fixtures/openai_codex_usage.json");

    #[test]
    fn normalizes_live_free_plan_fixture() {
        let payload: Value = serde_json::from_str(LIVE_FREE_FIXTURE).expect("valid fixture");
        let snapshot = normalize(&payload).expect("normalize live fixture");

        assert_eq!(snapshot.unit, Unit::Percent);
        assert_eq!(snapshot.used, Some(1.0));
        assert_eq!(snapshot.remaining, Some(99.0));
        assert_eq!(snapshot.limit_total, Some(100.0));
        assert_eq!(snapshot.reset_at.as_deref(), Some("2027-01-30T09:07:31Z"));
        assert_eq!(snapshot.secondary_balance, None);
        assert_eq!(snapshot.secondary_label, None);
        assert_eq!(
            snapshot.raw_json[PRODUCT_KEY].as_str(),
            Some("openai_codex")
        );
        assert_eq!(snapshot.raw_json[PLAN_KEY].as_str(), Some("free"));
        // PII fields must be stripped from stored raw_json.
        assert!(snapshot.raw_json.get("email").is_none());
        assert!(snapshot.raw_json.get("user_id").is_none());
        assert!(snapshot.raw_json.get("account_id").is_none());

        let windows = quota_windows(&snapshot.raw_json);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Monthly");
        assert_eq!(windows[0].remaining, Some(99.0));
        assert_eq!(windows[0].used, Some(1.0));
        assert_eq!(windows[0].reset_at.as_deref(), Some("2027-01-30T09:07:31Z"));
    }

    #[test]
    fn normalizes_paid_dual_window_picks_tightest() {
        let payload = json!({
            "plan_type": "plus",
            "rate_limit": {
                "allowed": true,
                "limit_reached": false,
                "primary_window": {
                    "used_percent": 15.5,
                    "limit_window_seconds": 18000,
                    "reset_after_seconds": 14200,
                    "reset_at": 1784530149
                },
                "secondary_window": {
                    "used_percent": 42.0,
                    "limit_window_seconds": 604800,
                    "reset_after_seconds": 310500,
                    "reset_at": 1784840000
                }
            },
            "credits": {
                "has_credits": true,
                "unlimited": false,
                "balance": "12.50"
            }
        });

        let snapshot = normalize(&payload).expect("normalize plus plan");
        assert_eq!(snapshot.unit, Unit::Percent);
        // Tightest window is Weekly (58% remaining vs 84.5% remaining).
        assert_eq!(snapshot.remaining, Some(58.0));
        assert_eq!(snapshot.used, Some(42.0));
        assert_eq!(snapshot.secondary_balance, Some(12.5));
        assert_eq!(snapshot.secondary_label.as_deref(), Some("credits"));
        assert_eq!(snapshot.raw_json[PLAN_KEY].as_str(), Some("plus"));

        let windows = quota_windows(&snapshot.raw_json);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].label, "Session (5h)");
        assert_eq!(windows[0].remaining, Some(84.5));
        assert_eq!(windows[1].label, "Weekly");
        assert_eq!(windows[1].remaining, Some(58.0));
    }

    #[test]
    fn flags_limit_reached_in_raw_json() {
        let payload = json!({
            "plan_type": "pro",
            "rate_limit": {
                "allowed": false,
                "limit_reached": true,
                "primary_window": {
                    "used_percent": 100,
                    "limit_window_seconds": 18000,
                    "reset_at": 1784530149
                },
                "secondary_window": null
            }
        });

        let snapshot = normalize(&payload).expect("normalize exhausted");
        assert_eq!(snapshot.remaining, Some(0.0));
        assert_eq!(snapshot.raw_json[LIMIT_REACHED_KEY].as_bool(), Some(true));
    }

    #[test]
    fn rejects_payload_without_rate_limit_windows() {
        let payload = json!({
            "plan_type": "free",
            "rate_limit": {
                "allowed": true,
                "limit_reached": false,
                "primary_window": null,
                "secondary_window": null
            }
        });

        let err = normalize(&payload).expect_err("missing windows must error");
        assert!(matches!(err, ProviderError::InvalidResponse(_)));
    }

    #[test]
    fn parses_auth_json_nested_and_flat() {
        let nested = r#"{
            "auth_mode": "chatgpt",
            "tokens": {
                "access_token": "tok-nested",
                "account_id": "acc-123"
            }
        }"#;
        let auth = parse_auth_json(nested).expect("nested auth.json");
        assert_eq!(auth.access_token, "tok-nested");
        assert_eq!(auth.account_id.as_deref(), Some("acc-123"));

        let flat = r#"{"access_token": "tok-flat"}"#;
        let auth_flat = parse_auth_json(flat).expect("flat auth.json");
        assert_eq!(auth_flat.access_token, "tok-flat");
        assert_eq!(auth_flat.account_id, None);
    }

    #[test]
    fn rejects_relative_or_traversal_home_paths() {
        assert!(matches!(
            validate_home("relative/path"),
            Err(ProviderError::Config(_))
        ));
        assert!(matches!(
            validate_home("/tmp/../etc"),
            Err(ProviderError::Config(_))
        ));
        assert!(validate_home("/Users/alice").is_ok());
    }

    #[tokio::test]
    async fn resolves_secret_json_and_config_override() {
        let secret = r#"{"tokens":{"access_token":"tok-1","account_id":"acc-1"}}"#;
        let cfg = json!({"account_id": "acc-override"});
        let auth = resolve_auth(secret, &cfg).await.expect("resolve");
        assert_eq!(auth.access_token, "tok-1");
        assert_eq!(auth.account_id.as_deref(), Some("acc-override"));
    }

    #[tokio::test]
    async fn resolves_local_auth_json_from_custom_home() {
        let dir = std::env::temp_dir().join(format!("llm_stats_codex_test_{}", std::process::id()));
        let codex_dir = dir.join(".codex");
        tokio::fs::create_dir_all(&codex_dir)
            .await
            .expect("create temp codex dir");
        let auth_file = codex_dir.join("auth.json");
        tokio::fs::write(
            &auth_file,
            r#"{"auth_mode":"chatgpt","tokens":{"access_token":"tok-disk","account_id":"acc-disk"}}"#,
        )
        .await
        .expect("write auth.json");

        let cfg = json!({ "home": dir.to_str().expect("utf8 path") });
        let auth = resolve_auth("local", &cfg)
            .await
            .expect("resolve from disk");
        assert_eq!(auth.access_token, "tok-disk");
        assert_eq!(auth.account_id.as_deref(), Some("acc-disk"));

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[tokio::test]
    async fn fetch_maps_401_to_reauth_required() {
        use axum::{http::StatusCode, routing::get, Router};

        let app = Router::new().route(
            USAGE_PATH,
            get(|| async {
                (
                    StatusCode::UNAUTHORIZED,
                    r#"{"error":{"message":"expired","code":"unauthorized_unknown"}}"#,
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let auth = ResolvedAuth {
            access_token: "expired-tok".to_string(),
            account_id: Some("acc-1".to_string()),
        };
        let err = fetch_with_base(&client, &format!("http://{addr}"), &auth)
            .await
            .expect_err("401 must fail");
        assert!(matches!(err, ProviderError::ReauthRequired(_)));

        server.abort();
    }

    #[tokio::test]
    async fn fetch_sends_headers_and_parses_live_fixture() {
        use axum::{http::HeaderMap, routing::get, Router};

        let app = Router::new().route(
            USAGE_PATH,
            get(|headers: HeaderMap| async move {
                assert_eq!(
                    headers
                        .get(reqwest::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok()),
                    Some("Bearer test-token")
                );
                assert_eq!(
                    headers.get(ACCOUNT_ID_HEADER).and_then(|v| v.to_str().ok()),
                    Some("acc-uuid")
                );
                LIVE_FREE_FIXTURE
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let auth = ResolvedAuth {
            access_token: "test-token".to_string(),
            account_id: Some("acc-uuid".to_string()),
        };
        let snapshot = fetch_with_base(&client, &format!("http://{addr}"), &auth)
            .await
            .expect("fetch ok");
        assert_eq!(snapshot.remaining, Some(99.0));
        assert_eq!(snapshot.unit, Unit::Percent);

        server.abort();
    }
}
