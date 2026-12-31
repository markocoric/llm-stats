//! Cross-provider analytics built from materialized daily usage aggregates.

use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::Json;
use chrono::{Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::db::accounts;
use crate::db::daily_usage;
use crate::error::ApiError;
use crate::providers::{safe_add, safe_div};
use crate::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct AnalyticsQuery {
    /// One of `24h`, `7d`, `30d`, `90d`. Defaults to `7d`.
    #[serde(default)]
    pub range: Option<String>,
    /// Inclusive start date (`YYYY-MM-DD`) for a custom range.
    #[serde(default)]
    pub from: Option<String>,
    /// Inclusive end date (`YYYY-MM-DD`) for a custom range.
    #[serde(default)]
    pub to: Option<String>,
    /// Group breakdown by `tag` (account tag).
    #[serde(default)]
    pub group_by: Option<String>,
    /// Only include accounts with this tag (case-insensitive).
    #[serde(default)]
    pub tag: Option<String>,
}

/// Token count with an estimation flag for clients that render a "≈" marker.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TokenData {
    pub count: i64,
    pub is_estimated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DailyDataPoint {
    pub date: String,
    pub spend_usd: f64,
    pub tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    #[serde(default)]
    pub is_estimated: bool,
}

/// Usage for one independently tracked quota type.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QuotaUsage {
    pub quota_type: String,
    pub quota_label: String,
    pub usage_usd: f64,
    pub usage_tokens: i64,
    #[serde(default)]
    pub is_estimated: bool,
}

