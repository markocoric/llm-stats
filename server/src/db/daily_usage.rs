//! Materialized daily usage aggregates.

use chrono::Utc;
use libsql::params;

use super::{Database, DbError};

const DAILY_USAGE_COLUMNS: &str = "id, account_id, provider, date, quota_type, \
     max_usage_24h_usd, total_usage_usd, max_usage_24h_tokens, total_tokens, input_tokens, \
     output_tokens, snapshot_count, is_estimated, created_at";

/// Quota type used for rows written before per-quota tracking existed.
pub const PRIMARY_QUOTA_TYPE: &str = "primary";

/// One materialized day of usage for an account and quota type.
#[derive(Debug, Clone)]
pub struct DailyUsage {
    pub id: String,
    pub account_id: String,
    pub provider: String,
    pub date: String,
    /// `"primary"`, `"api_budget"`, `"vibe_budget"`, `"session"`, `"weekly"`, …
    pub quota_type: Option<String>,
    pub max_usage_24h_usd: f64,
    /// Sum of every positive drop in remaining quota observed during the day.
    pub total_usage_usd: f64,
    pub max_usage_24h_tokens: i64,
    /// Sum of token usage observed during the day (actual or estimated).
    pub total_tokens: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub snapshot_count: i64,
    /// True when this row's tokens include values estimated from USD spend.
    pub is_estimated: bool,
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

    /// Token total for the day, preferring the cumulative total and falling
    /// back to the legacy max reading for rows written before the total was
    /// tracked.
    pub fn effective_tokens(&self) -> i64 {
        if self.total_tokens > 0 {
            self.total_tokens
        } else {
            self.max_usage_24h_tokens
        }
    }

    /// Canonical quota type, treating legacy rows without a value as primary.
    pub fn effective_quota_type(&self) -> &str {
        self.quota_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(PRIMARY_QUOTA_TYPE)
    }
}

/// Incrementally upserts today's aggregate for the primary quota using the
/// maximum observed reading.
pub async fn upsert_daily_usage(
    db: &Database,
    account_id: &str,
    provider: &str,
    usage_24h_usd: Option<f64>,
    usage_24h_tokens: Option<i64>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
) -> Result<(), DbError> {
    upsert_daily_usage_with_estimation(
        db,
        account_id,
        provider,
        usage_24h_usd,
        usage_24h_tokens,
        input_tokens,
        output_tokens,
        false,
    )
    .await
}

/// Same as [`upsert_daily_usage`] but records whether the tokens were
/// estimated from USD spend.
#[allow(clippy::too_many_arguments)]
pub async fn upsert_daily_usage_with_estimation(
    db: &Database,
    account_id: &str,
    provider: &str,
    usage_24h_usd: Option<f64>,
    usage_24h_tokens: Option<i64>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    is_estimated: bool,
) -> Result<(), DbError> {
    let today = Utc::now().format("%Y-%m-%d").to_string();
    upsert_daily_usage_for_date_with_estimation(
        db,
        account_id,
        provider,
        &today,
        usage_24h_usd,
        usage_24h_tokens,
        input_tokens,
        output_tokens,
        is_estimated,
    )
    .await
}

/// Upserts an aggregate for an explicit UTC date (`YYYY-MM-DD`) on the primary
/// quota.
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
    upsert_daily_usage_for_date_with_estimation(
        db,
        account_id,
        provider,
        date,
        usage_24h_usd,
        usage_24h_tokens,
        input_tokens,
        output_tokens,
        false,
    )
    .await
}

