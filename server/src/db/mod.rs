//! Turso / libSQL persistence layer.

pub mod accounts;
pub mod alert_rules;
pub mod budgets;
pub mod daily_usage;
pub mod local_ollama;
pub mod pricing_history;
pub mod snapshots;

use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, SecondsFormat, Utc};
use thiserror::Error;

use crate::config::Config;

const MIGRATION_SQL: &str = include_str!("../../migrations/001_initial.sql");
const ALERT_RULES_MIGRATION_SQL: &str = include_str!("../../migrations/002_alert_rules.sql");
const BUDGETS_MIGRATION_SQL: &str = include_str!("../../migrations/003_budgets.sql");
const DAILY_USAGE_MIGRATION_SQL: &str = include_str!("../../migrations/004_daily_usage.sql");
const TOKEN_SPLIT_MIGRATION_SQL: &str = include_str!("../../migrations/005_token_split.sql");
const RATE_LIMITS_MIGRATION_SQL: &str = include_str!("../../migrations/006_rate_limits.sql");
const PRICING_HISTORY_MIGRATION_SQL: &str =
    include_str!("../../migrations/007_pricing_history.sql");
const ACCOUNT_TAGS_MIGRATION_SQL: &str = include_str!("../../migrations/008_account_tags.sql");
const LOCAL_OLLAMA_MIGRATION_SQL: &str = include_str!("../../migrations/009_local_ollama.sql");
const DAILY_USAGE_TOTAL_MIGRATION_SQL: &str =
    include_str!("../../migrations/010_daily_usage_total.sql");
const DAILY_USAGE_QUOTA_TYPE_MIGRATION_SQL: &str =
    include_str!("../../migrations/011_daily_usage_quota_type.sql");
const DAILY_USAGE_TOTAL_TOKENS_MIGRATION_SQL: &str =
    include_str!("../../migrations/012_daily_usage_total_tokens.sql");

/// Errors raised by the persistence layer.
#[derive(Debug, Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sql(#[from] libsql::Error),
    #[error("invalid stored value: {0}")]
    InvalidData(String),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("database configuration error: {0}")]
    Config(String),
    #[error("account limit reached")]
    LimitReached,
}

/// Shared libSQL connection wrapper.
///
/// `libsql::Connection` is internally reference-counted, so cloning the wrapper
/// is cheap and safe to share across request handlers.
#[derive(Clone)]
pub struct Database {
    conn: libsql::Connection,
    _database: Arc<libsql::Database>,
}

impl Database {
    /// Opens the database described by [`Config`], applying migrations.
    pub async fn connect(config: &Config) -> Result<Self, DbError> {
        if config.uses_local_database() {
            let raw = config.turso_database_url.trim();
            let path = raw.strip_prefix("file:").unwrap_or(raw);
            Self::open_local(path).await
        } else {
            let token = match config.turso_auth_token.as_ref() {
                Some(token) => token.as_str(),
                None => {
                    return Err(DbError::Config(
                        "TURSO_AUTH_TOKEN is required for remote Turso databases".to_string(),
                    ))
                }
            };
            Self::open_remote(&config.turso_database_url, token).await
        }
    }

    /// Opens (and migrates) a local SQLite file. Used by tests and local dev.
    pub async fn open_local(path: impl AsRef<Path>) -> Result<Self, DbError> {
        let database = libsql::Builder::new_local(path.as_ref()).build().await?;
        Self::from_database(database).await
    }

    /// Opens a remote Turso/libSQL database.
    ///
    /// Only compiled with `--features turso-remote`: the remote transport
    /// pulls libsql's hyper 0.14 / rustls 0.22 stack, which carries unpatched
    /// TLS advisories. Local file databases (the default) need none of it.
    #[cfg(feature = "turso-remote")]
    pub async fn open_remote(url: &str, token: &str) -> Result<Self, DbError> {
        let database = libsql::Builder::new_remote(url.to_string(), token.to_string())
            .build()
            .await?;
        Self::from_database(database).await
    }

    /// Fail-fast stub for builds without remote support.
    #[cfg(not(feature = "turso-remote"))]
    pub async fn open_remote(_url: &str, _token: &str) -> Result<Self, DbError> {
        Err(DbError::Config(
            "remote Turso databases require a build with --features turso-remote; \
             use a local file: database or rebuild with remote support"
                .to_string(),
        ))
    }

