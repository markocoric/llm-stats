//! Provider adapters and the unified snapshot model.
//!
//! Each adapter converts a provider-specific payload into [`NormalizedSnapshot`].
//! Adapters never touch the database and never log secrets.

pub mod deepseek;
pub mod ollama;
pub mod qwen;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Supported provider families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Ollama,
    DeepSeek,
    QwenTokenPlan,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::DeepSeek => "deepseek",
            Self::QwenTokenPlan => "qwen_token_plan",
        }
    }

    /// Unit used for error snapshots when no provider payload is available.
    pub fn default_unit(self) -> Unit {
        match self {
            Self::Ollama | Self::DeepSeek => Unit::Usd,
            Self::QwenTokenPlan => Unit::Percent,
        }
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProviderKind {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ollama" => Ok(Self::Ollama),
            "deepseek" => Ok(Self::DeepSeek),
            "qwen_token_plan" | "qwen" => Ok(Self::QwenTokenPlan),
            other => Err(format!("unsupported provider {other:?}")),
        }
    }
}

/// Normalized primary unit of a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    #[serde(rename = "USD")]
    Usd,
    #[serde(rename = "CNY")]
    Cny,
    #[serde(rename = "CREDITS")]
    Credits,
    #[serde(rename = "TOKENS")]
    Tokens,
    #[serde(rename = "PERCENT")]
    Percent,
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usd => "USD",
            Self::Cny => "CNY",
            Self::Credits => "CREDITS",
            Self::Tokens => "TOKENS",
            Self::Percent => "PERCENT",
        }
    }
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Provider failures. Messages are safe to surface in the dashboard.
#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("provider request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("provider command failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("provider rejected credentials (check the API key)")]
    Unauthorized,
    #[error("provider rate limited the request (HTTP 429)")]
    RateLimited,
    #[error("provider returned HTTP {status}: {body}")]
    HttpStatus { status: u16, body: String },
    #[error("invalid provider response: {0}")]
    InvalidResponse(String),
    #[error("re-auth required: {0}")]
    ReauthRequired(String),
    #[error("provider unavailable: {0}")]
    Unavailable(String),
    #[error("qwen cli failed: {0}")]
    Cli(String),
    #[error("invalid account configuration: {0}")]
    Config(String),
}

/// Provider-independent reading persisted in `snapshots`.
#[derive(Debug, Clone)]
pub struct NormalizedSnapshot {
    pub unit: Unit,
    pub remaining: Option<f64>,
    pub limit_total: Option<f64>,
    pub used: Option<f64>,
    pub secondary_balance: Option<f64>,
    pub secondary_label: Option<String>,
    pub reset_at: Option<String>,
    pub usage_24h_usd: Option<f64>,
    pub usage_24h_tokens: Option<i64>,
    pub raw_json: Value,
}

/// An additional quota window reported by a provider.
///
/// The primary metric lives on the snapshot itself; this list exposes the
/// remaining windows (for example Ollama's legacy session *and* weekly limits).
#[derive(Debug, Clone, Serialize)]
pub struct QuotaWindow {
    pub label: String,
    pub unit: Unit,
    pub remaining: Option<f64>,
    pub limit_total: Option<f64>,
    pub used: Option<f64>,
    pub reset_at: Option<String>,
}

/// Extracts every quota window from a stored raw provider payload.
///
/// Failures are intentionally non-fatal: the primary snapshot remains usable
/// even if the raw payload cannot be re-parsed for extra windows.
pub fn quota_windows(kind: ProviderKind, raw_json: &str) -> Vec<QuotaWindow> {
    let value: Value = match serde_json::from_str(raw_json) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };

    match kind {
        ProviderKind::Ollama => ollama::quota_windows(&value),
        ProviderKind::QwenTokenPlan => qwen::quota_windows(&value),
        ProviderKind::DeepSeek => Vec::new(),
    }
}

/// Fetches and normalizes one account.
pub async fn fetch(
    client: &reqwest::Client,
    kind: ProviderKind,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    match kind {
        ProviderKind::Ollama => ollama::fetch(client, secret).await,
        ProviderKind::DeepSeek => deepseek::fetch(client, secret).await,
        ProviderKind::QwenTokenPlan => qwen::fetch(config).await,
    }
}

/// Shared JSON GET helper with explicit status classification.
pub(crate) async fn get_json(
    client: &reqwest::Client,
    url: &str,
    secret: &str,
) -> Result<Value, ProviderError> {
    let response = client
        .get(url)
        .bearer_auth(secret)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await?;

    let status = response.status();
    let body = response.text().await?;

    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(ProviderError::Unauthorized);
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(ProviderError::RateLimited);
    }
    if !status.is_success() {
        return Err(ProviderError::HttpStatus {
            status: status.as_u16(),
            body: sanitize_error_text(&body, 300),
        });
    }

    serde_json::from_str(&body).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "{error} while parsing {}",
            sanitize_error_text(&body, 200)
        ))
    })
}

