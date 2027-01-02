//! Provider adapters and the unified snapshot model.
//!
//! Each adapter converts a provider-specific payload into [`NormalizedSnapshot`].
//! Adapters never touch the database and never log secrets.

pub mod anthropic;
pub mod antigravity;
pub mod deepseek;
pub mod kimi;
pub mod kimi_coding;
pub mod mimo;
pub mod minimax;
pub mod mistral;
pub mod ollama;
pub mod openai;
pub mod openai_codex;
pub mod opencode_go;
pub mod openrouter;
pub mod qwen;
pub mod siliconflow;
pub mod xai;
pub mod zai;

use std::fmt;
use std::str::FromStr;

use reqwest::header::HeaderMap;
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
    Kimi,
    KimiCoding,
    MiMo,
    MiniMax,
    Mistral,
    Zai,
    #[serde(rename = "opencode_go")]
    OpenCodeGo,
    #[serde(rename = "openai_codex")]
    OpenAiCodex,
    #[serde(rename = "openrouter")]
    OpenRouter,
    #[serde(rename = "openai")]
    OpenAi,
    #[serde(rename = "antigravity")]
    Antigravity,
    #[serde(rename = "siliconflow")]
    SiliconFlow,
    #[serde(rename = "xai")]
    Xai,
    #[serde(rename = "anthropic")]
    Anthropic,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::DeepSeek => "deepseek",
            Self::QwenTokenPlan => "qwen_token_plan",
            Self::Kimi => "kimi",
            Self::KimiCoding => "kimi_coding",
            Self::MiMo => "mimo",
            Self::MiniMax => "minimax",
            Self::Mistral => "mistral",
            Self::Zai => "zai",
            Self::OpenCodeGo => "opencode_go",
            Self::OpenAiCodex => "openai_codex",
            Self::OpenRouter => "openrouter",
            Self::OpenAi => "openai",
            Self::Antigravity => "antigravity",
            Self::SiliconFlow => "siliconflow",
            Self::Xai => "xai",
            Self::Anthropic => "anthropic",
        }
    }

    /// Unit used for error snapshots when no provider payload is available.
    ///
    /// Subscription providers whose normal unit depends on the plan (Ollama
    /// legacy, MiniMax Token Plan) report `PERCENT` once a real snapshot exists;
    /// this is only the placeholder for error rows.
    pub fn default_unit(self) -> Unit {
        match self {
            Self::Ollama
            | Self::DeepSeek
            | Self::Kimi
            | Self::MiniMax
            | Self::Mistral
            | Self::OpenRouter
            | Self::OpenAi
            | Self::SiliconFlow
            | Self::Xai
            | Self::Anthropic => Unit::Usd,
            Self::MiMo => Unit::Cny,
            Self::QwenTokenPlan => Unit::Percent,
            Self::Zai => Unit::Tokens,
            Self::OpenCodeGo => Unit::Percent,
            Self::OpenAiCodex => Unit::Percent,
            Self::KimiCoding => Unit::Percent,
            Self::Antigravity => Unit::Percent,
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
            "kimi" | "moonshot" => Ok(Self::Kimi),
            "kimi_coding" | "kimi-coding" | "kimi_for_coding" | "kimicoding" | "kimi_code" => {
                Ok(Self::KimiCoding)
            }
            "mimo" | "xiaomi_mimo" => Ok(Self::MiMo),
            "minimax" => Ok(Self::MiniMax),
            "mistral" | "mistral_ai" => Ok(Self::Mistral),
            "zai" | "z_ai" | "zhipu" | "glm" | "bigmodel" | "zai_coding_plan" => Ok(Self::Zai),
            "opencode_go" | "opencode-go" | "opencode" | "zen_go" | "opencodego" => {
                Ok(Self::OpenCodeGo)
            }
            "openai_codex" | "openai-codex" | "codex" | "chatgpt" => Ok(Self::OpenAiCodex),
            "openrouter" | "open_router" | "open-router" => Ok(Self::OpenRouter),
            "openai" | "openai_api" | "openai-api" | "openai_platform" => Ok(Self::OpenAi),
            "antigravity" | "google_antigravity" | "google-antigravity" | "agy" => {
                Ok(Self::Antigravity)
            }
            "siliconflow" | "silicon_flow" | "silicon-flow" => Ok(Self::SiliconFlow),
            "xai" | "x_ai" | "x-ai" | "grok" => Ok(Self::Xai),
            "anthropic" | "claude" => Ok(Self::Anthropic),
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
    #[error("provider quota exhausted (plan limit reached)")]
    QuotaExhausted,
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
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub rate_limit_remaining: Option<i64>,
    pub rate_limit_limit: Option<i64>,
    pub rate_limit_reset: Option<i64>,
    pub rate_limit_remaining_requests: Option<i64>,
    pub rate_limit_limit_requests: Option<i64>,
    pub rate_limit_remaining_tokens: Option<i64>,
    pub rate_limit_limit_tokens: Option<i64>,
    pub raw_json: Value,
}

/// Rate limit state reported through `x-ratelimit-*` response headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitInfo {
    pub remaining: Option<i64>,
    pub limit: Option<i64>,
    /// Epoch seconds when the request window resets.
    pub reset: Option<i64>,
    pub remaining_tokens: Option<i64>,
    pub limit_tokens: Option<i64>,
    /// Epoch seconds when the token window resets.
    pub reset_tokens: Option<i64>,
}