/// Usage for one provider, broken down by quota type.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderUsage {
    pub provider: String,
    pub total_usage_usd: f64,
    pub total_usage_tokens: i64,
    #[serde(default)]
    pub tokens: TokenData,
    #[serde(default)]
    pub quotas: Vec<QuotaUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderBreakdown {
    pub provider: String,
    pub spend_usd: f64,
    pub percentage: f64,
    /// Per-quota usage for providers that track more than one quota.
    #[serde(default)]
    pub quotas: Vec<QuotaUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TagBreakdown {
    pub tag: String,
    pub spend_usd: f64,
    pub percentage: f64,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct AnalyticsResponse {
    pub range: String,
    pub total_spend_usd: f64,
    pub total_tokens: i64,
    pub total_input_tokens: i64,
    pub total_output_tokens: i64,
    /// True when any token total in this response includes USD estimates.
    #[serde(default)]
    pub is_estimated: bool,
    /// Total tokens divided by total spend, or `0.0` when there is no spend.
    pub tokens_per_dollar: f64,
    pub daily_data: Vec<DailyDataPoint>,
    pub provider_breakdown: Vec<ProviderBreakdown>,
    /// Per-provider usage with its per-quota breakdown.
    #[serde(default)]
    pub provider_usage: Vec<ProviderUsage>,
    /// Spend per account tag, populated when `group_by=tag` is requested.
    #[serde(default)]
    pub tag_breakdown: Vec<TagBreakdown>,
}

pub async fn get_analytics(
    State(state): State<AppState>,
    Query(query): Query<AnalyticsQuery>,
) -> Result<Json<AnalyticsResponse>, ApiError> {
    let (range, from_date, to_date) = resolve_range(&query)?;
    let group_by_tag = match query
        .group_by
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        None => false,
        Some("tag") => true,
        Some(other) => {
            return Err(ApiError::BadRequest(format!(
                "unsupported group_by {other:?}; use tag"
            )))
        }
    };
    let tag_filter = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());

    let accounts: Vec<_> = accounts::list(&state.db, false)
        .await?
        .into_iter()
        .filter(|account| tag_filter.map_or(true, |tag| account.tag.eq_ignore_ascii_case(tag)))
        .collect();

    let mut daily_map: BTreeMap<String, DailyDataPoint> = BTreeMap::new();
    let mut provider_map: BTreeMap<String, f64> = BTreeMap::new();
    let mut provider_tokens: BTreeMap<String, i64> = BTreeMap::new();
    let mut provider_estimated: BTreeMap<String, bool> = BTreeMap::new();
    let mut provider_quotas: BTreeMap<String, BTreeMap<String, (f64, i64, bool)>> = BTreeMap::new();
    let mut tag_map: BTreeMap<String, f64> = BTreeMap::new();
    let mut total_spend = 0.0;
    let mut total_tokens = 0i64;
    let mut total_input_tokens = 0i64;
    let mut total_output_tokens = 0i64;
    let mut total_estimated = false;

    for account in &accounts {
        let records =
            daily_usage::get_daily_usage(&state.db, &account.id, &from_date, &to_date).await?;

        for record in records {
            let spend = record.effective_usage_usd();
            let entry = daily_map
                .entry(record.date.clone())
                .or_insert_with(|| DailyDataPoint {
                    date: record.date.clone(),
                    spend_usd: 0.0,
                    tokens: 0,
                    input_tokens: 0,
                    output_tokens: 0,
                    is_estimated: false,
                });
            if let Some(sum) = safe_add(entry.spend_usd, spend) {
                entry.spend_usd = sum;
            }
            let record_tokens = record.effective_tokens();
            entry.tokens = entry.tokens.saturating_add(record_tokens);
            entry.input_tokens = entry.input_tokens.saturating_add(record.input_tokens);
            entry.output_tokens = entry.output_tokens.saturating_add(record.output_tokens);
            entry.is_estimated = entry.is_estimated || record.is_estimated;

            let provider = provider_map.entry(record.provider.clone()).or_insert(0.0);
            if let Some(sum) = safe_add(*provider, spend) {
                *provider = sum;
            }
            let tokens = provider_tokens.entry(record.provider.clone()).or_insert(0);
            *tokens = tokens.saturating_add(record_tokens);
            let estimated = provider_estimated
                .entry(record.provider.clone())
                .or_insert(false);
            *estimated = *estimated || record.is_estimated;
            let quota_entry = provider_quotas
                .entry(record.provider.clone())
                .or_default()
                .entry(record.effective_quota_type().to_string())
                .or_insert((0.0, 0, false));
            if let Some(sum) = safe_add(quota_entry.0, spend) {
                quota_entry.0 = sum;
            }
            quota_entry.1 = quota_entry.1.saturating_add(record_tokens);
            quota_entry.2 = quota_entry.2 || record.is_estimated;

            if group_by_tag {
                let tag = tag_map.entry(account.tag.clone()).or_insert(0.0);
                if let Some(sum) = safe_add(*tag, spend) {
                    *tag = sum;
                }
            }

            if let Some(sum) = safe_add(total_spend, spend) {
                total_spend = sum;
            }
            total_tokens = total_tokens.saturating_add(record_tokens);
            total_input_tokens = total_input_tokens.saturating_add(record.input_tokens);
            total_output_tokens = total_output_tokens.saturating_add(record.output_tokens);
            total_estimated = total_estimated || record.is_estimated;
        }
    }

    let daily_data: Vec<DailyDataPoint> = daily_map.into_values().collect();

    let mut provider_usage: Vec<ProviderUsage> = provider_map
        .iter()
        .map(|(provider, spend)| {
            let count = provider_tokens.get(provider).copied().unwrap_or(0);
            let is_estimated = provider_estimated.get(provider).copied().unwrap_or(false);
            ProviderUsage {
                provider: provider.clone(),
                total_usage_usd: *spend,
                total_usage_tokens: count,
                tokens: TokenData {
                    count,
                    is_estimated,
                },
                quotas: build_quota_usage(provider_quotas.get(provider)),
            }
        })
        .collect();
    provider_usage.sort_by(|left, right| {
        right
            .total_usage_usd
            .total_cmp(&left.total_usage_usd)
            .then_with(|| left.provider.cmp(&right.provider))
    });

    let mut provider_breakdown: Vec<ProviderBreakdown> = provider_map
        .into_iter()
        .map(|(provider, spend)| {
            let quotas = build_quota_usage(provider_quotas.get(&provider));
            ProviderBreakdown {
                provider,
                spend_usd: spend,
                percentage: if total_spend > 0.0 && total_spend.is_finite() {
                    (spend / total_spend) * 100.0
                } else {
                    0.0
                },
                quotas,
            }
        })
        .collect();
    provider_breakdown.sort_by(|left, right| {
        right
            .spend_usd
            .total_cmp(&left.spend_usd)
            .then_with(|| left.provider.cmp(&right.provider))
    });

    let mut tag_breakdown: Vec<TagBreakdown> = if group_by_tag {
        tag_map
            .into_iter()
            .map(|(tag, spend)| TagBreakdown {
                tag,
                spend_usd: spend,
                percentage: if total_spend > 0.0 && total_spend.is_finite() {
                    (spend / total_spend) * 100.0
                } else {
                    0.0
                },
            })
            .collect()
    } else {
        Vec::new()
    };
    tag_breakdown.sort_by(|left, right| {
        right
            .spend_usd
            .total_cmp(&left.spend_usd)
            .then_with(|| left.tag.cmp(&right.tag))
    });

    let tokens_per_dollar = safe_div(total_tokens as f64, total_spend).unwrap_or(0.0);

    Ok(Json(AnalyticsResponse {
        range,
        total_spend_usd: total_spend,
        total_tokens,
        total_input_tokens,
        total_output_tokens,
        is_estimated: total_estimated,
        tokens_per_dollar,
        daily_data,
        provider_breakdown,
        provider_usage,
        tag_breakdown,
    }))
}

