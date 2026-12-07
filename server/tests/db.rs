//! Repository integration tests against a real local libSQL database file.

use llm_stats_server::db::accounts::{self, AccountChanges, NewAccount};
use llm_stats_server::db::snapshots::{self, Bucket, NewSnapshot, STATUS_ERROR, STATUS_OK};
use llm_stats_server::db::Database;

struct TestDb {
    _dir: tempfile::TempDir,
    db: Database,
}

async fn test_db() -> TestDb {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("llm-stats-test.db");
    let db = Database::open_local(&path)
        .await
        .expect("open local database");
    TestDb { _dir: dir, db }
}

async fn create_account(db: &Database, label: &str) -> accounts::Account {
    accounts::create(
        db,
        NewAccount {
            label: label.to_string(),
            provider: "ollama".to_string(),
            encrypted_secret: "encrypted-placeholder".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: Some(10.0),
            sort_order: 3,
        },
    )
    .await
    .expect("create account")
}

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

fn snapshot(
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
        raw_json: r#"{"fixture":true}"#.to_string(),
    }
}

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
