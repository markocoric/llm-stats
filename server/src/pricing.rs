//! Reference pricing helpers loaded from `server/pricing.json`.
//!
//! Used by the poller and backfill to estimate token usage from USD spend
//! when the provider does not report token counts explicitly.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// Compile-time snapshot of `server/pricing.json`, used as a seed when the
/// runtime file is missing and for reference-price lookups.
pub const EMBEDDED_PRICING_JSON: &str = include_str!("../pricing.json");

/// Serializes read-modify-write cycles against `pricing.json`.
static PRICING_WRITE_LOCK: Mutex<()> = Mutex::new(());

fn default_conversion_rate() -> f64 {
    1.0
}

/// One selectable subscription plan for a provider.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubscriptionPlan {
    pub id: String,
    pub name: String,
    pub cost_usd: f64,
    #[serde(default = "default_conversion_rate")]
    pub conversion_rate: f64,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub credits_usd: Option<f64>,
    #[serde(default)]
    pub api_credits: Option<f64>,
    #[serde(default)]
    pub vibe_credits: Option<f64>,
    #[serde(default)]
    pub api_conversion_rate: Option<f64>,
    #[serde(default)]
    pub vibe_conversion_rate: Option<f64>,
    #[serde(default)]
    pub credits_tokens: Option<i64>,
}

/// Reference pricing document persisted in `server/pricing.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PricingData {
    pub providers: BTreeMap<String, ProviderPricing>,
}

/// One provider's reference prices in USD per 1M tokens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderPricing {
    pub avg_input: f64,
    pub avg_output: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subscription_plans: Vec<SubscriptionPlan>,
}

impl PricingData {
    /// Returns the subscription plans configured for `provider`, if any.
    pub fn plans_for(&self, provider: &str) -> Option<Vec<SubscriptionPlan>> {
        let key = provider_key(provider);
        let entry = self.providers.get(&key)?;
        if entry.subscription_plans.is_empty() {
            return None;
        }
        Some(entry.subscription_plans.clone())
    }
}

/// Path used for runtime reads and writes of `pricing.json`.
///
/// `PRICING_PATH` overrides the default. Otherwise the manifest directory
/// copy is used when present (development and native installs), falling back
/// to `./pricing.json` for packaged containers where the manifest path does
/// not exist.
pub fn default_pricing_path() -> PathBuf {
    if let Ok(raw) = std::env::var("PRICING_PATH") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("pricing.json");
    if manifest_path.exists() {
        manifest_path
    } else {
        PathBuf::from("pricing.json")
    }
}

/// Loads pricing from `path`, falling back to the embedded snapshot when the
/// runtime file does not exist yet.
pub fn load_pricing_from(path: &Path) -> Result<PricingData, ApiError> {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).map_err(ApiError::from),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            serde_json::from_str(EMBEDDED_PRICING_JSON).map_err(ApiError::from)
        }
        Err(error) => Err(ApiError::Internal(anyhow::anyhow!(
            "failed to read {}: {error}",
            path.display()
        ))),
    }
}

/// Loads pricing from the default runtime path.
pub fn load_pricing() -> Result<PricingData, ApiError> {
    load_pricing_from(&default_pricing_path())
}

/// Persists `pricing` to `path` using an atomic write-then-rename.
pub fn save_pricing_to(path: &Path, pricing: &PricingData) -> Result<(), ApiError> {
    let mut json = serde_json::to_string_pretty(pricing).map_err(|error| {
        ApiError::Internal(anyhow::anyhow!("failed to serialize pricing: {error}"))
    })?;
    json.push('\n');

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| {
                ApiError::Internal(anyhow::anyhow!(
                    "failed to create pricing directory {}: {error}",
                    parent.display()
                ))
            })?;
        }
    }

    let temp_path = path.with_extension("json.tmp");
    fs::write(&temp_path, json).map_err(|error| {
        ApiError::Internal(anyhow::anyhow!(
            "failed to write {}: {error}",
            temp_path.display()
        ))
    })?;
    fs::rename(&temp_path, path).map_err(|error| {
        ApiError::Internal(anyhow::anyhow!(
            "failed to replace {}: {error}",
            path.display()
        ))
    })?;
    Ok(())
}

/// Persists `pricing` to the default runtime path.
pub fn save_pricing(pricing: &PricingData) -> Result<(), ApiError> {
    save_pricing_to(&default_pricing_path(), pricing)
}

/// Runs a read-modify-write cycle against `path` under the pricing lock.
pub fn with_pricing_mutation<T>(
    path: &Path,
    mutate: impl FnOnce(&mut PricingData) -> Result<T, ApiError>,
) -> Result<T, ApiError> {
    let _guard = PRICING_WRITE_LOCK.lock();
    let mut pricing = load_pricing_from(path)?;
    let result = mutate(&mut pricing)?;
    save_pricing_to(path, &pricing)?;
    Ok(result)
}

