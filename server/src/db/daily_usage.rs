//! Materialized daily usage aggregates.

use chrono::Utc;
use libsql::params;

use super::{Database, DbError};

const DAILY_USAGE_COLUMNS: &str = "id, account_id, provider, date, max_usage_24h_usd, \
     total_usage_usd, max_usage_24h_tokens, input_tokens, output_tokens, snapshot_count, \
     created_at";

/// One materialized day of usage for an account.
#[derive(Debug, Clone)]
pub struct DailyUsage {
    pub id: String,
    pub account_id: String,
    pub provider: String,
    pub date: String,
    pub max_usage_24h_usd: f64,
    /// Sum of every positive drop in remaining quota observed during the day.
    pub total_usage_usd: f64,
    pub max_usage_24h_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub snapshot_count: i64,
    pub created_at: i64,
}

impl DailyUsage {
    /// Spend for the day, preferring the cumulative total and falling back to
    /// the legacy max reading for rows written before the total was tracked.
    pub fn effective_usage_usd(&self) -> f64 {
        if self.total_usage_usd > 0.0 {
            self.total_usage_usd
        } else {
            self.max_usage_24h_usd
        }
    }
}

/// Incrementally upserts today's aggregate using the maximum observed reading.
pub async fn upsert_daily_usage(
    db: &Database,
    account_id: &str,
    provider: &str,
    usage_24h_usd: Option<f64>,
    usage_24h_tokens: Option<i64>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
) -> Result<(), DbError> {
    let today = Utc::now().format("%Y-%m-%d").to_string();
    upsert_daily_usage_for_date(
        db,
        account_id,
        provider,
        &today,
        usage_24h_usd,
        usage_24h_tokens,
        input_tokens,
        output_tokens,
    )
    .await
}

/// Upserts an aggregate for an explicit UTC date (`YYYY-MM-DD`).
///
/// Exposed separately so backfills and tests do not have to depend on the
/// current wall clock.
#[allow(clippy::too_many_arguments)]
pub async fn upsert_daily_usage_for_date(
    db: &Database,
    account_id: &str,
    provider: &str,
    date: &str,
    usage_24h_usd: Option<f64>,
    usage_24h_tokens: Option<i64>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
) -> Result<(), DbError> {
    let now = Utc::now().timestamp_millis();
    let usage_usd = usage_24h_usd
        .filter(|value| value.is_finite())
        .unwrap_or(0.0);
    let usage_tokens = usage_24h_tokens.unwrap_or(0);
    // Providers without an explicit split report the whole total in
    // `output_tokens`, so input + output still equals the total.
    let split_input = input_tokens.unwrap_or(0).max(0);
    let split_output = match (input_tokens, output_tokens) {
        (_, Some(output)) => output.max(0),
        (Some(_), None) => 0,
        (None, None) => usage_tokens.max(0),
    };

    db.conn()
        .execute(
            "INSERT INTO daily_usage \
             (id, account_id, provider, date, max_usage_24h_usd, max_usage_24h_tokens, \
              input_tokens, output_tokens, snapshot_count, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, ?) \
             ON CONFLICT(account_id, date) DO UPDATE SET \
                provider = excluded.provider, \
                max_usage_24h_usd = MAX(daily_usage.max_usage_24h_usd, excluded.max_usage_24h_usd), \
                max_usage_24h_tokens = MAX(daily_usage.max_usage_24h_tokens, excluded.max_usage_24h_tokens), \
                input_tokens = daily_usage.input_tokens + COALESCE(excluded.input_tokens, 0), \
                output_tokens = daily_usage.output_tokens + COALESCE(excluded.output_tokens, 0), \
                snapshot_count = daily_usage.snapshot_count + 1",
            params![
                format!("{account_id}-{date}"),
                account_id.to_string(),
                provider.to_string(),
                date.to_string(),
                usage_usd,
                usage_tokens,
                split_input,
                split_output,
                now,
            ],
        )
        .await?;

    Ok(())
}

/// Adds a positive usage delta to today's cumulative total.
pub async fn increment_total_usage(
    db: &Database,
    account_id: &str,
    provider: &str,
    usage_usd: f64,
) -> Result<(), DbError> {
    let today = Utc::now().format("%Y-%m-%d").to_string();
    increment_total_usage_for_date(db, account_id, provider, &today, usage_usd).await
}

