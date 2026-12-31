//! Turso / libSQL persistence layer.

pub mod accounts;
pub mod alert_rules;
pub mod budgets;
pub mod daily_usage;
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
