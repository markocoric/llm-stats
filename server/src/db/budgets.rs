//! Spending budget repository.

use libsql::params;
use serde::{Deserialize, Serialize};

use super::{Database, DbError};

const BUDGET_COLUMNS: &str = "id, provider, amount, currency, start_balance, created_at";

fn default_currency() -> String {
    "USD".to_string()
}

/// A per-provider spending budget stored on the server.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Budget {
    #[serde(default)]
    pub id: String,
    pub provider: String,
    pub amount: f64,
    #[serde(default = "default_currency")]
    pub currency: String,
    #[serde(default)]
    pub start_balance: Option<f64>,
    #[serde(default)]
    pub created_at: i64,
}

/// Returns every stored budget, ordered by provider then creation time.
pub async fn list_all(db: &Database) -> Result<Vec<Budget>, DbError> {
    let sql = format!("SELECT {BUDGET_COLUMNS} FROM budgets ORDER BY provider ASC, created_at ASC");
    let mut rows = db.conn().query(&sql, ()).await?;
    let mut budgets = Vec::new();
    while let Some(row) = rows.next().await? {
        budgets.push(row_to_budget(&row)?);
    }
    Ok(budgets)
}

/// Inserts a budget or replaces the existing row with the same id.
pub async fn upsert(db: &Database, budget: &Budget) -> Result<(), DbError> {
    db.conn()
        .execute(
            "INSERT OR REPLACE INTO budgets \
             (id, provider, amount, currency, start_balance, created_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
            params![
                budget.id.clone(),
                budget.provider.clone(),
                budget.amount,
                budget.currency.clone(),
                budget.start_balance,
                budget.created_at,
            ],
        )
        .await?;
    Ok(())
}

/// Deletes the budget with the given id. Missing ids are a no-op.
pub async fn delete(db: &Database, id: &str) -> Result<(), DbError> {
    db.conn()
        .execute("DELETE FROM budgets WHERE id = ?", params![id.to_string()])
        .await?;
    Ok(())
}

fn row_to_budget(row: &libsql::Row) -> Result<Budget, DbError> {
    Ok(Budget {
        id: row.get(0)?,
        provider: row.get(1)?,
        amount: row.get(2)?,
        currency: row.get(3)?,
        start_balance: row.get(4)?,
        created_at: row.get(5)?,
    })
}
