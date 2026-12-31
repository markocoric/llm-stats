//! Pricing history: records the reference prices from `pricing.json` so price
//! changes can be tracked over time.

use axum::extract::{Query, State};
use axum::Json;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

use crate::db::pricing_history;
use crate::error::ApiError;
use crate::routes::cost_intelligence::load_pricing;
use crate::state::AppState;

/// Response of `GET /api/v1/pricing-history`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PricingHistoryPoint {
    pub date: String,
    pub input_price: f64,
    pub output_price: f64,
}

/// Query parameters for `GET /api/v1/pricing-history`.
#[derive(Debug, Default, Deserialize)]
pub struct PricingHistoryQuery {
    #[serde(default)]
    pub provider: Option<String>,
    /// One of `24h`, `7d`, `30d`, `90d`, `all`. Defaults to `30d`.
    #[serde(default)]
    pub range: Option<String>,
}

/// Response of `POST /api/v1/admin/record-pricing`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecordPricingResponse {
    pub recorded: usize,
    pub recorded_at: String,
}

/// Records the current reference prices from `pricing.json` for every provider.
pub async fn record_pricing(
    State(state): State<AppState>,
) -> Result<Json<RecordPricingResponse>, ApiError> {
    let pricing = load_pricing()?;
    let recorded_at = Utc::now().timestamp();

    let mut recorded = 0usize;
    for (provider, price) in &pricing.providers {
        pricing_history::record_snapshot(
            &state.db,
            provider,
            price.avg_input,
            price.avg_output,
            recorded_at,
        )
        .await?;
        recorded = recorded.saturating_add(1);
    }

    Ok(Json(RecordPricingResponse {
        recorded,
        recorded_at: format_timestamp(recorded_at),
    }))
}

/// Returns the recorded price points for one provider, oldest first.
pub async fn get_pricing_history(
    State(state): State<AppState>,
    Query(query): Query<PricingHistoryQuery>,
) -> Result<Json<Vec<PricingHistoryPoint>>, ApiError> {
    let provider = query
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::BadRequest("provider is required".to_string()))?;

    let now = Utc::now().timestamp();
    let since = resolve_since(query.range.as_deref(), now)?;
    let records = pricing_history::get_history(&state.db, provider, since).await?;

    let points = records
        .into_iter()
        .map(|record| PricingHistoryPoint {
            date: format_timestamp(record.recorded_at),
            input_price: record.avg_input_price,
            output_price: record.avg_output_price,
        })
        .collect();

    Ok(Json(points))
}

/// Converts a `range` query value into an inclusive lower timestamp bound.
fn resolve_since(range: Option<&str>, now: i64) -> Result<Option<i64>, ApiError> {
    let range = range.map(str::trim).filter(|value| !value.is_empty());
    let days = match range.unwrap_or("30d") {
        "24h" => 1,
        "7d" => 7,
        "30d" => 30,
        "90d" => 90,
        "all" => return Ok(None),
        other => return Err(ApiError::BadRequest(format!("unsupported range: {other}"))),
    };
    Ok(Some(now.saturating_sub(days * 86_400)))
}

fn format_timestamp(epoch_seconds: i64) -> String {
    DateTime::<Utc>::from_timestamp(epoch_seconds, 0)
        .map(|timestamp| timestamp.to_rfc3339_opts(SecondsFormat::Secs, true))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_since_maps_known_ranges() {
        let now = 1_000_000_000;
        assert_eq!(
            resolve_since(Some("24h"), now).expect("valid"),
            Some(now - 86_400)
        );
        assert_eq!(
            resolve_since(None, now).expect("valid"),
            Some(now - 30 * 86_400)
        );
        assert_eq!(resolve_since(Some("all"), now).expect("valid"), None);
        assert!(resolve_since(Some("1y"), now).is_err());
    }

    #[test]
    fn format_timestamp_renders_iso_utc() {
        assert_eq!(format_timestamp(0), "1970-01-01T00:00:00Z");
    }
}
