//! Admin CRUD endpoints for subscription plans in `pricing.json`.
//!
//! Mutations are serialized through [`pricing::with_pricing_mutation`] so
//! concurrent edits cannot lose updates, and are persisted atomically to the
//! runtime pricing file.

use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;

use crate::error::ApiError;
use crate::pricing::{self, PricingData, SubscriptionPlan};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct CreatePlanRequest {
    pub provider: String,
    pub plan: SubscriptionPlan,
}

#[derive(Debug, Deserialize)]
pub struct UpdatePlanRequest {
    pub plan: SubscriptionPlan,
}

/// `GET /api/v1/admin/plans`
///
/// Returns the complete pricing document, including every provider's
/// subscription plans.
pub async fn list_all_plans(State(state): State<AppState>) -> Result<Json<PricingData>, ApiError> {
    let pricing = pricing::load_pricing_from(&state.pricing_path)?;
    Ok(Json(pricing))
}

/// `POST /api/v1/admin/plans`
///
/// Adds a new subscription plan to an existing provider.
pub async fn create_plan(
    State(state): State<AppState>,
    Json(request): Json<CreatePlanRequest>,
) -> Result<Json<SubscriptionPlan>, ApiError> {
    validate_plan(&request.plan)?;
    let provider = request.provider.trim();
    if provider.is_empty() {
        return Err(ApiError::BadRequest("Provider cannot be empty".to_string()));
    }
    let key = pricing::provider_key(provider);
    let plan = request.plan;

    let created = pricing::with_pricing_mutation(state.pricing_path.as_path(), |pricing| {
        let provider = pricing.providers.get_mut(&key).ok_or(ApiError::NotFound)?;
        if provider
            .subscription_plans
            .iter()
            .any(|existing| existing.id == plan.id)
        {
            return Err(ApiError::Conflict(format!(
                "plan already exists: {key}/{}",
                plan.id
            )));
        }
        provider.subscription_plans.push(plan.clone());
        Ok(plan)
    })?;

    Ok(Json(created))
}

/// `PUT /api/v1/admin/plans/{provider}/{plan_id}`
///
/// Replaces an existing subscription plan.
pub async fn update_plan(
    State(state): State<AppState>,
    Path((provider, plan_id)): Path<(String, String)>,
    Json(request): Json<UpdatePlanRequest>,
) -> Result<Json<SubscriptionPlan>, ApiError> {
    validate_plan(&request.plan)?;
    let key = pricing::provider_key(&provider);
    let plan = request.plan;

    let updated = pricing::with_pricing_mutation(state.pricing_path.as_path(), |pricing| {
        let provider = pricing.providers.get_mut(&key).ok_or(ApiError::NotFound)?;
        let existing = provider
            .subscription_plans
            .iter_mut()
            .find(|candidate| candidate.id == plan_id)
            .ok_or(ApiError::NotFound)?;
        *existing = plan.clone();
        Ok(plan)
    })?;

    Ok(Json(updated))
}

/// `DELETE /api/v1/admin/plans/{provider}/{plan_id}`
///
/// Removes a subscription plan from a provider.
pub async fn delete_plan(
    State(state): State<AppState>,
    Path((provider, plan_id)): Path<(String, String)>,
) -> Result<Json<()>, ApiError> {
    let key = pricing::provider_key(&provider);

    pricing::with_pricing_mutation(state.pricing_path.as_path(), |pricing| {
        let provider = pricing.providers.get_mut(&key).ok_or(ApiError::NotFound)?;
        let initial_len = provider.subscription_plans.len();
        provider
            .subscription_plans
            .retain(|candidate| candidate.id != plan_id);
        if provider.subscription_plans.len() == initial_len {
            return Err(ApiError::NotFound);
        }
        Ok(())
    })?;

    Ok(Json(()))
}

fn validate_plan(plan: &SubscriptionPlan) -> Result<(), ApiError> {
    if plan.id.trim().is_empty() {
        return Err(ApiError::BadRequest("Plan ID cannot be empty".to_string()));
    }
    if plan.name.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "Plan name cannot be empty".to_string(),
        ));
    }
    validate_non_negative("Cost", plan.cost_usd)?;
    validate_non_negative("Conversion rate", plan.conversion_rate)?;
    validate_optional_non_negative("Credits", plan.credits_usd)?;
    validate_optional_non_negative("API credits", plan.api_credits)?;
    validate_optional_non_negative("Vibe credits", plan.vibe_credits)?;
    validate_optional_non_negative("API conversion rate", plan.api_conversion_rate)?;
    validate_optional_non_negative("Vibe conversion rate", plan.vibe_conversion_rate)?;
    if let Some(tokens) = plan.credits_tokens {
        if tokens < 0 {
            return Err(ApiError::BadRequest(
                "Credits tokens cannot be negative".to_string(),
            ));
        }
    }
    Ok(())
}

fn validate_non_negative(field: &str, value: f64) -> Result<(), ApiError> {
    if !value.is_finite() || value < 0.0 {
        return Err(ApiError::BadRequest(format!(
            "{field} must be a non-negative finite number"
        )));
    }
    Ok(())
}

fn validate_optional_non_negative(field: &str, value: Option<f64>) -> Result<(), ApiError> {
    if let Some(value) = value {
        validate_non_negative(field, value)?;
    }
    Ok(())
}
