//! Poller usage-delta tests: repository-backed and pure calculation cases.

mod common;

use common::db::{create_account, snapshot, test_db};
use llm_stats_server::db::{daily_usage, snapshots};
use llm_stats_server::poller::{quota_usage_deltas, usage_from_remaining};
use llm_stats_server::providers::ProviderKind;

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

    daily_usage::increment_total_usage(&test_db.db, &account.id, "ollama", None, 3.0, 0, false)
        .await
        .expect("first increment");
    daily_usage::increment_total_usage(&test_db.db, &account.id, "ollama", None, 2.5, 0, false)
        .await
        .expect("second increment");
    // Resets and bad readings never subtract from the total.
    daily_usage::increment_total_usage(&test_db.db, &account.id, "ollama", None, -10.0, 0, false)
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

#[tokio::test]
async fn test_increment_total_usage_keeps_quota_types_separate() {
    let test_db = test_db().await;
    let account = create_account(&test_db.db, "Multi Quota Account").await;

    daily_usage::increment_total_usage(
        &test_db.db,
        &account.id,
        "mistral",
        Some("api_budget"),
        1.5,
        0,
        false,
    )
    .await
    .expect("api budget increment");
    daily_usage::increment_total_usage(
        &test_db.db,
        &account.id,
        "mistral",
        Some("vibe_budget"),
        4.0,
        0,
        false,
    )
    .await
    .expect("vibe budget increment");
    daily_usage::increment_total_usage(
        &test_db.db,
        &account.id,
        "mistral",
        Some("api_budget"),
        0.5,
        0,
        false,
    )
    .await
    .expect("second api budget increment");

    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let records = daily_usage::get_daily_usage(&test_db.db, &account.id, &today, &today)
        .await
        .expect("load daily usage");
    assert_eq!(records.len(), 2);

    let api = records
        .iter()
        .find(|record| record.effective_quota_type() == "api_budget")
        .expect("api_budget row");
    let vibe = records
        .iter()
        .find(|record| record.effective_quota_type() == "vibe_budget")
        .expect("vibe_budget row");
    assert_eq!(api.total_usage_usd, 2.0);
    assert_eq!(vibe.total_usage_usd, 4.0);
}

#[tokio::test]
async fn test_upsert_daily_usage_accumulates_token_split_and_derives_total() {
    let test_db = test_db().await;
    let account = create_account(&test_db.db, "Split Account").await;
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();

    daily_usage::upsert_daily_usage_for_date(
        &test_db.db,
        &account.id,
        "openai",
        &today,
        Some(1.0),
        None,
        Some(100),
        Some(50),
    )
    .await
    .expect("first split upsert");
    daily_usage::upsert_daily_usage_for_date(
        &test_db.db,
        &account.id,
        "openai",
        &today,
        Some(2.0),
        None,
        Some(10),
        Some(5),
    )
    .await
    .expect("second split upsert");

    let records = daily_usage::get_daily_usage(&test_db.db, &account.id, &today, &today)
        .await
        .expect("load daily usage");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].input_tokens, 110);
    assert_eq!(records[0].output_tokens, 55);
    assert_eq!(records[0].effective_tokens(), 150);

    daily_usage::update_daily_usage_split_for_date(
        &test_db.db,
        &account.id,
        "openai",
        &today,
        200,
        75,
    )
    .await
    .expect("update split");
    let records = daily_usage::get_daily_usage(&test_db.db, &account.id, &today, &today)
        .await
        .expect("reload daily usage");
    assert_eq!(records[0].input_tokens, 200);
    assert_eq!(records[0].output_tokens, 75);
}

#[test]
fn test_quota_usage_deltas_track_each_mistral_budget_independently() {
    let previous = r#"{
        "api_budget": {
            "initial_budget": 30.0,
            "windows": [{ "name": "month", "amount": 30.0, "used": 0.5 }]
        },
        "vibe_budget": {
            "initial_budget": 300.0,
            "windows": [{ "name": "month", "amount": 300.0, "used": 0.0 }]
        }
    }"#;
    let current = r#"{
        "api_budget": {
            "initial_budget": 30.0,
            "windows": [{ "name": "month", "amount": 30.0, "used": 1.25 }]
        },
        "vibe_budget": {
            "initial_budget": 300.0,
            "windows": [{ "name": "month", "amount": 300.0, "used": 2.0 }]
        }
    }"#;

    let deltas = quota_usage_deltas(ProviderKind::Mistral, Some(previous), current);
    let api = deltas
        .iter()
        .find(|(quota_type, _)| quota_type == "api_budget")
        .expect("api budget delta");
    let vibe = deltas
        .iter()
        .find(|(quota_type, _)| quota_type == "vibe_budget")
        .expect("vibe budget delta");
    assert!((api.1 - 0.75).abs() < 1e-9);
    assert!((vibe.1 - 2.0).abs() < 1e-9);
}

#[test]
fn test_quota_usage_deltas_track_ollama_legacy_session_and_weekly() {
    let previous = r#"{
        "balance": {
            "included": {
                "session": { "remaining_percent": 75 },
                "weekly": { "remaining_percent": 40 }
            }
        }
    }"#;
    let current = r#"{
        "balance": {
            "included": {
                "session": { "remaining_percent": 50 },
                "weekly": { "remaining_percent": 30 }
            }
        }
    }"#;

    let deltas = quota_usage_deltas(ProviderKind::Ollama, Some(previous), current);
    let session = deltas
        .iter()
        .find(|(quota_type, _)| quota_type == "session")
        .expect("session delta");
    let weekly = deltas
        .iter()
        .find(|(quota_type, _)| quota_type == "weekly")
        .expect("weekly delta");
    assert_eq!(session.1, 25.0);
    assert_eq!(weekly.1, 10.0);
}

#[test]
fn test_quota_usage_deltas_empty_for_single_quota_provider() {
    let raw = r#"{"included":{"balance_usd":10.0}}"#;
    assert!(quota_usage_deltas(ProviderKind::Ollama, Some(raw), raw).is_empty());
}
