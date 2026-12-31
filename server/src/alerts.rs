//! Server-side alert evaluation (Phase 2).
//!
//! Rules are stored per account in `alert_rules`. Evaluation happens after a
//! snapshot is persisted (poller) and when a summary is built. The poller path
//! applies the 24-hour cooldown and records `last_triggered_at`; the summary
//! path is read-only so a rule that fired during the last poll is still
//! reported to clients as active.

use serde::{Deserialize, Serialize};

use crate::db::alert_rules::{self, AlertRule};
use crate::db::snapshots::Snapshot;
use crate::db::{Database, DbError};
use crate::providers::NormalizedSnapshot;

/// Cooldown between two triggers of the same rule.
pub const COOLDOWN_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// A rule whose condition currently holds, ready for the summary response.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ActiveAlert {
    pub rule_id: String,
    pub account_id: String,
    pub rule_type: String,
    pub threshold: f64,
    pub current_value: f64,
    pub message: String,
}

/// Evaluates one normalized reading for an account, applying the cooldown.
pub async fn evaluate_alerts(
    db: &Database,
    account_id: &str,
    snapshot: &NormalizedSnapshot,
) -> Result<Vec<ActiveAlert>, DbError> {
    evaluate(
        db,
        account_id,
        snapshot.remaining,
        snapshot.limit_total,
        true,
    )
    .await
}

/// Reports rules currently firing for a stored snapshot without consuming the
/// cooldown. Used by `GET /summary` so active alerts remain visible between
/// poll cycles.
pub async fn active_alerts_for_snapshot(
    db: &Database,
    account_id: &str,
    snapshot: &Snapshot,
) -> Result<Vec<ActiveAlert>, DbError> {
    if !snapshot.is_ok() {
        return Ok(Vec::new());
    }
    evaluate(
        db,
        account_id,
        snapshot.remaining,
        snapshot.limit_total,
        false,
    )
    .await
}

async fn evaluate(
    db: &Database,
    account_id: &str,
    remaining: Option<f64>,
    limit_total: Option<f64>,
    apply_cooldown: bool,
) -> Result<Vec<ActiveAlert>, DbError> {
    let rules = alert_rules::list_rules(db, account_id).await?;
    let now = chrono::Utc::now().timestamp_millis();
    let mut alerts = Vec::new();

    for rule in rules {
        if apply_cooldown {
            if let Some(last_triggered) = rule.last_triggered_at {
                if now.saturating_sub(last_triggered) < COOLDOWN_MILLIS {
                    continue;
                }
            }
        }

        if !rule.threshold.is_finite() {
            continue;
        }

        let current_value = match rule.rule_type.as_str() {
            "percent_threshold" => match percentage(remaining, limit_total) {
                Some(percent) if percent <= rule.threshold => remaining.unwrap_or(0.0),
                _ => continue,
            },
            "quota_exhausted" => match remaining.filter(|value| value.is_finite()) {
                Some(value) if value <= 0.0 => value,
                _ => continue,
            },
            _ => continue,
        };

        alerts.push(ActiveAlert {
            rule_id: rule.id.clone(),
            account_id: account_id.to_string(),
            rule_type: rule.rule_type.clone(),
            threshold: rule.threshold,
            current_value,
            message: format_alert_message(&rule, remaining, limit_total),
        });

        if apply_cooldown {
            alert_rules::update_last_triggered(db, &rule.id, now).await?;
        }
    }

    Ok(alerts)
}

fn percentage(remaining: Option<f64>, limit_total: Option<f64>) -> Option<f64> {
    let remaining = remaining.filter(|value| value.is_finite())?;
    let limit = limit_total.filter(|value| value.is_finite())?;
    if limit <= 0.0 {
        return None;
    }
    Some((remaining / limit) * 100.0)
}

fn format_alert_message(
    rule: &AlertRule,
    remaining: Option<f64>,
    limit_total: Option<f64>,
) -> String {
    match rule.rule_type.as_str() {
        "percent_threshold" => match percentage(remaining, limit_total) {
            Some(percent) => format!("Quota at {percent:.1}% (threshold: {}%)", rule.threshold),
            None => "Quota threshold reached".to_string(),
        },
        "quota_exhausted" => "Quota exhausted".to_string(),
        _ => "Unknown alert".to_string(),
    }
}