/// Parses the request (RPM) and token (TPM) rate limit headers sent by providers.
///
/// A window is only reported when its `remaining` and `limit` headers are both
/// present, so a partial header set never yields misleading numbers. Returns
/// `None` when neither window is available.
pub fn parse_rate_limit_headers(headers: &HeaderMap) -> Option<RateLimitInfo> {
    let remaining_requests = header_i64(headers, "x-ratelimit-remaining-requests");
    let limit_requests = header_i64(headers, "x-ratelimit-limit-requests");
    let reset_requests = header_i64(headers, "x-ratelimit-reset-requests");
    let remaining_tokens = header_i64(headers, "x-ratelimit-remaining-tokens");
    let limit_tokens = header_i64(headers, "x-ratelimit-limit-tokens");
    let reset_tokens = header_i64(headers, "x-ratelimit-reset-tokens");

    let has_requests = remaining_requests.is_some() && limit_requests.is_some();
    let has_tokens = remaining_tokens.is_some() && limit_tokens.is_some();
    if !has_requests && !has_tokens {
        return None;
    }

    Some(RateLimitInfo {
        remaining: if has_requests { remaining_requests } else { None },
        limit: if has_requests { limit_requests } else { None },
        reset: if has_requests { reset_requests } else { None },
        remaining_tokens: if has_tokens { remaining_tokens } else { None },
        limit_tokens: if has_tokens { limit_tokens } else { None },
        reset_tokens: if has_tokens { reset_tokens } else { None },
    })
}

/// Copies parsed rate limit headers onto a snapshot, preserving the legacy
/// request-only columns for backward compatibility.
pub(crate) fn apply_rate_limit(snapshot: &mut NormalizedSnapshot, info: Option<RateLimitInfo>) {
    let Some(info) = info else {
        return;
    };
    snapshot.rate_limit_remaining = info.remaining;
    snapshot.rate_limit_limit = info.limit;
    snapshot.rate_limit_reset = info.reset;
    snapshot.rate_limit_remaining_requests = info.remaining;
    snapshot.rate_limit_limit_requests = info.limit;
    snapshot.rate_limit_remaining_tokens = info.remaining_tokens;
    snapshot.rate_limit_limit_tokens = info.limit_tokens;
}

fn header_i64(headers: &HeaderMap, name: &str) -> Option<i64> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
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

/// One independently tracked quota balance used for per-quota daily usage.
///
/// Providers that expose more than one independent quota (for example Mistral's
/// `api_budget` + `vibe_budget` or Ollama legacy `session` + `weekly`) return
/// each one here with a stable machine-readable `quota_type`.
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaBalance {
    pub quota_type: String,
    pub quota_label: String,
    pub remaining: Option<f64>,
}

/// Provider-reported consumption for a single model or tool.
///
/// This is derived from the stored raw payload at read time, so providers that
/// do not expose per-model data simply return an empty list.
#[derive(Debug, Clone, Serialize)]
pub struct ModelUsage {
    pub model_name: String,
    pub usage: f64,
    pub unit: Unit,
}

/// Extracts per-model (or per-tool) usage from a stored raw provider payload.
///
/// Failures are intentionally non-fatal: an unusable payload yields no
/// breakdown instead of failing the whole summary.
pub fn model_usage(kind: ProviderKind, raw_json: &str) -> Vec<ModelUsage> {
    let value: Value = match serde_json::from_str(raw_json) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };

    match kind {
        // `model_remains[]` has one entry per rate-limited model.
        ProviderKind::MiniMax => minimax::model_usage(&value),
        // Z.ai's `usageDetails[]` reports per-MCP-tool consumption.
        ProviderKind::Zai => zai::model_usage(&value),
        // OpenAI Costs API aggregates per-line-item USD spend.
        ProviderKind::OpenAi => openai::model_usage(&value),
        // Anthropic Cost Report aggregates per-model USD spend.
        ProviderKind::Anthropic => anthropic::model_usage(&value),
        _ => Vec::new(),
    }
}

/// Reads a non-negative integer token count from a JSON value.
///
/// Providers mix numeric and string-encoded counts, so both are accepted and
/// floats are only used when they are non-negative whole numbers.
fn token_count(value: &Value) -> Option<i64> {
    let count = match value {
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|candidate| candidate.is_finite() && *candidate >= 0.0)
                .and_then(|candidate| {
                    let rounded = candidate.trunc();
                    (rounded <= i64::MAX as f64).then_some(rounded as i64)
                })
        })?,
        Value::String(text) => text.trim().parse::<i64>().ok()?,
        _ => return None,
    };
    (count >= 0).then_some(count)
}

fn first_token_count(object: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter()
        .find_map(|key| object.get(*key).and_then(token_count))
}

/// Extracts the input/output token split from a JSON object.
///
/// Explicit totals win (`input_tokens`, `prompt_tokens`, `output_tokens`,
/// `completion_tokens`). Anthropic-style usage rows expose only the input
/// components, so those are summed when no total is present.
pub fn extract_token_split(value: &Value) -> (Option<i64>, Option<i64>) {
    let input = first_token_count(
        value,
        &[
            "input_tokens",
            "prompt_tokens",
            "inputTokens",
            "promptTokens",
        ],
    )
    .or_else(|| {
        let mut found = false;
        let mut total = 0i64;
        for key in [
            "uncached_input_tokens",
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
        ] {
            if let Some(part) = value.get(key).and_then(token_count) {
                found = true;
                total = total.saturating_add(part);
            }
        }
        found.then_some(total)
    });

    let output = first_token_count(
        value,
        &[
            "output_tokens",
            "completion_tokens",
            "outputTokens",
            "completionTokens",
        ],
    );

    (input, output)
}

