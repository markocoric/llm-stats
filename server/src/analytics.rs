//! Server-side usage analytics (Phase 4).
//!
//! Burn rate and exhaustion estimates used to be derived on each client from
//! the raw history points. The server now computes them once in the history
//! endpoint and sends the result as `HistoryResponse::usage_analytics`; clients
//! fall back to their local calculation when the field is absent.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::routes::api::HistoryPoint;

/// Aggregated usage statistics over a history range.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsageAnalytics {
    pub total_used: f64,
    pub avg_daily_usage: f64,
    pub days_until_exhaustion: Option<f64>,
    pub unit: String,
}

/// Computes usage analytics from a chronologically ordered list of points.
///
/// Returns `None` when fewer than two usable readings exist, when either end
/// of the range has no usable usage value, or when the timestamps cannot be
/// parsed. `used` is cumulative, so the total over the range is the delta
/// between the last and first readings. When a point omits `used`, the value is
/// derived from `limit_total - remaining`.
pub fn calculate_analytics(
    points: &[HistoryPoint],
    limit_total: Option<f64>,
    current_remaining: Option<f64>,
) -> Option<UsageAnalytics> {
    let usable: Vec<&HistoryPoint> = points.iter().filter(|point| point.status == "ok").collect();
    if usable.len() < 2 {
        return None;
    }

    let first = usable.first()?;
    let last = usable.last()?;

    let first_used = point_used(first).filter(|value| value.is_finite())?;
    let last_used = point_used(last).filter(|value| value.is_finite())?;
    let total_used = (last_used - first_used).max(0.0);

    let first_time = parse_time(&first.fetched_at)?;
    let last_time = parse_time(&last.fetched_at)?;
    // Keep a one-day floor so two readings minutes apart do not divide by a
    // near-zero span and explode the burn rate.
    let days = ((last_time - first_time).num_seconds() as f64 / 86_400.0).max(1.0);

    let avg_daily_usage = total_used / days;

    let days_until_exhaustion = if avg_daily_usage > 0.0 {
        match (
            limit_total.filter(|value| value.is_finite()),
            current_remaining.filter(|value| value.is_finite()),
        ) {
            (Some(limit), Some(remaining)) => {
                let consumed = (limit - remaining).max(0.0);
                Some(consumed / avg_daily_usage)
            }
            _ => None,
        }
    } else {
        None
    };

    Some(UsageAnalytics {
        total_used,
        avg_daily_usage,
        days_until_exhaustion,
        unit: first.unit.clone(),
    })
}

fn point_used(point: &HistoryPoint) -> Option<f64> {
    point
        .used
        .or_else(|| match (point.limit_total, point.remaining) {
            (Some(limit), Some(remaining)) if limit.is_finite() && remaining.is_finite() => {
                Some((limit - remaining).max(0.0))
            }
            _ => None,
        })
}

fn parse_time(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}