    async fn from_database(database: libsql::Database) -> Result<Self, DbError> {
        let database = Arc::new(database);
        let conn = database.connect()?;
        conn.execute_batch(MIGRATION_SQL).await?;
        conn.execute_batch(ALERT_RULES_MIGRATION_SQL).await?;
        conn.execute_batch(BUDGETS_MIGRATION_SQL).await?;
        conn.execute_batch(DAILY_USAGE_MIGRATION_SQL).await?;
        apply_alter_migration(&conn, TOKEN_SPLIT_MIGRATION_SQL).await?;
        apply_alter_migration(&conn, RATE_LIMITS_MIGRATION_SQL).await?;
        conn.execute_batch(PRICING_HISTORY_MIGRATION_SQL).await?;
        apply_alter_migration(&conn, ACCOUNT_TAGS_MIGRATION_SQL).await?;
        conn.execute_batch(LOCAL_OLLAMA_MIGRATION_SQL).await?;
        apply_alter_migration(&conn, DAILY_USAGE_TOTAL_MIGRATION_SQL).await?;
        apply_daily_usage_quota_type_migration(&conn).await?;
        apply_alter_migration(&conn, DAILY_USAGE_TOTAL_TOKENS_MIGRATION_SQL).await?;

        // Foreign keys default to OFF in SQLite. Turso honours this pragma, but
        // account deletion also removes snapshots explicitly so a no-op pragma
        // can never leave orphan rows behind.
        if let Err(error) = conn.execute_batch("PRAGMA foreign_keys = ON;").await {
            tracing::warn!(%error, "could not enable SQLite foreign keys; relying on explicit cascades");
        }

        Ok(Self {
            conn,
            _database: database,
        })
    }

    /// Borrow the underlying connection (used by repository modules).
    pub(crate) fn conn(&self) -> &libsql::Connection {
        &self.conn
    }
}

/// Applies a migration made of `ALTER TABLE ... ADD COLUMN` statements.
///
/// SQLite has no `ADD COLUMN IF NOT EXISTS`, and migrations run on every
/// connection, so a column that already exists is treated as applied rather
/// than failing the whole startup.
async fn apply_alter_migration(conn: &libsql::Connection, sql: &str) -> Result<(), DbError> {
    let body: String = sql
        .lines()
        .filter(|line| !line.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n");
    for statement in body
        .split(';')
        .map(str::trim)
        .filter(|statement| !statement.is_empty())
    {
        if let Err(error) = conn.execute(statement, ()).await {
            if !error.to_string().contains("duplicate column name") {
                return Err(error.into());
            }
        }
    }
    Ok(())
}

/// Applies the quota-type migration once, rebuilding `daily_usage` to replace
/// the legacy `UNIQUE(account_id, date)` constraint with
/// `UNIQUE(account_id, date, quota_type)`.
///
/// The rebuild is destructive to the old table layout, so it must only run
/// when `quota_type` is still absent. Reopening an already-migrated database
/// is a no-op.
async fn apply_daily_usage_quota_type_migration(conn: &libsql::Connection) -> Result<(), DbError> {
    if table_has_column(conn, "daily_usage", "quota_type").await? {
        return Ok(());
    }
    conn.execute_batch(DAILY_USAGE_QUOTA_TYPE_MIGRATION_SQL)
        .await?;
    Ok(())
}

async fn table_has_column(
    conn: &libsql::Connection,
    table: &str,
    column: &str,
) -> Result<bool, DbError> {
    let mut rows = conn
        .query(&format!("PRAGMA table_info({table})"), ())
        .await?;
    while let Some(row) = rows.next().await? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Current UTC timestamp in the canonical storage format.
pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// RFC3339 timestamp `days` days in the past (clamped to a sane range).
pub fn rfc3339_days_ago(days: i64) -> String {
    let days = days.clamp(1, 3650);
    let now = Utc::now();
    let target: DateTime<Utc> = now
        .checked_sub_signed(chrono::Duration::days(days))
        .unwrap_or(now);
    target.to_rfc3339_opts(SecondsFormat::Secs, true)
}