/// Same as [`upsert_daily_usage_for_date`] but carries the estimation flag.
#[allow(clippy::too_many_arguments)]
pub async fn upsert_daily_usage_for_date_with_estimation(
    db: &Database,
    account_id: &str,
    provider: &str,
    date: &str,
    usage_24h_usd: Option<f64>,
    usage_24h_tokens: Option<i64>,
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    is_estimated: bool,
) -> Result<(), DbError> {
    let now = Utc::now().timestamp_millis();
    let usage_usd = usage_24h_usd
        .filter(|value| value.is_finite())
        .unwrap_or(0.0);
    // Providers without an explicit split report the whole total in
    // `output_tokens`, so input + output still equals the total.
    let split_input = input_tokens.unwrap_or(0).max(0);
    let split_output = match (input_tokens, output_tokens) {
        (_, Some(output)) => output.max(0),
        (Some(_), None) => 0,
        (None, None) => usage_24h_tokens.unwrap_or(0).max(0),
    };
    let derived_total = match (input_tokens, output_tokens) {
        (Some(input), Some(output)) => input.max(0).checked_add(output.max(0)),
        (Some(input), None) => Some(input.max(0)),
        (None, Some(output)) => Some(output.max(0)),
        (None, None) => None,
    };
    let usage_tokens = usage_24h_tokens.unwrap_or(derived_total.unwrap_or(0));

    db.conn()
        .execute(
            "INSERT INTO daily_usage \
             (id, account_id, provider, date, quota_type, max_usage_24h_usd, \
              max_usage_24h_tokens, input_tokens, output_tokens, is_estimated, \
              snapshot_count, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?) \
             ON CONFLICT(account_id, date, quota_type) DO UPDATE SET \
                provider = excluded.provider, \
                max_usage_24h_usd = MAX(daily_usage.max_usage_24h_usd, excluded.max_usage_24h_usd), \
                max_usage_24h_tokens = MAX(daily_usage.max_usage_24h_tokens, excluded.max_usage_24h_tokens), \
                input_tokens = COALESCE(daily_usage.input_tokens, 0) \
                    + COALESCE(excluded.input_tokens, 0), \
                output_tokens = COALESCE(daily_usage.output_tokens, 0) \
                    + COALESCE(excluded.output_tokens, 0), \
                is_estimated = MAX(COALESCE(daily_usage.is_estimated, 0), excluded.is_estimated), \
                snapshot_count = COALESCE(daily_usage.snapshot_count, 0) + 1",
            params![
                format!("{account_id}-{date}-{PRIMARY_QUOTA_TYPE}"),
                account_id.to_string(),
                provider.to_string(),
                date.to_string(),
                PRIMARY_QUOTA_TYPE.to_string(),
                usage_usd,
                usage_tokens,
                split_input,
                split_output,
                if is_estimated { 1 } else { 0 },
                now,
            ],
        )
        .await?;

    Ok(())
}

/// Replaces the input/output split on an existing daily row (used by the
/// backfill to recover token detail from stored raw snapshots).
pub async fn update_daily_usage_split_for_date(
    db: &Database,
    account_id: &str,
    provider: &str,
    date: &str,
    input_tokens: i64,
    output_tokens: i64,
) -> Result<(), DbError> {
    db.conn()
        .execute(
            "UPDATE daily_usage \
             SET provider = ?, input_tokens = ?, output_tokens = ? \
             WHERE account_id = ? AND date = ? AND quota_type = ?",
            params![
                provider.to_string(),
                input_tokens.max(0),
                output_tokens.max(0),
                account_id.to_string(),
                date.to_string(),
                PRIMARY_QUOTA_TYPE.to_string(),
            ],
        )
        .await?;
    Ok(())
}

/// Adds a positive usage delta to today's cumulative total for a quota type.
///
/// `usage_tokens` is the matching token delta (actual or estimated from USD);
/// `is_estimated` marks the row when tokens were derived from spend.
pub async fn increment_total_usage(
    db: &Database,
    account_id: &str,
    provider: &str,
    quota_type: Option<&str>,
    usage_usd: f64,
    usage_tokens: i64,
    is_estimated: bool,
) -> Result<(), DbError> {
    let today = Utc::now().format("%Y-%m-%d").to_string();
    increment_quota_usage_for_date_with_tokens(
        db,
        account_id,
        provider,
        quota_type,
        &today,
        usage_usd,
        usage_tokens,
        is_estimated,
    )
    .await
}

/// Adds a positive usage delta to the primary quota's cumulative total for an
/// explicit date.
pub async fn increment_total_usage_for_date(
    db: &Database,
    account_id: &str,
    provider: &str,
    date: &str,
    usage_usd: f64,
) -> Result<(), DbError> {
    increment_quota_usage_for_date(db, account_id, provider, None, date, usage_usd).await
}

/// Adds a positive usage delta plus token delta to the primary quota for an
/// explicit date.
pub async fn increment_total_usage_for_date_with_tokens(
    db: &Database,
    account_id: &str,
    provider: &str,
    date: &str,
    usage_usd: f64,
    usage_tokens: i64,
    is_estimated: bool,
) -> Result<(), DbError> {
    increment_quota_usage_for_date_with_tokens(
        db,
        account_id,
        provider,
        None,
        date,
        usage_usd,
        usage_tokens,
        is_estimated,
    )
    .await
}

/// Adds a positive usage delta to a quota's cumulative total for an explicit
/// date.
///
/// Non-finite or non-positive values are ignored so a reset (or a bad reading)
/// never lowers the total.
pub async fn increment_quota_usage_for_date(
    db: &Database,
    account_id: &str,
    provider: &str,
    quota_type: Option<&str>,
    date: &str,
    usage_usd: f64,
) -> Result<(), DbError> {
    increment_quota_usage_for_date_with_tokens(
        db, account_id, provider, quota_type, date, usage_usd, 0, false,
    )
    .await
}