/// Extracts the token split from a stored raw provider payload.
///
/// Checks the provider-specific wrapper first (Ollama's `usage.totals`, the
/// `llm_stats_usage` block written by the cost-report adapters), then generic
/// `usage` / top-level shapes. Returns `(None, None)` when no split exists.
pub fn token_split(raw: &Value) -> (Option<i64>, Option<i64>) {
    let candidates = [
        raw.get("llm_stats_usage"),
        raw.pointer("/usage/totals"),
        raw.pointer("/totals"),
        raw.get("usage"),
        raw.pointer("/data"),
    ];
    for candidate in candidates.into_iter().flatten() {
        if candidate.is_object() {
            let split = extract_token_split(candidate);
            if split.0.is_some() || split.1.is_some() {
                return split;
            }
        }
    }
    if raw.is_object() {
        return extract_token_split(raw);
    }
    (None, None)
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
        // Only the Token Plan surface has windows; the balance payload has none.
        ProviderKind::MiniMax => minimax::quota_windows(&value),
        ProviderKind::Mistral => mistral::quota_windows(&value),
        ProviderKind::Zai => zai::quota_windows(&value),
        ProviderKind::OpenCodeGo => opencode_go::quota_windows(&value),
        ProviderKind::OpenAiCodex => openai_codex::quota_windows(&value),
        ProviderKind::OpenRouter => openrouter::quota_windows(&value),
        ProviderKind::KimiCoding => kimi_coding::quota_windows(&value),
        ProviderKind::Antigravity => antigravity::quota_windows(&value),
        // Only the Token Plan surface has windows; PAYG balance has none.
        ProviderKind::MiMo => mimo::quota_windows(&value),
        // Prepaid balances / spend-only: no reset windows.
        ProviderKind::DeepSeek
        | ProviderKind::Kimi
        | ProviderKind::OpenAi
        | ProviderKind::SiliconFlow
        | ProviderKind::Xai
        | ProviderKind::Anthropic => Vec::new(),
    }
}

/// Extracts independently tracked quota balances from a stored provider payload.
///
/// An empty list means the provider is fully described by its primary metric.
/// Adding a provider with multiple quotas only requires a new match arm here.
pub fn quota_balances(kind: ProviderKind, raw_json: &str) -> Vec<QuotaBalance> {
    let value: Value = match serde_json::from_str(raw_json) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };

    match kind {
        ProviderKind::Mistral => mistral::quota_balances(&value),
        ProviderKind::Ollama => ollama::quota_balances(&value),
        _ => Vec::new(),
    }
}

/// Human-readable label for a stored quota type.
pub fn quota_label(quota_type: &str) -> String {
    match quota_type {
        "primary" => "Primary".to_string(),
        "api_budget" => "API Budget".to_string(),
        "vibe_budget" => "Vibe Budget".to_string(),
        "session" => "Session".to_string(),
        "weekly" => "Weekly".to_string(),
        other => other
            .split(['_', '-'])
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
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
        ProviderKind::Kimi => kimi::fetch(client, secret, config).await,
        ProviderKind::KimiCoding => kimi_coding::fetch(client, secret, config).await,
        ProviderKind::MiMo => mimo::fetch(client, secret, config).await,
        ProviderKind::MiniMax => minimax::fetch(client, secret, config).await,
        ProviderKind::Mistral => mistral::fetch(client, secret, config).await,
        ProviderKind::Zai => zai::fetch(client, secret, config).await,
        ProviderKind::OpenCodeGo => opencode_go::fetch(client, secret, config).await,
        ProviderKind::OpenAiCodex => openai_codex::fetch(client, secret, config).await,
        ProviderKind::OpenRouter => openrouter::fetch(client, secret, config).await,
        ProviderKind::OpenAi => openai::fetch(client, secret, config).await,
        ProviderKind::Antigravity => antigravity::fetch(config).await,
        ProviderKind::SiliconFlow => siliconflow::fetch(client, secret, config).await,
        ProviderKind::Xai => xai::fetch(client, secret, config).await,
        ProviderKind::Anthropic => anthropic::fetch(client, secret, config).await,
        ProviderKind::QwenTokenPlan => qwen::fetch(config).await,
    }
}

/// Shared JSON GET helper with explicit status classification.
pub(crate) async fn get_json(
    client: &reqwest::Client,
    url: &str,
    secret: &str,
) -> Result<Value, ProviderError> {
    get_json_with(client, url, |request| request.bearer_auth(secret)).await
}

/// Same as [`get_json`], but also returns the rate limit headers when present.
pub(crate) async fn get_json_meta(
    client: &reqwest::Client,
    url: &str,
    secret: &str,
) -> Result<(Value, Option<RateLimitInfo>), ProviderError> {
    request_json_meta(client, url, |request| request.bearer_auth(secret), true).await
}

/// Same as [`get_json`], but keeps HTTP 403 as `HttpStatus` instead of
/// collapsing it into `Unauthorized`, so an adapter can attach a
/// provider-specific permission hint.
pub(crate) async fn get_json_keep_forbidden(
    client: &reqwest::Client,
    url: &str,
    secret: &str,
) -> Result<Value, ProviderError> {
    request_json(client, url, |request| request.bearer_auth(secret), false).await
}

