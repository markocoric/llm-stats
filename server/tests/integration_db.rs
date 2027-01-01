//! Integration tests for the repository layer against a real local libSQL file.
//!
//! The production database is an embedded SQLite/libSQL file, so this is the
//! real dependency boundary (no mocked rows, no container). Covered here:
//! account CRUD and the atomic account cap, snapshot insert/latest/history
//! queries with bucket downsampling, cascade deletes, retention pruning, and
//! migration idempotency across database reopens.
//!
//! Concurrent cases use `tokio::task::JoinSet` and assert the **final** state
//! only, never the order in which tasks happened to run — task scheduling over
//! a shared connection pool is not deterministic.
//!
//! Run it with `cargo test --test integration_db` (also part of plain
//! `cargo test`): every test creates its own temp directory, so no Docker,
//! no external services and no test-threads serialisation are needed.

mod common;

use llm_stats_server::db::accounts::{self, AccountChanges, NewAccount, MAX_ACCOUNTS};
use llm_stats_server::db::snapshots::{self, Bucket, STATUS_ERROR, STATUS_OK};
use llm_stats_server::db::{Database, DbError};
use tokio::task::JoinSet;

use common::db::{create_account, snapshot, test_db};

/// Verifies sequential creation stops at the account cap and that freeing a
/// slot makes room again.
#[tokio::test]
async fn account_creation_is_capped_atomically() {
    let test = test_db().await;

    for index in 0..accounts::MAX_ACCOUNTS {
        create_account(&test.db, &format!("account-{index}")).await;
    }

    let overflow = accounts::create(
        &test.db,
        NewAccount {
            label: "one-too-many".to_string(),
            provider: "ollama".to_string(),
            encrypted_secret: "encrypted-placeholder".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: None,
            sort_order: 0,
            tag: "Personal".to_string(),
            plan_id: None,
            conversion_rate: None,
            api_conversion_rate: None,
            vibe_conversion_rate: None,
        },
    )
    .await;
    assert!(matches!(
        overflow,
        Err(llm_stats_server::db::DbError::LimitReached)
    ));

    // Freeing a slot makes creation possible again.
    let first = accounts::list(&test.db, false).await.expect("list")[0]
        .id
        .clone();
    assert!(accounts::delete(&test.db, &first).await.expect("delete"));
    create_account(&test.db, "fits-again").await;
}

/// Round-trips an account through create, fetch, update (including clearing
/// `warn_threshold`), the enabled/all list filters and delete.
#[tokio::test]
async fn accounts_crud_round_trip() {
    let env = test_db().await;
    let db = &env.db;

    let account = create_account(db, "Ollama Personal").await;
    assert_eq!(account.label, "Ollama Personal");
    assert!(account.enabled);
    assert_eq!(accounts::list(db, true).await.expect("list").len(), 1);

    let fetched = accounts::get(db, &account.id)
        .await
        .expect("get")
        .expect("account exists");
    assert_eq!(fetched.warn_threshold, Some(10.0));

    let updated = accounts::update(
        db,
        &account.id,
        AccountChanges {
            label: Some("Ollama Work".to_string()),
            enabled: Some(false),
            warn_threshold: Some(None),
            sort_order: Some(1),
            ..AccountChanges::default()
        },
    )
    .await
    .expect("update")
    .expect("account exists");

    assert_eq!(updated.label, "Ollama Work");
    assert!(!updated.enabled);
    assert_eq!(updated.warn_threshold, None);
    assert_eq!(updated.sort_order, 1);
    assert!(accounts::list(db, true)
        .await
        .expect("list enabled")
        .is_empty());
    assert_eq!(accounts::list(db, false).await.expect("list all").len(), 1);

    assert!(accounts::delete(db, &account.id).await.expect("delete"));
    assert!(accounts::get(db, &account.id).await.expect("get").is_none());
    assert!(!accounts::delete(db, &account.id)
        .await
        .expect("delete again"));
}