/// Same as [`increment_quota_usage_for_date`] but also accumulates tokens and
/// records whether those tokens were estimated.
#[allow(clippy::too_many_arguments)]
pub async fn increment_quota_usage_for_date_with_tokens(
    db: &Database,
    account_id: &str,
    provider: &str,
    quota_type: Option<&str>,
    date: &str,
    usage_usd: f64,
    usage_tokens: i64,
    is_estimated: bool,
) -> Result<(), DbError> {
    let usage_usd = if usage_usd.is_finite() && usage_usd > 0.0 {
        usage_usd
    } else {
        0.0
    };
    let usage_tokens = usage_tokens.max(0);
    if usage_usd <= 0.0 && usage_tokens == 0 {
        return Ok(());
    }
    let quota_type = normalize_quota_type(quota_type);
    let now = Utc::now().timestamp_millis();
    db.conn()
        .execute(
            "INSERT INTO daily_usage \
             (id, account_id, provider, date, quota_type, total_usage_usd, \
              total_tokens, is_estimated, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(account_id, date, quota_type) DO UPDATE SET \
                provider = excluded.provider, \
                total_usage_usd = COALESCE(daily_usage.total_usage_usd, 0) \
                    + excluded.total_usage_usd, \
                total_tokens = COALESCE(daily_usage.total_tokens, 0) \
                    + excluded.total_tokens, \
                is_estimated = MAX(COALESCE(daily_usage.is_estimated, 0), excluded.is_estimated)",
            params![
                format!("{account_id}-{date}-{quota_type}"),
                account_id.to_string(),
                provider.to_string(),
                date.to_string(),
                quota_type.to_string(),
                usage_usd,
                usage_tokens,
                if is_estimated { 1 } else { 0 },
                now,
            ],
        )
        .await?;
    Ok(())
}

/// Replaces the cumulative total for the primary quota on an explicit date
/// (used by the backfill).
pub async fn set_total_usage_for_date(
    db: &Database,
    account_id: &str,
    provider: &str,
    date: &str,
    total_usage_usd: f64,
) -> Result<(), DbError> {
    set_quota_usage_for_date(db, account_id, provider, None, date, total_usage_usd).await
}

/// Replaces the cumulative total for one quota type on an explicit date (used
/// by the backfill).
pub async fn set_quota_usage_for_date(
    db: &Database,
    account_id: &str,
    provider: &str,
    quota_type: Option<&str>,
    date: &str,
    total_usage_usd: f64,
) -> Result<(), DbError> {
    set_quota_usage_for_date_with_tokens(
        db,
        account_id,
        provider,
        quota_type,
        date,
        total_usage_usd,
        0,
        false,
    )
    .await
}

/// Replaces the cumulative total plus token total for one quota type on an
/// explicit date.
#[allow(clippy::too_many_arguments)]
pub async fn set_quota_usage_for_date_with_tokens(
    db: &Database,
    account_id: &str,
    provider: &str,
    quota_type: Option<&str>,
    date: &str,
    total_usage_usd: f64,
    total_tokens: i64,
    is_estimated: bool,
) -> Result<(), DbError> {
    let total = if total_usage_usd.is_finite() && total_usage_usd > 0.0 {
        total_usage_usd
    } else {
        0.0
    };
    let tokens = total_tokens.max(0);
    let quota_type = normalize_quota_type(quota_type);
    let now = Utc::now().timestamp_millis();
    db.conn()
        .execute(
            "INSERT INTO daily_usage \
             (id, account_id, provider, date, quota_type, total_usage_usd, \
              total_tokens, is_estimated, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(account_id, date, quota_type) DO UPDATE SET \
                provider = excluded.provider, \
                total_usage_usd = excluded.total_usage_usd, \
                total_tokens = excluded.total_tokens, \
                is_estimated = excluded.is_estimated",
            params![
                format!("{account_id}-{date}-{quota_type}"),
                account_id.to_string(),
                provider.to_string(),
                date.to_string(),
                quota_type.to_string(),
                total,
                tokens,
                if is_estimated { 1 } else { 0 },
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
        result.push(row_to_daily_usage(&row)?);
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
        result.push(row_to_daily_usage(&row)?);
    }

    Ok(result)
}

fn row_to_daily_usage(row: &libsql::Row) -> Result<DailyUsage, DbError> {
    Ok(DailyUsage {
        id: row.get(0)?,
        account_id: row.get(1)?,
        provider: row.get(2)?,
        date: row.get(3)?,
        quota_type: row.get(4)?,
        max_usage_24h_usd: row.get(5)?,
        total_usage_usd: row.get(6)?,
        max_usage_24h_tokens: row.get(7)?,
        total_tokens: row.get(8)?,
        input_tokens: row.get(9)?,
        output_tokens: row.get(10)?,
        snapshot_count: row.get(11)?,
        is_estimated: row.get::<i64>(12)? != 0,
        created_at: row.get(13)?,
    })
}

fn normalize_quota_type(quota_type: Option<&str>) -> &str {
    quota_type
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(PRIMARY_QUOTA_TYPE)
}