/// Same as [`get_json`], but the caller supplies the authorization header
/// because some providers document a non-`Bearer` scheme.
pub(crate) async fn get_json_with(
    client: &reqwest::Client,
    url: &str,
    authorize: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
) -> Result<Value, ProviderError> {
    request_json(client, url, authorize, true).await
}

/// Bearer-authenticated GET that also returns rate limit headers when present,
/// keeping HTTP 403 as `HttpStatus`.
pub(crate) async fn get_json_keep_forbidden_meta(
    client: &reqwest::Client,
    url: &str,
    secret: &str,
) -> Result<(Value, Option<RateLimitInfo>), ProviderError> {
    request_json_meta(client, url, |request| request.bearer_auth(secret), false).await
}

async fn request_json(
    client: &reqwest::Client,
    url: &str,
    authorize: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    forbidden_is_unauthorized: bool,
) -> Result<Value, ProviderError> {
    request_json_meta(client, url, authorize, forbidden_is_unauthorized)
        .await
        .map(|(value, _)| value)
}

async fn request_json_meta(
    client: &reqwest::Client,
    url: &str,
    authorize: impl Fn(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    forbidden_is_unauthorized: bool,
) -> Result<(Value, Option<RateLimitInfo>), ProviderError> {
    let response = authorize(client.get(url))
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await?;

    let status = response.status();
    let rate_limit = parse_rate_limit_headers(response.headers());
    let body = response.text().await?;

    if status == reqwest::StatusCode::UNAUTHORIZED
        || (forbidden_is_unauthorized && status == reqwest::StatusCode::FORBIDDEN)
    {
        return Err(ProviderError::Unauthorized);
    }
    if status == reqwest::StatusCode::PAYMENT_REQUIRED {
        return Err(ProviderError::QuotaExhausted);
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

    let value = serde_json::from_str(&body).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "{error} while parsing {}",
            sanitize_error_text(&body, 200)
        ))
    })?;
    Ok((value, rate_limit))
}

/// Truncates by characters (never bytes) so multi-byte input cannot panic.
pub(crate) fn truncate_chars(raw: &str, max_chars: usize) -> String {
    if raw.chars().count() <= max_chars {
        raw.to_string()
    } else {
        raw.chars().take(max_chars).collect::<String>() + "…"
    }
}

/// Prepares provider error text for storage, logs and API output.
///
/// Three deliberately narrow redactions are applied, in this order:
///
/// 1. The username segment of a home path (`/Users/alice/...`,
///    `/home/alice/...`, `C:\Users\alice\...`) becomes `[REDACTED]`, because a
///    CLI often echoes the full path of the file it failed to read. The prefix
///    and the rest of the path are kept, so the message stays diagnosable.
/// 2. Network addresses (IPv4, IPv6 and hardware/MAC addresses) become
///    `[REDACTED]`, because a failing provider or CLI can echo the host's own
///    addresses. A `host:port` suffix is redacted together with the host.
/// 3. Credential-shaped alphanumeric runs (API keys, tokens, long numeric IDs)
///    become `[REDACTED]`, so a hostile or misconfigured provider cannot leak a
///    secret through an error message.
///
/// Home paths are handled before addresses so a path that also carries an
/// address never leaves the username behind.
///
/// Everything else survives, because it is what makes an error diagnosable:
/// words, camelCase identifiers such as `os.networkInterfaces()`, hostnames,
/// timestamps and short values are kept. Redacting every long word (the old
/// behaviour) turned a useful stack trace into `os.[REDACTED]()`.
pub(crate) fn sanitize_error_text(raw: &str, max_chars: usize) -> String {
    // Redact first, truncate last: a credential straddling the cut would
    // otherwise leave a prefix shorter than the redaction threshold.
    let redacted = redact_secret_runs(&redact_network_addresses(&redact_home_paths(raw)));
    truncate_chars(&redacted, max_chars)
}

/// Path prefixes whose next segment is a home-directory username, in the
/// spelling providers and CLIs actually emit.
const HOME_PATH_PREFIXES: [&str; 4] = ["/users/", "/home/", "c:\\users\\", "c:/users/"];

/// Replaces the username segment of home paths with `[REDACTED]`.
///
/// Only the username is dropped: `/Users/alice/x` becomes `/Users/[REDACTED]/x`,
/// so the shape of the path stays diagnosable. Prefixes are matched
/// case-insensitively because Windows paths are, and a username may hold
/// non-ASCII characters, so the scan works on characters rather than bytes.
/// An empty username (`/Users//x`) is left untouched.
fn redact_home_paths(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut index = 0;
    while index < chars.len() {
        match home_prefix_len_at(&chars, index) {
            Some(prefix_len) => {
                let username_start = index + prefix_len;
                let username_end = chars
                    .get(username_start..)
                    .and_then(|rest| rest.iter().position(|ch| ends_username_segment(*ch)))
                    .map_or(chars.len(), |offset| username_start + offset);
                if let Some(prefix) = chars.get(index..username_start) {
                    out.extend(prefix.iter());
                }
                if username_end > username_start {
                    out.push_str("[REDACTED]");
                }
                index = username_end;
            }
            None => {
                if let Some(ch) = chars.get(index) {
                    out.push(*ch);
                }
                index += 1;
            }
        }
    }
    out
}

