//! Snapshot repository (time-series of normalized provider readings).

use std::collections::HashMap;

use libsql::params;

use super::{Database, DbError};

pub const STATUS_OK: &str = "ok";
pub const STATUS_ERROR: &str = "error";

const SNAPSHOT_COLUMNS: &str = "id, account_id, fetched_at, status, error_message, unit, \
     remaining, limit_total, used, secondary_balance, secondary_label, reset_at, \
     usage_24h_usd, usage_24h_tokens, rate_limit_remaining, rate_limit_limit, \
     rate_limit_reset, rate_limit_remaining_requests, rate_limit_limit_requests, \
     rate_limit_remaining_tokens, rate_limit_limit_tokens, raw_json";

/// A persisted, normalized provider reading.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub id: i64,
    pub account_id: String,
    pub fetched_at: String,
    pub status: String,
    pub error_message: Option<String>,
    pub unit: String,
    pub remaining: Option<f64>,
    pub limit_total: Option<f64>,
    pub used: Option<f64>,
    pub secondary_balance: Option<f64>,
    pub secondary_label: Option<String>,
    pub reset_at: Option<String>,
    pub usage_24h_usd: Option<f64>,
    pub usage_24h_tokens: Option<i64>,
    pub rate_limit_remaining: Option<i64>,
    pub rate_limit_limit: Option<i64>,
    pub rate_limit_reset: Option<i64>,
    pub rate_limit_remaining_requests: Option<i64>,
    pub rate_limit_limit_requests: Option<i64>,
    pub rate_limit_remaining_tokens: Option<i64>,
    pub rate_limit_limit_tokens: Option<i64>,
    pub raw_json: String,
}

impl Snapshot {
    pub fn is_ok(&self) -> bool {
        self.status == STATUS_OK
    }
}

/// Fields required to append a snapshot.
#[derive(Debug, Clone)]
pub struct NewSnapshot {
    pub account_id: String,
    pub fetched_at: String,
    pub status: String,
    pub error_message: Option<String>,
    pub unit: String,
    pub remaining: Option<f64>,
    pub limit_total: Option<f64>,
    pub used: Option<f64>,
    pub secondary_balance: Option<f64>,
    pub secondary_label: Option<String>,
    pub reset_at: Option<String>,
    pub usage_24h_usd: Option<f64>,
    pub usage_24h_tokens: Option<i64>,
    pub rate_limit_remaining: Option<i64>,
    pub rate_limit_limit: Option<i64>,
    pub rate_limit_reset: Option<i64>,
    pub rate_limit_remaining_requests: Option<i64>,
    pub rate_limit_limit_requests: Option<i64>,
    pub rate_limit_remaining_tokens: Option<i64>,
    pub rate_limit_limit_tokens: Option<i64>,
    pub raw_json: String,
}

pub async fn insert(db: &Database, snapshot: &NewSnapshot) -> Result<(), DbError> {
    db.conn()
        .execute(
            "INSERT INTO snapshots \
             (account_id, fetched_at, status, error_message, unit, remaining, limit_total, used, \
              secondary_balance, secondary_label, reset_at, usage_24h_usd, usage_24h_tokens, \
              rate_limit_remaining, rate_limit_limit, rate_limit_reset, \
              rate_limit_remaining_requests, rate_limit_limit_requests, \
              rate_limit_remaining_tokens, rate_limit_limit_tokens, raw_json) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                snapshot.account_id.clone(),
                snapshot.fetched_at.clone(),
                snapshot.status.clone(),
                snapshot.error_message.clone(),
                snapshot.unit.clone(),
                snapshot.remaining,
                snapshot.limit_total,
                snapshot.used,
                snapshot.secondary_balance,
                snapshot.secondary_label.clone(),
                snapshot.reset_at.clone(),
                snapshot.usage_24h_usd,
                snapshot.usage_24h_tokens,
                snapshot.rate_limit_remaining,
                snapshot.rate_limit_limit,
                snapshot.rate_limit_reset,
                snapshot.rate_limit_remaining_requests,
                snapshot.rate_limit_limit_requests,
                snapshot.rate_limit_remaining_tokens,
                snapshot.rate_limit_limit_tokens,
                snapshot.raw_json.clone(),
            ],
        )
        .await?;
    Ok(())
}

/// Returns the newest snapshot for every account that has one.
pub async fn latest_all(db: &Database) -> Result<HashMap<String, Snapshot>, DbError> {
    let sql = format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM ( \
            SELECT {SNAPSHOT_COLUMNS}, \
                   ROW_NUMBER() OVER (PARTITION BY account_id ORDER BY fetched_at DESC, id DESC) AS rn \
            FROM snapshots \
         ) WHERE rn = 1"
    );

    let mut rows = db.conn().query(&sql, ()).await?;
    let mut latest = HashMap::new();
    while let Some(row) = rows.next().await? {
        let snapshot = row_to_snapshot(&row)?;
        latest.insert(snapshot.account_id.clone(), snapshot);
    }
    Ok(latest)
}