/// Maps provider aliases to the key used in `pricing.json` for plan lookups.
pub fn provider_key(provider: &str) -> String {
    let normalized = provider.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "qwen" | "qwen_token_plan" | "qwencloud" => "qwen".to_string(),
        "openai_codex" | "openai-codex" | "codex" | "chatgpt" => "openai".to_string(),
        "mistral_ai" => "mistral".to_string(),
        other => other.to_string(),
    }
}

/// Returns the subscription plans configured for `provider`, if any.
pub fn get_subscription_plans(provider: &str) -> Option<Vec<SubscriptionPlan>> {
    load_pricing().ok()?.plans_for(provider)
}

/// Looks up one subscription plan by id for `provider`.
pub fn find_subscription_plan(provider: &str, plan_id: &str) -> Option<SubscriptionPlan> {
    get_subscription_plans(provider)?
        .into_iter()
        .find(|plan| plan.id == plan_id)
}

/// Returns the average reference price per 1M tokens for `provider`, computed
/// as `(avg_input + avg_output) / 2`.
///
/// Returns `None` when the provider is missing from `pricing.json` or when the
/// configured prices are not finite. A provider with zero prices (for example
/// local Ollama) yields `Some(0.0)` so callers can distinguish "free" from
/// "unknown".
pub fn get_avg_price_per_1m_tokens(provider: &str) -> Option<f64> {
    let pricing: PricingData = serde_json::from_str(EMBEDDED_PRICING_JSON).ok()?;
    let normalized = provider.trim().to_ascii_lowercase();
    let key = match normalized.as_str() {
        "qwen_token_plan" | "qwencloud" => "qwen",
        "kimi_coding" | "kimi-coding" | "kimi_for_coding" | "kimicoding" | "kimi_code" => "kimi",
        "openai_codex" | "openai-codex" | "codex" | "chatgpt" => "openai",
        "openai_api" | "openai-api" | "openai_platform" => "openai",
        "mimo" | "xiaomi_mimo" => "mimo",
        "mistral_ai" => "mistral",
        "zai" | "z_ai" | "zhipu" | "glm" | "bigmodel" | "zai_coding_plan" => "zai",
        "opencode_go" | "opencode-go" | "opencode" | "zen_go" | "opencodego" => "opencode_go",
        other => other,
    };
    let entry = pricing.providers.get(key)?;
    let average = (entry.avg_input + entry.avg_output) / 2.0;
    average.is_finite().then_some(average)
}

/// Estimates token usage from USD spend using the provider's average price.
///
/// Returns `0` when the provider is unknown, the average price is not positive
/// or the spend is not a finite positive number.
pub fn estimate_tokens_from_usd(provider: &str, usage_usd: f64) -> i64 {
    if !usage_usd.is_finite() || usage_usd <= 0.0 {
        return 0;
    }
    match get_avg_price_per_1m_tokens(provider) {
        Some(avg_price) if avg_price.is_finite() && avg_price > 0.0 => {
            let tokens = (usage_usd / avg_price) * 1_000_000.0;
            if tokens.is_finite() && tokens > 0.0 {
                tokens as i64
            } else {
                0
            }
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn average_price_uses_input_output_mean() {
        assert_eq!(get_avg_price_per_1m_tokens("openai"), Some(37.5));
        assert_eq!(get_avg_price_per_1m_tokens("anthropic"), Some(75.0));
    }

    #[test]
    fn known_aliases_resolve_to_pricing_entries() {
        assert_eq!(get_avg_price_per_1m_tokens("qwen_token_plan"), Some(4.0));
        assert_eq!(get_avg_price_per_1m_tokens("kimi_coding"), Some(8.0));
        assert_eq!(get_avg_price_per_1m_tokens("openai_codex"), Some(37.5));
    }

    #[test]
    fn unknown_provider_returns_none() {
        assert_eq!(get_avg_price_per_1m_tokens("unknown-provider"), None);
    }

    #[test]
    fn zero_price_provider_is_free_not_unknown() {
        assert_eq!(get_avg_price_per_1m_tokens("ollama"), Some(0.0));
        assert_eq!(estimate_tokens_from_usd("ollama", 10.0), 0);
    }

    #[test]
    fn estimates_tokens_from_usd() {
        // openai average = 37.5 USD per 1M tokens; 3.75 USD -> 100_000 tokens.
        assert_eq!(estimate_tokens_from_usd("openai", 3.75), 100_000);
        assert_eq!(estimate_tokens_from_usd("unknown", 3.75), 0);
        assert_eq!(estimate_tokens_from_usd("openai", 0.0), 0);
    }
}
