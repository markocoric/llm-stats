//! Subscription plan catalog endpoint.

use axum::extract::{Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::pricing::{self, SubscriptionPlan};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct PlansQuery {
    pub provider: String,
}

#[derive(Debug, Serialize)]
pub struct PlansResponse {
    pub provider: String,
    pub plans: Vec<SubscriptionPlan>,
}

/// `GET /api/v1/plans?provider=<provider>`
///
/// Returns the selectable subscription plans for a provider, including the
/// conversion rates the server resolves when an account selects a plan.
pub async fn get_plans(
    State(state): State<AppState>,
    Query(query): Query<PlansQuery>,
) -> Result<Json<PlansResponse>, ApiError> {
    let provider = query.provider.trim();
    if provider.is_empty() {
        return Err(ApiError::BadRequest(
            "provider must not be empty".to_string(),
        ));
    }

    let pricing = pricing::load_pricing_from(&state.pricing_path)?;
    let plans = pricing.plans_for(provider).ok_or(ApiError::NotFound)?;
    Ok(Json(PlansResponse {
        provider: provider.to_string(),
        plans,
    }))
}
