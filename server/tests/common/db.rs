//! Repository-layer harness: an isolated, migrated libSQL file per test.
//!
//! The production database is an embedded SQLite/libSQL file (or remote Turso),
//! so the integration target for the repository layer is a real local file, not
//! a container. Each test gets its own `tempfile::TempDir` and therefore its
//! own keyspace, which makes parallel `cargo test` safe.

use llm_stats_server::db::accounts::{self, Account, NewAccount};
use llm_stats_server::db::snapshots::{NewSnapshot, STATUS_ERROR};
use llm_stats_server::db::Database;

/// An isolated database file that lives as long as the test holding it.
pub struct TestDb {
    /// Tempdir owner; must be dropped *after* `db`, so it is declared first
    /// and holds the file the [`llm_stats_server::db::Database`] handle points
    /// at.
    pub _dir: tempfile::TempDir,
    pub db: Database,
}

/// Opens a fresh database file and applies `migrations/001_initial.sql`.
///
/// The unique file name makes parallel test threads safe: no two tests ever
/// share a keyspace.
///
/// # Panics
///
/// Panics if the tempdir cannot be created or the database cannot be opened
/// or migrated.
pub async fn test_db() -> TestDb {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir
        .path()
        .join(format!("test_{}.db", uuid::Uuid::new_v4().simple()));
    let db = Database::open_local(&path)
        .await
        .expect("open local database");
    TestDb { _dir: dir, db }
}

/// Creates an `ollama` account with the harness defaults (a placeholder
/// encrypted secret, `{}` config, a 10.0 warn threshold).
///
/// # Panics
///
/// Panics if account creation fails (including the account cap) — the helper
/// is for arranging state, so a failure here is a fixture bug.
pub async fn create_account(db: &Database, label: &str) -> Account {
    accounts::create(
        db,
        NewAccount {
            label: label.to_string(),
            provider: "ollama".to_string(),
            encrypted_secret: "encrypted-placeholder".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: Some(10.0),
            sort_order: 3,
            tag: "Personal".to_string(),
            plan_id: None,
            conversion_rate: None,
            api_conversion_rate: None,
            vibe_conversion_rate: None,
        },
    )
    .await
    .expect("create account")
}

/// Builds a snapshot fixture. `fetched_at` is supplied by the caller so that
/// concurrent-write tests can use distinct timestamps (RFC3339, second
/// resolution) instead of racing on `Utc::now()`.
pub fn snapshot(
    account_id: &str,
    fetched_at: &str,
    status: &str,
    remaining: Option<f64>,
) -> NewSnapshot {
    NewSnapshot {
        account_id: account_id.to_string(),
        fetched_at: fetched_at.to_string(),
        status: status.to_string(),
        error_message: if status == STATUS_ERROR {
            Some("provider blew up".to_string())
        } else {
            None
        },
        unit: "USD".to_string(),
        remaining,
        limit_total: Some(100.0),
        used: remaining.map(|value| 100.0 - value),
        secondary_balance: Some(25.0),
        secondary_label: Some("purchased_usd".to_string()),
        reset_at: Some("2026-12-15T09:30:00Z".to_string()),
        usage_24h_usd: Some(1.42),
        usage_24h_tokens: Some(165_600),
        rate_limit_remaining: None,
        rate_limit_limit: None,
        rate_limit_reset: None,
        rate_limit_remaining_requests: None,
        rate_limit_limit_requests: None,
        rate_limit_remaining_tokens: None,
        rate_limit_limit_tokens: None,
        raw_json: r#"{"fixture":true}"#.to_string(),
    }
}