/// Truncates by characters (never bytes) so multi-byte input cannot panic.
pub(crate) fn truncate_chars(raw: &str, max_chars: usize) -> String {
    if raw.chars().count() <= max_chars {
        raw.to_string()
    } else {
        raw.chars().take(max_chars).collect::<String>() + "…"
    }
}

/// Prepares provider error text for storage, logs and API output: truncates
/// and redacts long alphanumeric runs (API keys, tokens, long numeric IDs)
/// so a hostile or misconfigured provider cannot leak secrets through error
/// messages.
pub(crate) fn sanitize_error_text(raw: &str, max_chars: usize) -> String {
    let truncated = truncate_chars(raw, max_chars);
    let mut out = String::with_capacity(truncated.len());
    let mut run = String::new();
    for ch in truncated.chars() {
        if ch.is_ascii_alphanumeric() {
            run.push(ch);
        } else {
            flush_alnum_run(&mut run, &mut out);
            out.push(ch);
        }
    }
    flush_alnum_run(&mut run, &mut out);
    out
}

/// Appends an alphanumeric run, redacting it when it is long enough to be a
/// credential or identifier rather than a word.
fn flush_alnum_run(run: &mut String, out: &mut String) {
    if run.len() >= 16 {
        out.push_str("[REDACTED]");
    } else {
        out.push_str(run);
    }
    run.clear();
}

/// Clamps a 0..=100 percentage, rejecting NaN/infinity.
pub(crate) fn clamp_percent(value: f64) -> Option<f64> {
    if value.is_finite() {
        Some(value.clamp(0.0, 100.0))
    } else {
        None
    }
}

/// Clamps a 0.0..=1.0 ratio and converts it to a 0..=100 used percentage.
pub(crate) fn ratio_to_percent(value: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    let clamped = value.clamp(0.0, 1.0);
    safe_mul(clamped, 100.0)
}

/// Computes `limit - remaining`, clamped to a sane range.
pub(crate) fn used_from_limit(limit: f64, remaining: f64) -> Option<f64> {
    if !limit.is_finite() || !remaining.is_finite() {
        return None;
    }
    let used = safe_sub(limit, remaining)?;
    Some(used.clamp(0.0, limit.max(0.0)))
}

/// Finite-guarded float addition for balances and totals.
pub(crate) fn safe_add(left: f64, right: f64) -> Option<f64> {
    let value = left + right;
    if value.is_finite() {
        Some(value)
    } else {
        None
    }
}

/// Finite-guarded float subtraction for balances and quotas.
pub(crate) fn safe_sub(left: f64, right: f64) -> Option<f64> {
    let value = left - right;
    if value.is_finite() {
        Some(value)
    } else {
        None
    }
}

/// Finite-guarded float multiplication for percentage conversion.
pub(crate) fn safe_mul(left: f64, right: f64) -> Option<f64> {
    let value = left * right;
    if value.is_finite() {
        Some(value)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_kind_round_trips() {
        for kind in [
            ProviderKind::Ollama,
            ProviderKind::DeepSeek,
            ProviderKind::QwenTokenPlan,
        ] {
            assert_eq!(ProviderKind::from_str(kind.as_str()), Ok(kind));
        }
        assert!(ProviderKind::from_str("unknown").is_err());
    }

    #[test]
    fn truncation_is_unicode_safe() {
        let raw = "ćčšđžćčšđž";
        let truncated = truncate_chars(raw, 3);
        assert_eq!(truncated, "ćčš…");
    }

    #[test]
    fn sanitizes_credentials_in_error_text() {
        let raw = "invalid key sk-abcdef0123456789abcdef for account 12345678901234567890";
        let sanitized = sanitize_error_text(raw, 300);
        assert!(sanitized.contains("invalid key"));
        assert!(sanitized.contains("[REDACTED]"));
        assert!(!sanitized.contains("abcdef0123456789abcdef"));
        assert!(!sanitized.contains("12345678901234567890"));
    }

    #[test]
    fn sanitization_keeps_short_words_and_is_unicode_safe() {
        let raw = "provider ćčš failed: quota exceeded";
        assert_eq!(sanitize_error_text(raw, 300), raw);
        assert!(sanitize_error_text("ćčšđž", 2).ends_with('…'));
    }

    #[test]
    fn percent_helpers_reject_non_finite_values() {
        assert_eq!(clamp_percent(f64::NAN), None);
        assert_eq!(ratio_to_percent(f64::INFINITY), None);
        assert_eq!(used_from_limit(10.0, f64::NAN), None);
    }

    #[test]
    fn used_is_clamped_when_remaining_exceeds_limit() {
        assert_eq!(used_from_limit(100.0, 120.0), Some(0.0));
        assert_eq!(used_from_limit(100.0, 40.0), Some(60.0));
    }
}