/// Checks latest/history queries return the expected rows and that deleting
/// the account cascades to its snapshots.
#[tokio::test]
async fn snapshots_latest_history_and_cascade() {
    let env = test_db().await;
    let db = &env.db;
    let account = create_account(db, "Ollama Personal").await;

    snapshots::insert(
        db,
        &snapshot(&account.id, "2026-01-01T00:00:00Z", STATUS_OK, Some(90.0)),
    )
    .await
    .expect("insert first");
    snapshots::insert(
        db,
        &snapshot(&account.id, "2026-01-02T00:00:00Z", STATUS_OK, Some(80.0)),
    )
    .await
    .expect("insert second");
    snapshots::insert(
        db,
        &snapshot(&account.id, "2026-01-03T00:00:00Z", STATUS_ERROR, None),
    )
    .await
    .expect("insert error");

    let latest = snapshots::latest_for_account(db, &account.id)
        .await
        .expect("latest")
        .expect("has latest");
    assert_eq!(latest.fetched_at, "2026-01-03T00:00:00Z");
    assert!(!latest.is_ok());
    assert_eq!(latest.error_message.as_deref(), Some("provider blew up"));

    let all = snapshots::latest_all(db).await.expect("latest all");
    assert_eq!(all.len(), 1);
    assert_eq!(
        all.get(&account.id)
            .map(|snapshot| snapshot.fetched_at.as_str()),
        Some("2026-01-03T00:00:00Z")
    );

    let history = snapshots::history(db, &account.id, "2026-01-02T00:00:00Z", Bucket::Raw, 100)
        .await
        .expect("history");
    assert_eq!(history.len(), 2);
    assert_eq!(
        history.first().map(|s| s.fetched_at.as_str()),
        Some("2026-01-02T00:00:00Z")
    );
    assert_eq!(
        history.last().map(|s| s.fetched_at.as_str()),
        Some("2026-01-03T00:00:00Z")
    );

    let limited = snapshots::history(db, &account.id, "2026-01-01T00:00:00Z", Bucket::Raw, 1)
        .await
        .expect("limited history");
    assert_eq!(limited.len(), 1);

    assert!(accounts::delete(db, &account.id).await.expect("delete"));
    assert!(snapshots::latest_for_account(db, &account.id)
        .await
        .expect("latest after delete")
        .is_none());
    assert!(
        snapshots::history(db, &account.id, "2000-01-01T00:00:00Z", Bucket::Raw, 100)
            .await
            .expect("history after delete")
            .is_empty()
    );
}

/// Locks bucket downsampling: each bucket keeps its latest row and the bucket
/// boundary is exact (05:59 falls in the previous bucket, 06:00 in the next).
#[tokio::test]
async fn history_downsampling_keeps_latest_row_per_bucket() {
    let env = test_db().await;
    let db = &env.db;
    let account = create_account(db, "Ollama Legacy").await;

    let points = [
        ("2026-12-01T00:00:00Z", 90.0),
        ("2026-12-01T05:59:00Z", 89.0),
        ("2026-12-01T06:00:00Z", 80.0),
        ("2026-12-01T11:59:00Z", 79.0),
        ("2026-12-01T12:00:00Z", 70.0),
        ("2026-12-01T18:00:00Z", 60.0),
        ("2026-12-02T00:00:00Z", 50.0),
    ];
    for (timestamp, remaining) in points {
        snapshots::insert(
            db,
            &snapshot(&account.id, timestamp, STATUS_OK, Some(remaining)),
        )
        .await
        .expect("insert snapshot");
    }

    let hourly = snapshots::history(db, &account.id, "2000-01-01T00:00:00Z", Bucket::Hour, 100)
        .await
        .expect("hourly history");
    assert_eq!(hourly.len(), 7);

    let six_hourly = snapshots::history(
        db,
        &account.id,
        "2000-01-01T00:00:00Z",
        Bucket::SixHours,
        100,
    )
    .await
    .expect("six-hour history");

    assert_eq!(six_hourly.len(), 5);
    let remaining: Vec<Option<f64>> = six_hourly.iter().map(|point| point.remaining).collect();
    assert_eq!(
        remaining,
        vec![Some(89.0), Some(79.0), Some(70.0), Some(60.0), Some(50.0)]
    );
    let timestamps: Vec<&str> = six_hourly
        .iter()
        .map(|point| point.fetched_at.as_str())
        .collect();
    assert_eq!(
        timestamps,
        vec![
            "2026-12-01T05:59:00Z",
            "2026-12-01T11:59:00Z",
            "2026-12-01T12:00:00Z",
            "2026-12-01T18:00:00Z",
            "2026-12-02T00:00:00Z"
        ]
    );
}

/// Asserts retention pruning removes only rows older than the cutoff and
/// reports the removed count.
#[tokio::test]
async fn prune_removes_only_old_snapshots() {
    let env = test_db().await;
    let db = &env.db;
    let account = create_account(db, "DeepSeek").await;

    snapshots::insert(
        db,
        &snapshot(&account.id, "2020-01-01T00:00:00Z", STATUS_OK, Some(1.0)),
    )
    .await
    .expect("insert old");
    snapshots::insert(
        db,
        &snapshot(&account.id, "2026-12-01T00:00:00Z", STATUS_OK, Some(2.0)),
    )
    .await
    .expect("insert recent");

    let removed = snapshots::prune_before(db, "2021-01-01T00:00:00Z")
        .await
        .expect("prune");
    assert_eq!(removed, 1);
    assert_eq!(
        snapshots::history(db, &account.id, "2000-01-01T00:00:00Z", Bucket::Raw, 100)
            .await
            .expect("history")
            .len(),
        1
    );
}

/// Reopens the same database file twice and asserts migrations apply without
/// error and the data survives the reopen.
#[tokio::test]
async fn migrations_are_idempotent() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("repeat.db");

    let first = Database::open_local(&path).await.expect("first open");
    let account = create_account(&first, "Qwen SG").await;
    drop(first);

    let second = Database::open_local(&path).await.expect("second open");
    assert_eq!(accounts::list(&second, false).await.expect("list").len(), 1);
    assert!(accounts::get(&second, &account.id)
        .await
        .expect("get")
        .is_some());
}