/// Length in characters of a home path prefix starting at `start`, if any.
fn home_prefix_len_at(chars: &[char], start: usize) -> Option<usize> {
    HOME_PATH_PREFIXES
        .iter()
        .find(|prefix| starts_with_ignore_ascii_case(chars, start, prefix))
        .map(|prefix| prefix.chars().count())
}

/// Returns true when `chars` holds `prefix` from `start`, ignoring ASCII case.
fn starts_with_ignore_ascii_case(chars: &[char], start: usize, prefix: &str) -> bool {
    prefix.chars().enumerate().all(|(offset, expected)| {
        chars
            .get(start + offset)
            .is_some_and(|actual| actual.eq_ignore_ascii_case(&expected))
    })
}

/// Terminators of a username segment: either path separator or whitespace.
fn ends_username_segment(ch: char) -> bool {
    matches!(ch, '/' | '\\') || ch.is_whitespace()
}

/// Longest candidate address validated at a single position. Covers an IPv6
/// address with an embedded IPv4 tail (45 characters) with room to spare.
const MAX_ADDRESS_CHARS: usize = 64;

/// Replaces network addresses in `raw` with `[REDACTED]`.
fn redact_network_addresses(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut index = 0;
    while index < chars.len() {
        match address_len_at(&chars, index) {
            Some(len) => {
                out.push_str("[REDACTED]");
                index += len;
            }
            None => {
                if let Some(ch) = chars.get(index) {
                    out.push(*ch);
                }
                index += 1;
            }
        }
    }
    out
}

/// Returns how many characters of a network address start at `start`, if any.
///
/// The longest parseable prefix wins, so `1.2.3.4:8080` is consumed as one
/// `host:port` value while `1.2.3.4,` only covers the address.
fn address_len_at(chars: &[char], start: usize) -> Option<usize> {
    let first = chars.get(start)?;
    // An address must start with a hex digit or an IPv6 `::` shortcut.
    if !(first.is_ascii_hexdigit() || *first == ':') {
        return None;
    }

    let mut end = start;
    while end - start < MAX_ADDRESS_CHARS {
        match chars.get(end) {
            Some(ch) if is_address_char(*ch) => end += 1,
            _ => break,
        }
    }
    // Shorter runs cannot hold an address (the shortest is `::1`).
    if end - start < 3 {
        return None;
    }

    let run: String = chars.get(start..end)?.iter().collect();
    for len in (3..=run.len()).rev() {
        let Some(candidate) = run.get(..len) else {
            continue;
        };
        if is_mac_address(candidate) {
            if ends_cleanly(&run, len) {
                return Some(len);
            }
        } else if is_ipv4_address(candidate) {
            let suffix = run.get(len..).unwrap_or_default();
            match port_suffix_len(suffix.as_bytes()) {
                0 => {
                    if ends_cleanly(&run, len) {
                        return Some(len);
                    }
                }
                port => return Some(len + port),
            }
        } else if candidate.parse::<std::net::Ipv6Addr>().is_ok() && ends_cleanly(&run, len) {
            return Some(len);
        }
    }
    None
}

/// Characters that may belong to a bare address run. `-` is included so a
/// MAC address written with hyphens stays one candidate.
fn is_address_char(ch: char) -> bool {
    ch.is_ascii_hexdigit() || matches!(ch, ':' | '.' | '-')
}

/// Returns true when a candidate ending at `len` is not the prefix of a longer
/// address-like run. A trailing `:` is only ambiguous when a hex digit or a
/// second `:` follows it; otherwise it is prose punctuation (`fe80::1:`).
fn ends_cleanly(run: &str, len: usize) -> bool {
    let Some(next) = run.as_bytes().get(len) else {
        return true;
    };
    if next.is_ascii_hexdigit() {
        return false;
    }
    match *next {
        b'.' | b'-' => false,
        b':' => match run.as_bytes().get(len + 1) {
            Some(after) => !after.is_ascii_hexdigit() && *after != b':',
            None => true,
        },
        _ => true,
    }
}

/// Length of a `:port` suffix so the port does not outlive its redacted host.
fn port_suffix_len(suffix: &[u8]) -> usize {
    let Some(rest) = suffix.strip_prefix(b":") else {
        return 0;
    };
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if (1..=5).contains(&digits) {
        digits + 1
    } else {
        0
    }
}

/// Returns true when `text` is exactly four dot-separated decimal octets
/// (`10.0.0.1`). Octet ranges are validated so dotted versions and durations
/// are not mistaken for addresses.
fn is_ipv4_address(text: &str) -> bool {
    let mut groups = 0;
    for group in text.split('.') {
        groups += 1;
        if group.is_empty() || group.len() > 3 || !group.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        match group.parse::<u16>() {
            Ok(value) if value <= 255 => {}
            _ => return false,
        }
    }
    groups == 4
}

/// Returns true when `text` is six hex-digit pairs joined by a single separator
/// kind (`aa:bb:cc:dd:ee:ff` or `aa-bb-cc-dd-ee-ff`).
fn is_mac_address(text: &str) -> bool {
    let mut groups = 0;
    let mut digits = 0;
    let mut separator: Option<char> = None;
    for ch in text.chars() {
        if ch.is_ascii_hexdigit() {
            digits += 1;
            if digits > 2 {
                return false;
            }
        } else if matches!(ch, ':' | '-') {
            if digits != 2 {
                return false;
            }
            if separator.is_some_and(|seen| seen != ch) {
                return false;
            }
            separator = Some(ch);
            groups += 1;
            digits = 0;
        } else {
            return false;
        }
    }
    groups == 5 && digits == 2
}

