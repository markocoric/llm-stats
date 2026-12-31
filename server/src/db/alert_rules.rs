//! Alert rule repository.

use libsql::params;
use serde::{Deserialize, Serialize};

use super::{Database, DbError};

const RULE_COLUMNS: &str = "id, account_id, rule_type, threshold, enabled, last_triggered_at";

fn default_enabled() -> bool {
    true
}

/// A per-account alert rule stored on the server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AlertRule {
    #[serde(default)]
    pub id: String,
    pub account_id: String,
    /// One of `percent_threshold`, `quota_exhausted` or `budget_exceeded`.
    pub rule_type: String,
    pub threshold: f64,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub last_triggered_at: Option<i64>,
}

/// Returns all enabled rules for one account.
pub async fn list_rules(db: &Database, account_id: &str) -> Result<Vec<AlertRule>, DbError> {
    let sql = format!(
        "SELECT {RULE_COLUMNS} FROM alert_rules \
         WHERE account_id = ? AND enabled = 1 ORDER BY id ASC"
    );
    let mut rows = db
        .conn()
        .query(&sql, params![account_id.to_string()])
        .await?;
    let mut rules = Vec::new();
    while let Some(row) = rows.next().await? {
        rules.push(row_to_rule(&row)?);
    }
    Ok(rules)
}

/// Returns every rule regardless of account or enabled state.
pub async fn list_all_rules(db: &Database) -> Result<Vec<AlertRule>, DbError> {
    let sql = format!("SELECT {RULE_COLUMNS} FROM alert_rules ORDER BY account_id ASC, id ASC");
    let mut rows = db.conn().query(&sql, ()).await?;
    let mut rules = Vec::new();
    while let Some(row) = rows.next().await? {
        rules.push(row_to_rule(&row)?);
    }
    Ok(rules)
}

pub async fn upsert_rule(db: &Database, rule: &AlertRule) -> Result<(), DbError> {
    db.conn()
        .execute(
            "INSERT OR REPLACE INTO alert_rules \
             (id, account_id, rule_type, threshold, enabled, last_triggered_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
            params![
                rule.id.clone(),
                rule.account_id.clone(),
                rule.rule_type.clone(),
                rule.threshold,
                if rule.enabled { 1_i64 } else { 0_i64 },
                rule.last_triggered_at,
            ],
        )
        .await?;
    Ok(())
}

pub async fn delete_rule(db: &Database, id: &str) -> Result<(), DbError> {
    db.conn()
        .execute(
            "DELETE FROM alert_rules WHERE id = ?",
            params![id.to_string()],
        )
        .await?;
    Ok(())
}

pub async fn update_last_triggered(db: &Database, id: &str, timestamp: i64) -> Result<(), DbError> {
    db.conn()
        .execute(
            "UPDATE alert_rules SET last_triggered_at = ? WHERE id = ?",
            params![timestamp, id.to_string()],
        )
        .await?;
    Ok(())
}

fn row_to_rule(row: &libsql::Row) -> Result<AlertRule, DbError> {
    Ok(AlertRule {
        id: row.get(0)?,
        account_id: row.get(1)?,
        rule_type: row.get(2)?,
        threshold: row.get(3)?,
        enabled: row.get::<i64>(4)? != 0,
        last_triggered_at: row.get(5)?,
    })
}
