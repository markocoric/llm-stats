//! Plan recommendation: compares the user's average monthly PAYG spend per
//! provider with available subscription plans and recommends switching when the
//! plan would be cheaper.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::Json;
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::db::daily_usage::{self, DailyUsage};
use crate::error::ApiError;
use crate::providers::{safe_add, safe_div, safe_mul, safe_sub};
use crate::state::AppState;

const PLANS_JSON: &str = include_str!("../../plans.json");
const PERIOD_DAYS: i64 = 90;

/// Subscription plan catalog loaded from `server/plans.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct PlansData {
    pub plans: Vec<Plan>,
}

/// One available subscription plan.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Plan {
    pub provider: String,
    pub name: String,
    pub monthly_cost_usd: f64,
    #[serde(default)]
    pub benefits: Vec<String>,
    pub break_even_usage_usd: f64,
}

/// One provider's plan recommendation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlanRecommendation {
    pub provider: String,
    pub current_avg_monthly_spend: f64,
    pub plan_name: String,
    pub plan_cost: f64,
    pub potential_savings: f64,
    pub action: String,
    pub message: String,
}

/// Response of `GET /api/v1/plan-recommendation`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlanRecommendationResponse {
    pub period_days: i64,
    pub recommendations: Vec<PlanRecommendation>,
}

/// Parses the embedded plan catalog.
pub fn load_plans() -> Result<PlansData, ApiError> {
    serde_json::from_str(PLANS_JSON).map_err(ApiError::from)
}

pub async fn get_plan_recommendation(
    State(state): State<AppState>,
) -> Result<Json<PlanRecommendationResponse>, ApiError> {
    let today = Utc::now().date_naive();
    let start = today
        .checked_sub_signed(Duration::days(PERIOD_DAYS - 1))
        .ok_or_else(|| ApiError::BadRequest("range is out of bounds".to_string()))?;
    let from_date = start.format("%Y-%m-%d").to_string();
    let to_date = today.format("%Y-%m-%d").to_string();

    let records = daily_usage::get_daily_usage_between(&state.db, &from_date, &to_date).await?;
    let plans = load_plans()?;

    Ok(Json(calculate_plan_recommendations(&records, &plans)))
}

/// Sums daily spend per provider, converts it to an average monthly spend and
/// compares each plan against it.
pub fn calculate_plan_recommendations(
    records: &[DailyUsage],
    plans: &PlansData,
) -> PlanRecommendationResponse {
    let mut spend_by_provider: BTreeMap<String, f64> = BTreeMap::new();

    for record in records {
        let entry = spend_by_provider
            .entry(record.provider.clone())
            .or_insert(0.0);
        if let Some(sum) = safe_add(*entry, record.effective_usage_usd()) {
            *entry = sum;
        }
    }

    let recommendations = plans
        .plans
        .iter()
        .map(|plan| {
            let total_spend = spend_by_provider
                .get(&plan.provider)
                .copied()
                .unwrap_or(0.0);
            let avg_monthly_spend = safe_div(total_spend, PERIOD_DAYS as f64)
                .and_then(|daily| safe_mul(daily, 30.0))
                .unwrap_or(0.0);
            let avg_monthly_spend = round_money(avg_monthly_spend);
            let potential_savings =
                round_money(safe_sub(avg_monthly_spend, plan.monthly_cost_usd).unwrap_or(0.0));

            let (action, message) = if avg_monthly_spend > plan.break_even_usage_usd {
                (
                    "switch".to_string(),
                    format!(
                        "Switch to {} to save ${:.2}/month.",
                        plan.name, potential_savings
                    ),
                )
            } else {
                (
                    "stay_payg".to_string(),
                    "PAYG is currently cheaper for you.".to_string(),
                )
            };

            PlanRecommendation {
                provider: plan.provider.clone(),
                current_avg_monthly_spend: avg_monthly_spend,
                plan_name: plan.name.clone(),
                plan_cost: plan.monthly_cost_usd,
                potential_savings,
                action,
                message,
            }
        })
        .collect();

    PlanRecommendationResponse {
        period_days: PERIOD_DAYS,
        recommendations,
    }
}

/// Rounds a USD amount to cents so floating-point drift never leaks into the
/// API response or the rendered message.
fn round_money(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    (value * 100.0).round() / 100.0
}
