//! Poller usage-delta tests: repository-backed and pure calculation cases.

mod common;

use common::db::{create_account, snapshot, test_db};
use llm_stats_server::db::{daily_usage, snapshots};
use llm_stats_server::poller::usage_from_remaining;

#[tokio::test]
async fn test_usage_calculation_from_remaining_delta() {
    let test_db = test_db().await;
    let account = create_account(&test_db.db, "Delta Account").await;

    let mut previous = snapshot(&account.id, "2026-12-31T09:00:00Z", "ok", Some(100.0));
    previous.usage_24h_usd = None;
    snapshots::insert(&test_db.db, &previous)
        .await
        .expect("insert previous snapshot");

    let latest = snapshots::latest_for_account(&test_db.db, &account.id)
        .await
        .expect("load latest snapshot")
        .expect("previous snapshot exists");
    assert_eq!(latest.remaining, Some(100.0));

    let usage = usage_from_remaining(latest.remaining, Some(95.0));
    assert_eq!(usage, Some(5.0));
}

#[tokio::test]
async fn test_usage_zero_on_reset() {
    let test_db = test_db().await;
    let account = create_account(&test_db.db, "Reset Account").await;

    let mut previous = snapshot(&account.id, "2026-12-31T09:00:00Z", "ok", Some(50.0));
    previous.usage_24h_usd = None;
    snapshots::insert(&test_db.db, &previous)
        .await
        .expect("insert previous snapshot");

    let latest = snapshots::latest_for_account(&test_db.db, &account.id)
        .await
        .expect("load latest snapshot")
        .expect("previous snapshot exists");
    assert_eq!(latest.remaining, Some(50.0));

    // Remaining jumped back up to 100 after the quota window reset.
    let usage = usage_from_remaining(latest.remaining, Some(100.0));
    assert_eq!(usage, Some(0.0));
}

#[tokio::test]
async fn test_usage_zero_without_previous_snapshot() {
    let test_db = test_db().await;
    let account = create_account(&test_db.db, "Backward Compatible").await;

    let previous = snapshots::latest_for_account(&test_db.db, &account.id)
        .await
        .expect("query latest snapshot");
    assert!(previous.is_none());

    let usage = usage_from_remaining(previous.and_then(|s| s.remaining), Some(95.0));
    assert_eq!(usage, Some(0.0));
}

#[test]
fn test_usage_from_remaining_handles_missing_and_unbounded_values() {
    assert_eq!(usage_from_remaining(None, None), Some(0.0));
    assert_eq!(usage_from_remaining(Some(10.0), None), Some(0.0));
    assert_eq!(usage_from_remaining(None, Some(10.0)), Some(0.0));
    assert_eq!(usage_from_remaining(Some(f64::NAN), Some(1.0)), Some(0.0));
    assert_eq!(usage_from_remaining(Some(5.0), Some(5.0)), Some(0.0));
}

#[tokio::test]
async fn test_increment_total_usage_sums_deltas() {
    let test_db = test_db().await;
    let account = create_account(&test_db.db, "Cumulative Account").await;

    daily_usage::increment_total_usage(&test_db.db, &account.id, "ollama", 3.0)
        .await
        .expect("first increment");
    daily_usage::increment_total_usage(&test_db.db, &account.id, "ollama", 2.5)
        .await
        .expect("second increment");
    // Resets and bad readings never subtract from the total.
    daily_usage::increment_total_usage(&test_db.db, &account.id, "ollama", -10.0)
        .await
        .expect("negative ignored");

    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let records = daily_usage::get_daily_usage(&test_db.db, &account.id, &today, &today)
        .await
        .expect("load daily usage");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].total_usage_usd, 5.5);
    assert_eq!(records[0].effective_usage_usd(), 5.5);
}
