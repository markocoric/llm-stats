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
const ACCOUNT_PLANS_MIGRATION_SQL: &str = include_str!("../../migrations/013_account_plans.sql");
const RATE_LIMITS_V2_MIGRATION_SQL: &str = include_str!("../../migrations/014_rate_limits.sql");

/// One entry of the ordered migration list.
struct Migration {
    /// File name, also the key recorded in `schema_migrations`.
    name: &'static str,
    sql: &'static str,
    /// `ALTER TABLE`-style migration. Applied statement by statement with
    /// duplicate-column tolerance, but only on legacy untracked databases
    /// (see [`apply_migrations`]); tracked databases skip recorded entries
    /// entirely, so the error-text match never runs in steady state.
    alter: bool,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        name: "001_initial.sql",
        sql: MIGRATION_SQL,
        alter: false,
    },
    Migration {
        name: "002_alert_rules.sql",
        sql: ALERT_RULES_MIGRATION_SQL,
        alter: false,
    },
    Migration {
        name: "003_budgets.sql",
        sql: BUDGETS_MIGRATION_SQL,
        alter: false,
    },
    Migration {
        name: "004_daily_usage.sql",
        sql: DAILY_USAGE_MIGRATION_SQL,
        alter: false,
    },
    Migration {
        name: "005_token_split.sql",
        sql: TOKEN_SPLIT_MIGRATION_SQL,
        alter: true,
    },
    Migration {
        name: "006_rate_limits.sql",
        sql: RATE_LIMITS_MIGRATION_SQL,
        alter: true,
    },
    Migration {
        name: "007_pricing_history.sql",
        sql: PRICING_HISTORY_MIGRATION_SQL,
        alter: false,
    },
    Migration {
        name: "008_account_tags.sql",
        sql: ACCOUNT_TAGS_MIGRATION_SQL,
        alter: true,
    },
    Migration {
        name: "009_local_ollama.sql",
        sql: LOCAL_OLLAMA_MIGRATION_SQL,
        alter: false,
    },
    Migration {
        name: "010_daily_usage_total.sql",
        sql: DAILY_USAGE_TOTAL_MIGRATION_SQL,
        alter: true,
    },
    Migration {
        name: "011_daily_usage_quota_type.sql",
        sql: DAILY_USAGE_QUOTA_TYPE_MIGRATION_SQL,
        alter: true,
    },
    Migration {
        name: "012_daily_usage_total_tokens.sql",
        sql: DAILY_USAGE_TOTAL_TOKENS_MIGRATION_SQL,
        alter: true,
    },
    Migration {
        name: "013_account_plans.sql",
        sql: ACCOUNT_PLANS_MIGRATION_SQL,
        alter: true,
    },
    Migration {
        name: "014_rate_limits.sql",
        sql: RATE_LIMITS_V2_MIGRATION_SQL,
        alter: true,
    },
];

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
        apply_migrations(&conn).await?;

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

/// Applies every migration exactly once, tracked in `schema_migrations`.
///
/// A database created by a version that predates the tracking table has an
/// `accounts` table but no recorded migrations; those are replayed with the
/// legacy tolerant runner (a column that already exists is skipped) and then
/// recorded, preserving the old startup behavior exactly. Fresh databases and
/// tracked databases apply each unrecorded migration strictly, once, inside
/// a transaction together with its bookkeeping row — so steady-state startup
/// never depends on parsing SQLite error text.
async fn apply_migrations(conn: &libsql::Connection) -> Result<(), DbError> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (\
             name TEXT PRIMARY KEY,\
             applied_at TEXT NOT NULL\
         )",
    )
    .await?;

    let legacy = table_exists(conn, "accounts").await? && !any_migration_recorded(conn).await?;

    for migration in MIGRATIONS {
        if !legacy && migration_recorded(conn, migration.name).await? {
            continue;
        }

        if legacy && migration.alter {
            apply_alter_migration(conn, migration.sql).await?;
        } else {
            // Wrap the migration and its bookkeeping row in one transaction:
            // a crash between them must not leave an applied-but-unrecorded
            // migration that strict re-application could not handle.
            let mut batch = String::from("BEGIN IMMEDIATE;\n");
            batch.push_str(migration.sql);
            batch.push_str(
                "\nINSERT OR REPLACE INTO schema_migrations (name, applied_at) VALUES ('",
            );
            batch.push_str(migration.name);
            batch.push_str("', '");
            batch.push_str(&now_rfc3339());
            batch.push_str("');\nCOMMIT;");
            conn.execute_batch(&batch).await?;
            continue;
        }

        conn.execute(
            "INSERT OR REPLACE INTO schema_migrations (name, applied_at) VALUES (?, ?)",
            libsql::params![migration.name, now_rfc3339()],
        )
        .await?;
    }
    Ok(())
}

async fn migration_recorded(conn: &libsql::Connection, name: &str) -> Result<bool, DbError> {
    let mut rows = conn
        .query(
            "SELECT 1 FROM schema_migrations WHERE name = ? LIMIT 1",
            libsql::params![name],
        )
        .await?;
    Ok(rows.next().await?.is_some())
}

async fn any_migration_recorded(conn: &libsql::Connection) -> Result<bool, DbError> {
    let mut rows = conn
        .query("SELECT 1 FROM schema_migrations LIMIT 1", ())
        .await?;
    Ok(rows.next().await?.is_some())
}

async fn table_exists(conn: &libsql::Connection, table: &str) -> Result<bool, DbError> {
    let mut rows = conn
        .query(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ? LIMIT 1",
            libsql::params![table],
        )
        .await?;
    Ok(rows.next().await?.is_some())
}

/// Legacy runner for `ALTER TABLE ... ADD COLUMN` migrations on databases that
/// predate `schema_migrations`. SQLite has no `ADD COLUMN IF NOT EXISTS`, so a
/// column that already exists is treated as applied rather than failing the
/// whole startup. Only reached when the tracking table is empty, i.e. never on
/// a tracked database.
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