fn build_quota_usage(quotas: Option<&BTreeMap<String, (f64, i64, bool)>>) -> Vec<QuotaUsage> {
    let mut entries: Vec<QuotaUsage> = quotas
        .into_iter()
        .flat_map(|map| map.iter())
        .filter(|(_, (spend, tokens, _))| *spend > 0.0 || *tokens > 0)
        .map(|(quota_type, (spend, tokens, is_estimated))| QuotaUsage {
            quota_type: quota_type.clone(),
            quota_label: crate::providers::quota_label(quota_type),
            usage_usd: *spend,
            usage_tokens: *tokens,
            is_estimated: *is_estimated,
        })
        .collect();
    entries.sort_by(|left, right| {
        quota_rank(&left.quota_type)
            .cmp(&quota_rank(&right.quota_type))
            .then_with(|| left.quota_type.cmp(&right.quota_type))
    });
    entries
}

fn quota_rank(quota_type: &str) -> u8 {
    match quota_type {
        "primary" => 0,
        "api_budget" => 1,
        "vibe_budget" => 2,
        "session" => 3,
        "weekly" => 4,
        _ => 5,
    }
}

/// Resolves the requested query into a label plus an inclusive date window.
fn resolve_range(query: &AnalyticsQuery) -> Result<(String, String, String), ApiError> {
    let from = query
        .from
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let to = query
        .to
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());

    match (from, to) {
        (Some(from), Some(to)) => {
            let start = parse_date(from)?;
            let end = parse_date(to)?;
            if start > end {
                return Err(ApiError::BadRequest(
                    "from must not be after to".to_string(),
                ));
            }
            Ok((
                "custom".to_string(),
                start.format("%Y-%m-%d").to_string(),
                end.format("%Y-%m-%d").to_string(),
            ))
        }
        (Some(_), None) | (None, Some(_)) => Err(ApiError::BadRequest(
            "both from and to are required for a custom range".to_string(),
        )),
        (None, None) => {
            let range = query
                .range
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("7d");
            let today = Utc::now().date_naive();
            let days = match range {
                "24h" => 0,
                "7d" => 6,
                "30d" => 29,
                "90d" => 89,
                _ => return Err(ApiError::BadRequest(format!("invalid range {range:?}"))),
            };
            let start = today
                .checked_sub_signed(Duration::days(days))
                .ok_or_else(|| ApiError::BadRequest("range is out of bounds".to_string()))?;
            Ok((
                range.to_string(),
                start.format("%Y-%m-%d").to_string(),
                today.format("%Y-%m-%d").to_string(),
            ))
        }
    }
}

fn parse_date(raw: &str) -> Result<NaiveDate, ApiError> {
    NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .map_err(|_| ApiError::BadRequest(format!("invalid date {raw:?}; expected YYYY-MM-DD")))
}
