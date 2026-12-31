//! Server-side model breakdown (Phase 5).
//!
//! Filtering, ordering and share percentages used to be computed on each
//! client from `SnapshotView::model_usage`. The server now derives the ready
//! to render list once and sends it as `SnapshotView::model_breakdown`; clients
//! fall back to their local calculation when the field is absent or empty.

use serde::Serialize;

use crate::providers::ModelUsage;

/// One row of a provider's per-model usage breakdown.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelBreakdownItem {
    pub model_name: String,
    pub usage: f64,
    pub unit: String,
    /// Share of the combined usage, in the `0.0..=100.0` range.
    pub share_percentage: f64,
}

/// Builds a sorted, percentage-annotated breakdown from raw model usage.
///
/// Entries with non-positive or non-finite usage are dropped. The rest are
/// ordered from most to least used and each row carries its share of the
/// combined usage. An empty or all-zero input yields an empty list so the
/// client can render its "not available" state.
pub fn calculate_model_breakdown(models: &[ModelUsage]) -> Vec<ModelBreakdownItem> {
    let mut sorted: Vec<&ModelUsage> = models
        .iter()
        .filter(|model| model.usage.is_finite() && model.usage > 0.0)
        .collect();
    if sorted.is_empty() {
        return Vec::new();
    }

    sorted.sort_by(|left, right| {
        right
            .usage
            .partial_cmp(&left.usage)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let total: f64 = sorted.iter().map(|model| model.usage).sum();
    if !total.is_finite() || total <= 0.0 {
        return Vec::new();
    }

    sorted
        .into_iter()
        .map(|model| ModelBreakdownItem {
            model_name: model.model_name.clone(),
            usage: model.usage,
            unit: model.unit.as_str().to_string(),
            share_percentage: (model.usage / total) * 100.0,
        })
        .collect()
}