// ---------------------------------------------------------------------------
// Concurrency / atomicity (final state only, never task ordering)
// ---------------------------------------------------------------------------

/// `N` creates race on the account cap. `accounts::create` performs the count
/// check and the insert in one statement, so the cap must be atomic: exactly
/// `MAX_ACCOUNTS` rows survive and the rest are rejected (the "no double
/// spend" analogue for this service).
#[tokio::test]
async fn concurrent_account_creation_never_exceeds_cap() {
    let test = test_db().await;
    let attempts = MAX_ACCOUNTS as usize + 32;
    let mut tasks = JoinSet::new();

    for index in 0..attempts {
        let db = test.db.clone();
        tasks.spawn(async move {
            accounts::create(
                &db,
                NewAccount {
                    label: format!("race-{index}"),
                    provider: "ollama".to_string(),
                    encrypted_secret: "encrypted-placeholder".to_string(),
                    config_json: "{}".to_string(),
                    warn_threshold: None,
                    sort_order: index as i64,
                    tag: "Personal".to_string(),
                    plan_id: None,
                    conversion_rate: None,
                    api_conversion_rate: None,
                    vibe_conversion_rate: None,
                },
            )
            .await
        });
    }

    let mut created = 0usize;
    let mut rejected = 0usize;
    while let Some(result) = tasks.join_next().await {
        match result.expect("create task panicked") {
            Ok(_) => created += 1,
            Err(DbError::LimitReached) => rejected += 1,
            Err(other) => panic!("unexpected concurrent create error: {other}"),
        }
    }

    assert_eq!(
        created, MAX_ACCOUNTS as usize,
        "cap must be honoured exactly"
    );
    assert_eq!(rejected, attempts - MAX_ACCOUNTS as usize);
    assert_eq!(
        accounts::list(&test.db, false)
            .await
            .expect("list after race")
            .len(),
        MAX_ACCOUNTS as usize,
        "final database state must never exceed the cap"
    );
}

/// Many writers on the same account: no snapshot may be lost and the shared
/// connection must remain usable afterwards (pool not desynchronised).
#[tokio::test]
async fn concurrent_snapshot_writes_are_all_persisted() {
    let test = test_db().await;
    let account = create_account(&test.db, "Concurrent Writer").await;
    let writes = 48usize;
    let mut tasks = JoinSet::new();

    for index in 0..writes {
        let db = test.db.clone();
        let id = account.id.clone();
        tasks.spawn(async move {
            let fetched_at = format!("2026-03-01T00:{index:02}:00Z");
            snapshots::insert(
                &db,
                &snapshot(&id, &fetched_at, STATUS_OK, Some(100.0 - index as f64)),
            )
            .await
        });
    }

    while let Some(result) = tasks.join_next().await {
        result
            .expect("snapshot task panicked")
            .expect("concurrent snapshot insert");
    }

    let history = snapshots::history(
        &test.db,
        &account.id,
        "2000-01-01T00:00:00Z",
        Bucket::Raw,
        1000,
    )
    .await
    .expect("history after concurrent writes");
    assert_eq!(history.len(), writes, "no snapshot write may be lost");

    snapshots::insert(
        &test.db,
        &snapshot(&account.id, "2026-03-01T01:00:00Z", STATUS_OK, Some(1.0)),
    )
    .await
    .expect("connection still usable after concurrent writes");
}

/// Parallel deletes of one account: no errors, no orphan snapshots, and every
/// reader agrees on the final state. We deliberately do **not** assert how
/// many callers observed success, only the resulting state.
#[tokio::test]
async fn concurrent_delete_of_same_account_is_idempotent() {
    let test = test_db().await;
    let account = create_account(&test.db, "Delete Race").await;
    snapshots::insert(
        &test.db,
        &snapshot(&account.id, "2026-01-01T00:00:00Z", STATUS_OK, Some(90.0)),
    )
    .await
    .expect("seed snapshot");

    let mut tasks = JoinSet::new();
    for _ in 0..16 {
        let db = test.db.clone();
        let id = account.id.clone();
        tasks.spawn(async move { accounts::delete(&db, &id).await });
    }

    let mut successful = 0usize;
    while let Some(result) = tasks.join_next().await {
        if result
            .expect("delete task panicked")
            .expect("concurrent delete")
        {
            successful += 1;
        }
    }

    assert!(successful >= 1, "at least one delete must report success");
    assert!(accounts::get(&test.db, &account.id)
        .await
        .expect("get after delete race")
        .is_none());
    assert!(
        snapshots::history(
            &test.db,
            &account.id,
            "2000-01-01T00:00:00Z",
            Bucket::Raw,
            100
        )
        .await
        .expect("history after delete race")
        .is_empty(),
        "cascade must not leave orphan snapshots"
    );
}

#[tokio::test]
async fn reopening_a_database_reapplies_migrations_cleanly() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("reopen.db");
    let first = llm_stats_server::db::Database::open_local(&path)
        .await
        .expect("first open");
    drop(first);
    let second = llm_stats_server::db::Database::open_local(&path)
        .await
        .expect("reopen must tolerate existing columns");
    drop(second);
}