/// Returns the newest snapshot for a single account.
pub async fn latest_for_account(
    db: &Database,
    account_id: &str,
) -> Result<Option<Snapshot>, DbError> {
    let sql = format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM snapshots \
         WHERE account_id = ? ORDER BY fetched_at DESC, id DESC LIMIT 1"
    );
    let mut rows = db
        .conn()
        .query(&sql, params![account_id.to_string()])
        .await?;
    match rows.next().await? {
        Some(row) => Ok(Some(row_to_snapshot(&row)?)),
        None => Ok(None),
    }
}

/// Returns every snapshot for one account, oldest first.
pub async fn for_account(db: &Database, account_id: &str) -> Result<Vec<Snapshot>, DbError> {
    let sql = format!(
        "SELECT {SNAPSHOT_COLUMNS} FROM snapshots \
         WHERE account_id = ? ORDER BY fetched_at ASC, id ASC"
    );
    let mut rows = db
        .conn()
        .query(&sql, params![account_id.to_string()])
        .await?;
    let mut snapshots = Vec::new();
    while let Some(row) = rows.next().await? {
        snapshots.push(row_to_snapshot(&row)?);
    }
    Ok(snapshots)
}

/// Updates the stored `usage_24h_usd` of one snapshot (used by backfills).
pub async fn update_usage(db: &Database, id: i64, usage_24h_usd: f64) -> Result<(), DbError> {
    db.conn()
        .execute(
            "UPDATE snapshots SET usage_24h_usd = ? WHERE id = ?",
            params![usage_24h_usd, id],
        )
        .await?;
    Ok(())
}

/// Downsampling resolution for history queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    /// Every stored snapshot (24h view).
    Raw,
    /// One point per UTC hour (7d view).
    Hour,
    /// One point per 6-hour quarter-day (30d view).
    SixHours,
}

impl Bucket {
    /// SQL window partition for this resolution, or `None` for raw rows.
    fn partition(self) -> Option<&'static str> {
        match self {
            Self::Raw => None,
            Self::Hour => Some("strftime('%Y-%m-%dT%H', fetched_at)"),
            Self::SixHours => Some(
                "strftime('%Y-%m-%d', fetched_at), \
                 CAST(strftime('%H', fetched_at) AS INTEGER) / 6",
            ),
        }
    }
}

/// Returns snapshots for one account at or after `since`, oldest first.
///
/// Non-raw buckets keep the newest snapshot inside each bucket so the chart
/// reflects the latest reading rather than an average.
pub async fn history(
    db: &Database,
    account_id: &str,
    since: &str,
    bucket: Bucket,
    limit: i64,
) -> Result<Vec<Snapshot>, DbError> {
    let sql = match bucket.partition() {
        None => format!(
            "SELECT {SNAPSHOT_COLUMNS} FROM snapshots \
             WHERE account_id = ? AND fetched_at >= ? \
             ORDER BY fetched_at ASC, id ASC LIMIT ?"
        ),
        Some(partition) => format!(
            "SELECT {SNAPSHOT_COLUMNS} FROM ( \
                SELECT {SNAPSHOT_COLUMNS}, \
                       ROW_NUMBER() OVER ( \
                           PARTITION BY {partition} \
                           ORDER BY fetched_at DESC, id DESC \
                       ) AS rn \
                FROM snapshots \
                WHERE account_id = ? AND fetched_at >= ? \
             ) WHERE rn = 1 ORDER BY fetched_at ASC, id ASC LIMIT ?"
        ),
    };

    let mut rows = db
        .conn()
        .query(
            &sql,
            params![account_id.to_string(), since.to_string(), limit],
        )
        .await?;

    let mut snapshots = Vec::new();
    while let Some(row) = rows.next().await? {
        snapshots.push(row_to_snapshot(&row)?);
    }
    Ok(snapshots)
}

/// Deletes snapshots older than `cutoff` and returns roughly how many were removed.
pub async fn prune_before(db: &Database, cutoff: &str) -> Result<u64, DbError> {
    let affected = db
        .conn()
        .execute(
            "DELETE FROM snapshots WHERE fetched_at < ?",
            params![cutoff.to_string()],
        )
        .await?;
    // `execute` already reports the number of affected rows.
    Ok(affected)
}

fn row_to_snapshot(row: &libsql::Row) -> Result<Snapshot, DbError> {
    Ok(Snapshot {
        id: row.get(0)?,
        account_id: row.get(1)?,
        fetched_at: row.get(2)?,
        status: row.get(3)?,
        error_message: row.get(4)?,
        unit: row.get(5)?,
        remaining: row.get(6)?,
        limit_total: row.get(7)?,
        used: row.get(8)?,
        secondary_balance: row.get(9)?,
        secondary_label: row.get(10)?,
        reset_at: row.get(11)?,
        usage_24h_usd: row.get(12)?,
        usage_24h_tokens: row.get(13)?,
        rate_limit_remaining: row.get(14)?,
        rate_limit_limit: row.get(15)?,
        rate_limit_reset: row.get(16)?,
        rate_limit_remaining_requests: row.get(17)?,
        rate_limit_limit_requests: row.get(18)?,
        rate_limit_remaining_tokens: row.get(19)?,
        rate_limit_limit_tokens: row.get(20)?,
        raw_json: row.get(21)?,
    })
}