/// Adds a positive usage delta to the cumulative total for an explicit date.
///
/// Non-finite or non-positive values are ignored so a reset (or a bad reading)
/// never lowers the total.
pub async fn increment_total_usage_for_date(
    db: &Database,
    account_id: &str,
    provider: &str,
    date: &str,
    usage_usd: f64,
) -> Result<(), DbError> {
    if !usage_usd.is_finite() || usage_usd <= 0.0 {
        return Ok(());
    }
    let now = Utc::now().timestamp_millis();
    db.conn()
        .execute(
            "INSERT INTO daily_usage \
             (id, account_id, provider, date, total_usage_usd, created_at) \
             VALUES (?, ?, ?, ?, ?, ?) \
             ON CONFLICT(account_id, date) DO UPDATE SET \
                provider = excluded.provider, \
                total_usage_usd = COALESCE(daily_usage.total_usage_usd, 0) \
                    + excluded.total_usage_usd",
            params![
                format!("{account_id}-{date}"),
                account_id.to_string(),
                provider.to_string(),
                date.to_string(),
                usage_usd,
                now,
            ],
        )
        .await?;
    Ok(())
}

/// Replaces the cumulative total for an explicit date (used by the backfill).
pub async fn set_total_usage_for_date(
    db: &Database,
    account_id: &str,
    provider: &str,
    date: &str,
    total_usage_usd: f64,
) -> Result<(), DbError> {
    let total = if total_usage_usd.is_finite() && total_usage_usd > 0.0 {
        total_usage_usd
    } else {
        0.0
    };
    let now = Utc::now().timestamp_millis();
    db.conn()
        .execute(
            "INSERT INTO daily_usage \
             (id, account_id, provider, date, total_usage_usd, created_at) \
             VALUES (?, ?, ?, ?, ?, ?) \
             ON CONFLICT(account_id, date) DO UPDATE SET \
                provider = excluded.provider, \
                total_usage_usd = excluded.total_usage_usd",
            params![
                format!("{account_id}-{date}"),
                account_id.to_string(),
                provider.to_string(),
                date.to_string(),
                total,
                now,
            ],
        )
        .await?;
    Ok(())
}

/// Returns daily aggregates for every account in an inclusive date range,
/// oldest first.
pub async fn get_daily_usage_between(
    db: &Database,
    from_date: &str,
    to_date: &str,
) -> Result<Vec<DailyUsage>, DbError> {
    let sql = format!(
        "SELECT {DAILY_USAGE_COLUMNS} FROM daily_usage \
         WHERE date >= ? AND date <= ? \
         ORDER BY date ASC, provider ASC"
    );
    let mut rows = db
        .conn()
        .query(&sql, params![from_date.to_string(), to_date.to_string()])
        .await?;

    let mut result = Vec::new();
    while let Some(row) = rows.next().await? {
        result.push(DailyUsage {
            id: row.get(0)?,
            account_id: row.get(1)?,
            provider: row.get(2)?,
            date: row.get(3)?,
            max_usage_24h_usd: row.get(4)?,
            total_usage_usd: row.get(5)?,
            max_usage_24h_tokens: row.get(6)?,
            input_tokens: row.get(7)?,
            output_tokens: row.get(8)?,
            snapshot_count: row.get(9)?,
            created_at: row.get(10)?,
        });
    }

    Ok(result)
}

/// Returns daily aggregates for one account in an inclusive date range, oldest first.
pub async fn get_daily_usage(
    db: &Database,
    account_id: &str,
    from_date: &str,
    to_date: &str,
) -> Result<Vec<DailyUsage>, DbError> {
    let sql = format!(
        "SELECT {DAILY_USAGE_COLUMNS} FROM daily_usage \
         WHERE account_id = ? AND date >= ? AND date <= ? \
         ORDER BY date ASC"
    );
    let mut rows = db
        .conn()
        .query(
            &sql,
            params![
                account_id.to_string(),
                from_date.to_string(),
                to_date.to_string()
            ],
        )
        .await?;

    let mut result = Vec::new();
    while let Some(row) = rows.next().await? {
        result.push(DailyUsage {
            id: row.get(0)?,
            account_id: row.get(1)?,
            provider: row.get(2)?,
            date: row.get(3)?,
            max_usage_24h_usd: row.get(4)?,
            total_usage_usd: row.get(5)?,
            max_usage_24h_tokens: row.get(6)?,
            input_tokens: row.get(7)?,
            output_tokens: row.get(8)?,
            snapshot_count: row.get(9)?,
            created_at: row.get(10)?,
        });
    }

    Ok(result)
}
