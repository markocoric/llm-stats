//! Reference price history repository.

use libsql::params;

use super::{Database, DbError};

const PRICING_HISTORY_COLUMNS: &str =
    "id, provider, avg_input_price, avg_output_price, recorded_at";

/// One recorded reference price for a provider.
#[derive(Debug, Clone, PartialEq)]
pub struct PricingHistoryRecord {
    pub id: i64,
    pub provider: String,
    pub avg_input_price: f64,
    pub avg_output_price: f64,
    pub recorded_at: i64,
}

/// Stores one reference price snapshot for a provider.
pub async fn record_snapshot(
    db: &Database,
    provider: &str,
    avg_input_price: f64,
    avg_output_price: f64,
    recorded_at: i64,
) -> Result<(), DbError> {
    db.conn()
        .execute(
            "INSERT INTO pricing_history \
             (provider, avg_input_price, avg_output_price, recorded_at) \
             VALUES (?, ?, ?, ?)",
            params![
                provider.to_string(),
                avg_input_price,
                avg_output_price,
                recorded_at,
            ],
        )
        .await?;
    Ok(())
}

/// Returns recorded prices for a provider, oldest first. When `since` is set,
/// only rows with `recorded_at >= since` are returned.
pub async fn get_history(
    db: &Database,
    provider: &str,
    since: Option<i64>,
) -> Result<Vec<PricingHistoryRecord>, DbError> {
    let sql = match since {
        Some(_) => format!(
            "SELECT {PRICING_HISTORY_COLUMNS} FROM pricing_history \
             WHERE provider = ? AND recorded_at >= ? \
             ORDER BY recorded_at ASC, id ASC"
        ),
        None => format!(
            "SELECT {PRICING_HISTORY_COLUMNS} FROM pricing_history \
             WHERE provider = ? \
             ORDER BY recorded_at ASC, id ASC"
        ),
    };

    let mut rows = match since {
        Some(since) => {
            db.conn()
                .query(&sql, params![provider.to_string(), since])
                .await?
        }
        None => db.conn().query(&sql, params![provider.to_string()]).await?,
    };

    let mut records = Vec::new();
    while let Some(row) = rows.next().await? {
        records.push(PricingHistoryRecord {
            id: row.get(0)?,
            provider: row.get(1)?,
            avg_input_price: row.get(2)?,
            avg_output_price: row.get(3)?,
            recorded_at: row.get(4)?,
        });
    }
    Ok(records)
}
