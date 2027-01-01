//! Cost intelligence: compares the user's effective cost per 1M tokens with
//! reference market pricing and produces savings recommendations.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::Json;
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::db::daily_usage::{self, DailyUsage};
use crate::error::ApiError;
use crate::providers::{safe_add, safe_div};
use crate::state::AppState;

const PRICING_JSON: &str = include_str!("../../pricing.json");

/// Reference pricing loaded from `server/pricing.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct PricingData {
    pub providers: BTreeMap<String, ProviderPricing>,
}

/// Reference prices for one provider, in USD per 1M tokens.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ProviderPricing {
    pub avg_input: f64,
    pub avg_output: f64,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub note: Option<String>,
}

impl ProviderPricing {
    /// Simple average of the input and output price per 1M tokens.
    pub fn market_average(&self) -> f64 {
        safe_add(self.avg_input, self.avg_output)
            .and_then(|sum| safe_div(sum, 2.0))
            .unwrap_or(0.0)
    }
}

/// One provider's comparison row in the cost intelligence response.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderCostComparison {
    pub name: String,
    pub your_cost_per_m: f64,
    pub market_avg_per_m: f64,
    pub diff_percentage: f64,
    pub status: String,
    pub recommendation: Option<String>,
}

/// Response of `GET /api/v1/cost-intelligence`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CostIntelligenceResponse {
    pub period: String,
    pub total_spend: f64,
    pub total_tokens: i64,
    pub providers: Vec<ProviderCostComparison>,
}

/// Usage aggregate for one provider.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ProviderUsageTotal {
    pub spend_usd: f64,
    pub tokens: i64,
}

/// Parses the embedded reference pricing file.
pub fn load_pricing() -> Result<PricingData, ApiError> {
    serde_json::from_str(PRICING_JSON).map_err(ApiError::from)
}

pub async fn get_cost_intelligence(
    State(state): State<AppState>,
) -> Result<Json<CostIntelligenceResponse>, ApiError> {
    let today = Utc::now().date_naive();
    let start = today
        .checked_sub_signed(Duration::days(29))
        .ok_or_else(|| ApiError::BadRequest("range is out of bounds".to_string()))?;
    let from_date = start.format("%Y-%m-%d").to_string();
    let to_date = today.format("%Y-%m-%d").to_string();

    let records = daily_usage::get_daily_usage_between(&state.db, &from_date, &to_date).await?;
    let pricing = load_pricing()?;

    Ok(Json(calculate_cost_intelligence(&records, &pricing)))
}

/// Aggregates daily usage by provider and compares it with reference pricing.
pub fn calculate_cost_intelligence(
    records: &[DailyUsage],
    pricing: &PricingData,
) -> CostIntelligenceResponse {
    let mut by_provider: BTreeMap<String, ProviderUsageTotal> = BTreeMap::new();
    let mut total_spend = 0.0;
    let mut total_tokens = 0i64;

    for record in records {
        let entry = by_provider.entry(record.provider.clone()).or_default();
        let spend = record.effective_usage_usd();
        let tokens = record.effective_tokens();
        if let Some(sum) = safe_add(entry.spend_usd, spend) {
            entry.spend_usd = sum;
        }
        entry.tokens = entry.tokens.saturating_add(tokens);

        if let Some(sum) = safe_add(total_spend, spend) {
            total_spend = sum;
        }
        total_tokens = total_tokens.saturating_add(tokens);
    }

    let cheapest = cheapest_provider(pricing);

    let mut providers: Vec<ProviderCostComparison> = by_provider
        .into_iter()
        .map(|(name, usage)| {
            let cost_per_m = safe_div(usage.spend_usd * 1_000_000.0, usage.tokens as f64)
                .unwrap_or(0.0);
            let pricing_key = normalize_provider_key(&name);
            let reference = pricing.providers.get(pricing_key);
            let market_avg = reference.map(ProviderPricing::market_average).unwrap_or(0.0);

            let diff_percentage = if market_avg > 0.0 {
                safe_div(cost_per_m - market_avg, market_avg)
                    .map(|ratio| ratio * 100.0)
                    .unwrap_or(0.0)
            } else {
                0.0
            };

            let (status, recommendation) = match reference {
                Some(_) if market_avg > 0.0 && cost_per_m > market_avg * 1.5 => {
                    let recommendation = match cheaper_provider_name(pricing_key, market_avg, cheapest)
                    {
                        Some(cheaper) => format!(
                            "Expensive: Consider switching to {cheaper}."
                        ),
                        None => "High cost detected. Check if you are using expensive models like Large when Small would suffice.".to_string(),
                    };
                    ("expensive".to_string(), Some(recommendation))
                }
                Some(_) if market_avg > 0.0 && cost_per_m < market_avg * 0.8 => {
                    ("good".to_string(), Some("Great deal!".to_string()))
                }
                _ => ("good".to_string(), None),
            };

            ProviderCostComparison {
                name,
                your_cost_per_m: cost_per_m,
                market_avg_per_m: market_avg,
                diff_percentage,
                status,
                recommendation,
            }
        })
        .collect();

    providers.sort_by(|left, right| {
        right
            .your_cost_per_m
            .total_cmp(&left.your_cost_per_m)
            .then_with(|| left.name.cmp(&right.name))
    });

    CostIntelligenceResponse {
        period: "30d".to_string(),
        total_spend,
        total_tokens,
        providers,
    }
}

/// Maps runtime provider names to the keys used in `pricing.json`.
fn normalize_provider_key(provider: &str) -> &str {
    match provider {
        "qwen_token_plan" | "qwencloud" => "qwen",
        "kimi_coding" => "kimi",
        "openai_codex" => "openai",
        other => other,
    }
}

fn cheapest_provider(pricing: &PricingData) -> Option<(&str, f64)> {
    pricing
        .providers
        .iter()
        .map(|(name, price)| (name.as_str(), price.market_average()))
        .filter(|(_, average)| average.is_finite() && *average > 0.0)
        .min_by(|left, right| left.1.total_cmp(&right.1))
}

fn cheaper_provider_name(
    current_key: &str,
    current_market_avg: f64,
    cheapest: Option<(&str, f64)>,
) -> Option<String> {
    let (name, average) = cheapest?;
    if name == current_key || average >= current_market_avg {
        return None;
    }
    Some(display_provider_name(name))
}

fn display_provider_name(provider: &str) -> String {
    match provider {
        "openai" => "OpenAI".to_string(),
        "anthropic" => "Anthropic".to_string(),
        "mistral" => "Mistral".to_string(),
        "deepseek" => "DeepSeek".to_string(),
        "ollama" => "Ollama".to_string(),
        "qwen" => "Qwen".to_string(),
        "kimi" => "Kimi".to_string(),
        "mimo" => "Xiaomi MiMo".to_string(),
        "minimax" => "MiniMax".to_string(),
        "zai" => "Z.ai".to_string(),
        "opencode_go" => "OpenCode Go".to_string(),
        "openai_codex" => "OpenAI Codex".to_string(),
        "openrouter" => "OpenRouter".to_string(),
        "antigravity" => "Google Antigravity".to_string(),
        "siliconflow" => "SiliconFlow".to_string(),
        "xai" => "xAI (Grok)".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
    }
}