/// Redacts credential-shaped alphanumeric runs, leaving words and identifiers.
fn redact_secret_runs(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut run = String::new();
    for ch in raw.chars() {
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

/// Appends an alphanumeric run, redacting it when its shape marks it as a
/// credential or a long identifier rather than a word.
fn flush_alnum_run(run: &mut String, out: &mut String) {
    if is_secret_run(run) {
        out.push_str("[REDACTED]");
    } else {
        out.push_str(run);
    }
    run.clear();
}

/// Classifies an ASCII alphanumeric run.
///
/// * Letters mixed with digits are a key, token or hash from 16 characters up;
///   below that they read as a word with a suffix (`sha256`, `HTTP500`).
/// * Digits only are an account or subscription ID from 9 characters up, so
///   short status codes and error numbers survive.
/// * Letters only are a word unless the case flips too often to be one, which
///   catches digit-free base64 secrets while keeping `networkInterfaces` and
///   `INTERNAL_SERVER_ERROR`.
fn is_secret_run(run: &str) -> bool {
    let len = run.len();
    if len < 9 {
        return false;
    }
    let digits = run.bytes().filter(u8::is_ascii_digit).count();
    let letters = len - digits;
    if digits > 0 && letters > 0 {
        return len >= 16;
    }
    if letters == 0 {
        return true;
    }
    let alternations = case_alternations(run);
    alternations >= 8 && alternations * 2 >= len
}

/// Counts adjacent letter pairs whose case differs (`aBcD` flips three times).
fn case_alternations(text: &str) -> usize {
    let mut count = 0;
    let mut previous: Option<bool> = None;
    for ch in text.chars() {
        let upper = ch.is_ascii_uppercase();
        if previous.is_some_and(|prev| prev != upper) {
            count += 1;
        }
        previous = Some(upper);
    }
    count
}

/// Reads a money amount from a provider payload.
///
/// Providers are inconsistent here: Moonshot documents plain numbers, DeepSeek
/// and MiMo return fixed-point strings. Accept both and reject non-finite input.
pub(crate) fn as_amount(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|value| value.is_finite()),
        Value::String(text) => deepseek::parse_money(text).ok(),
        _ => None,
    }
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

/// Finite-guarded float division, rejecting a zero divisor instead of
/// producing an infinity that would poison a percentage.
pub(crate) fn safe_div(left: f64, right: f64) -> Option<f64> {
    if right == 0.0 {
        return None;
    }
    let value = left / right;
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
            ProviderKind::Kimi,
            ProviderKind::MiMo,
            ProviderKind::MiniMax,
            ProviderKind::Mistral,
            ProviderKind::Zai,
            ProviderKind::OpenCodeGo,
            ProviderKind::OpenAiCodex,
            ProviderKind::OpenRouter,
            ProviderKind::OpenAi,
            ProviderKind::Antigravity,
            ProviderKind::SiliconFlow,
            ProviderKind::Xai,
            ProviderKind::Anthropic,
            ProviderKind::KimiCoding,
        ] {
            assert_eq!(ProviderKind::from_str(kind.as_str()), Ok(kind));
        }
        assert!(ProviderKind::from_str("unknown").is_err());
    }

    #[test]
    fn provider_kind_aliases_resolve() {
        assert_eq!(ProviderKind::from_str("moonshot"), Ok(ProviderKind::Kimi));
        assert_eq!(
            ProviderKind::from_str("xiaomi_mimo"),
            Ok(ProviderKind::MiMo)
        );
        assert_eq!(
            ProviderKind::from_str(" QWEN "),
            Ok(ProviderKind::QwenTokenPlan)
        );
        assert_eq!(ProviderKind::from_str("zai"), Ok(ProviderKind::Zai));
        assert_eq!(ProviderKind::from_str("zhipu"), Ok(ProviderKind::Zai));
        assert_eq!(ProviderKind::from_str("mistral"), Ok(ProviderKind::Mistral));
        assert_eq!(
            ProviderKind::from_str("mistral_ai"),
            Ok(ProviderKind::Mistral)
        );
        for alias in ["openai_codex", "openai-codex", "codex", "chatgpt"] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::OpenAiCodex),
                "{alias}"
            );
        }
        for alias in ["openrouter", "open_router", "open-router"] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::OpenRouter),
                "{alias}"
            );
        }
        for alias in ["openai", "openai_api", "openai-api", "openai_platform"] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::OpenAi),
                "{alias}"
            );
        }
        for alias in [
            "antigravity",
            "google_antigravity",
            "google-antigravity",
            "agy",
        ] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::Antigravity),
                "{alias}"
            );
        }
        for alias in ["siliconflow", "silicon_flow", "silicon-flow"] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::SiliconFlow),
                "{alias}"
            );
        }
        for alias in ["xai", "x_ai", "x-ai", "grok"] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::Xai),
                "{alias}"
            );
        }
        for alias in ["anthropic", "claude"] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::Anthropic),
                "{alias}"
            );
        }
        for alias in [
            "kimi_coding",
            "kimi-coding",
            "kimi_for_coding",
            "kimicoding",
            "kimi_code",
        ] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::KimiCoding),
                "{alias}"
            );
        }
        for alias in [
            "opencode_go",
            "opencode-go",
            "opencode",
            "zen_go",
            "OpenCodeGo",
        ] {
            assert_eq!(
                ProviderKind::from_str(alias),
                Ok(ProviderKind::OpenCodeGo),
                "{alias}"
            );
        }
    }

    #[test]
    fn provider_kind_serializes_opencode_go_as_one_word() {
        // `rename_all = "snake_case"` would produce `open_code_go`, which does
        // not match `as_str`, the DB rows or the API contract.
        assert_eq!(
            serde_json::to_string(&ProviderKind::OpenCodeGo).expect("serialize"),
            "\"opencode_go\""
        );
        assert_eq!(
            serde_json::from_str::<ProviderKind>("\"opencode_go\"").expect("deserialize"),
            ProviderKind::OpenCodeGo
        );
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
    fn sanitization_keeps_identifiers_and_useful_context() {
        let raw = "qwen cli failed: TypeError: os.networkInterfaces is not a function";
        assert_eq!(sanitize_error_text(raw, 300), raw);
    }

    #[test]
    fn sanitization_keeps_hostnames_timestamps_and_versions() {
        let raw = "2026-12-13T10:00:00Z request to api.deepseek.com v1.2.3 timed out";
        assert_eq!(sanitize_error_text(raw, 300), raw);
    }

    #[test]
    fn sanitization_redacts_macos_home_username() {
        let raw = "failed to read /Users/markocoric/.config/llm-stats/server.env";
        let sanitized = sanitize_error_text(raw, 300);
        assert!(
            sanitized.contains("/Users/[REDACTED]/.config/llm-stats/server.env"),
            "{sanitized}"
        );
        assert!(sanitized.contains("failed to read"));
        assert!(!sanitized.contains("markocoric"));
    }

    #[test]
    fn sanitization_redacts_linux_home_username() {
        let raw = "cannot open /home/alice/project/config.toml";
        let sanitized = sanitize_error_text(raw, 300);
        assert!(sanitized.contains("/home/[REDACTED]/project/config.toml"));
        assert!(sanitized.contains("cannot open"));
        assert!(!sanitized.contains("alice"));
    }

    #[test]
    fn sanitization_redacts_windows_home_username() {
        for (raw, expected) in [
            (
                r"C:\Users\bob\AppData\Local",
                r"C:\Users\[REDACTED]\AppData\Local",
            ),
            ("C:/Users/bob/AppData", "C:/Users/[REDACTED]/AppData"),
        ] {
            let sanitized = sanitize_error_text(raw, 300);
            assert_eq!(sanitized, expected);
            assert!(!sanitized.contains("bob"), "{raw} leaked the username");
        }
    }

    #[test]
    fn sanitization_redacts_home_username_case_insensitively() {
        for raw in [
            "/USERS/Name/x",
            "C:/USERS/Name",
            r"c:\users\Name",
            "/Home/Name",
        ] {
            let sanitized = sanitize_error_text(raw, 300);
            assert!(sanitized.contains("[REDACTED]"), "{raw} was not redacted");
            assert!(!sanitized.contains("Name"), "{raw} leaked the username");
        }
    }

    #[test]
    fn sanitization_redacts_home_username_only() {
        assert_eq!(
            sanitize_error_text("/home/ćčš/project", 300),
            "/home/[REDACTED]/project"
        );
        // A username that runs to the end of the text is redacted too.
        assert_eq!(
            sanitize_error_text("/Users/markocoric", 300),
            "/Users/[REDACTED]"
        );
        // An empty username segment has nothing to hide.
        assert_eq!(sanitize_error_text("/Users//x", 300), "/Users//x");
        // A space terminates the segment and stays in place.
        assert_eq!(
            sanitize_error_text("/home/alice is gone", 300),
            "/home/[REDACTED] is gone"
        );
    }

    #[test]
    fn sanitization_keeps_hostnames_and_tilde_paths() {
        for raw in ["api.deepseek.com timed out", "see ~/notes.txt"] {
            assert_eq!(sanitize_error_text(raw, 300), raw);
        }
    }

    #[test]
    fn sanitization_redacts_ipv4_addresses_and_ports() {
        let raw = "dial tcp 10.1.2.3:8443: connect: connection refused";
        let sanitized = sanitize_error_text(raw, 300);
        assert!(sanitized.contains("[REDACTED]"));
        assert!(sanitized.contains("connection refused"));
        assert!(!sanitized.contains("10.1.2.3"));
        assert!(!sanitized.contains("8443"));
    }

    #[test]
    fn sanitization_redacts_private_public_and_loopback_addresses() {
        for address in [
            "192.168.1.1",
            "10.0.0.5",
            "172.16.4.2",
            "127.0.0.1",
            "8.8.8.8",
        ] {
            let raw = format!("connect to {address} failed");
            let sanitized = sanitize_error_text(&raw, 300);
            assert!(
                sanitized.contains("[REDACTED]"),
                "{address} was not redacted"
            );
            assert!(!sanitized.contains(address), "{address} leaked");
            assert!(sanitized.contains("connect to"));
            assert!(sanitized.contains("failed"));
        }
    }

    #[test]
    fn sanitization_redacts_ipv6_addresses() {
        for address in ["fe80::1", "::1", "2001:db8::42"] {
            let raw = format!("dial tcp {address}: connection refused");
            let sanitized = sanitize_error_text(&raw, 300);
            assert!(
                sanitized.contains("[REDACTED]"),
                "{address} was not redacted"
            );
            assert!(!sanitized.contains(address), "{address} leaked");
            assert!(sanitized.contains("connection refused"));
        }
    }

    #[test]
    fn sanitization_redacts_provider_request_ids() {
        let raw = r#"provider returned HTTP 502: {"error":"bad gateway","request_id":"9f8e7d6c5b4a39281706f5e4d3c2b1a0"}"#;
        let sanitized = sanitize_error_text(raw, 300);
        assert!(sanitized.contains("bad gateway"));
        assert!(sanitized.contains("[REDACTED]"));
        assert!(!sanitized.contains("9f8e7d6c5b4a39281706f5e4d3c2b1a0"));
    }

    #[test]
    fn sanitization_redacts_mac_addresses() {
        let colon = sanitize_error_text("interface aa:bb:cc:dd:ee:ff went down", 300);
        assert!(colon.contains("[REDACTED]"));
        assert!(colon.contains("went down"));
        assert!(!colon.contains("aa:bb:cc:dd:ee:ff"));

        let hyphen = sanitize_error_text("interface 00-1A-2B-3C-4D-5E went down", 300);
        assert!(hyphen.contains("[REDACTED]"));
        assert!(hyphen.contains("went down"));
        assert!(!hyphen.contains("00-1A-2B-3C-4D-5E"));
    }

    #[test]
    fn sanitization_keeps_short_numeric_codes() {
        let raw = "provider exited with status 12345678";
        assert_eq!(sanitize_error_text(raw, 300), raw);
    }

    #[test]
    fn sanitization_redacts_before_truncating() {
        // A credential that straddles the character cut must still be redacted.
        // Truncating first would leave `abcdef012345` (12 characters), below the
        // 16-character secret-run threshold, and the prefix would survive.
        let raw = "bad key abcdef0123456789abcdef end";
        let sanitized = sanitize_error_text(raw, 20);
        assert!(!sanitized.contains("abcdef"), "{sanitized}");
        assert!(sanitized.contains("[REDACTED]"), "{sanitized}");
    }

    #[test]
    fn parses_rate_limit_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-remaining-requests", "45".parse().expect("hdr"));
        headers.insert("x-ratelimit-limit-requests", "60".parse().expect("hdr"));
        headers.insert(
            "x-ratelimit-reset-requests",
            "1700000000".parse().expect("hdr"),
        );
        assert_eq!(
            parse_rate_limit_headers(&headers),
            Some(RateLimitInfo {
                remaining: Some(45),
                limit: Some(60),
                reset: Some(1_700_000_000),
                remaining_tokens: None,
                limit_tokens: None,
                reset_tokens: None,
            })
        );

        let mut partial = HeaderMap::new();
        partial.insert("x-ratelimit-remaining-requests", "45".parse().expect("hdr"));
        assert_eq!(parse_rate_limit_headers(&partial), None);
    }

    #[test]
    fn parses_token_rate_limit_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-remaining-requests", "45".parse().expect("hdr"));
        headers.insert("x-ratelimit-limit-requests", "60".parse().expect("hdr"));
        headers.insert("x-ratelimit-reset-requests", "30".parse().expect("hdr"));
        headers.insert("x-ratelimit-remaining-tokens", "9000".parse().expect("hdr"));
        headers.insert("x-ratelimit-limit-tokens", "10000".parse().expect("hdr"));
        headers.insert("x-ratelimit-reset-tokens", "12".parse().expect("hdr"));
        assert_eq!(
            parse_rate_limit_headers(&headers),
            Some(RateLimitInfo {
                remaining: Some(45),
                limit: Some(60),
                reset: Some(30),
                remaining_tokens: Some(9000),
                limit_tokens: Some(10000),
                reset_tokens: Some(12),
            })
        );

        let mut tokens_only = HeaderMap::new();
        tokens_only.insert("x-ratelimit-remaining-tokens", "9000".parse().expect("hdr"));
        tokens_only.insert("x-ratelimit-limit-tokens", "10000".parse().expect("hdr"));
        assert_eq!(
            parse_rate_limit_headers(&tokens_only),
            Some(RateLimitInfo {
                remaining: None,
                limit: None,
                reset: None,
                remaining_tokens: Some(9000),
                limit_tokens: Some(10000),
                reset_tokens: None,
            })
        );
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

    #[test]
    fn token_split_reads_generic_and_provider_shapes() {
        let generic = serde_json::json!({
            "usage": { "prompt_tokens": 120, "completion_tokens": 30 }
        });
        assert_eq!(token_split(&generic), (Some(120), Some(30)));

        let ollama = serde_json::json!({
            "usage": { "totals": { "input_tokens": 106000, "output_tokens": 13600 } }
        });
        assert_eq!(token_split(&ollama), (Some(106_000), Some(13_600)));

        let anthropic = serde_json::json!({
            "uncached_input_tokens": 100,
            "cache_creation_input_tokens": 10,
            "cache_read_input_tokens": 5,
            "output_tokens": 40
        });
        assert_eq!(extract_token_split(&anthropic), (Some(115), Some(40)));

        let stored = serde_json::json!({
            "llm_stats_usage": { "input_tokens": 10, "output_tokens": 20 }
        });
        assert_eq!(token_split(&stored), (Some(10), Some(20)));

        assert_eq!(
            token_split(&serde_json::json!({ "total_usd": 1.0 })),
            (None, None)
        );
    }
}
