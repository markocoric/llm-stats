//! Export endpoint contract tests (Phase 6).

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use llm_stats_server::db::alert_rules::{self, AlertRule};
use llm_stats_server::db::budgets::{self as budget_repo, Budget};
use llm_stats_server::db::snapshots::{self, STATUS_OK};

use common::app::{request, send, send_raw, test_app, TEST_TOKEN};
use common::db::{create_account, snapshot};

async fn seeded_app() -> (common::app::TestApp, String) {
    let test = test_app().await;
    let account = create_account(&test.db, "Work, primary").await;
    snapshots::insert(
        &test.db,
        &snapshot(&account.id, "2026-12-31T09:00:00Z", STATUS_OK, Some(12.5)),
    )
    .await
    .expect("insert snapshot");
    alert_rules::upsert_rule(
        &test.db,
        &AlertRule {
            id: "rule-1".to_string(),
            account_id: account.id.clone(),
            rule_type: "percent_threshold".to_string(),
            threshold: 25.0,
            enabled: true,
            last_triggered_at: Some(1234),
        },
    )
    .await
    .expect("upsert rule");
    budget_repo::upsert(
        &test.db,
        &Budget {
            id: "budget-1".to_string(),
            provider: "ollama".to_string(),
            amount: 50.0,
            currency: "USD".to_string(),
            start_balance: None,
            created_at: 1_700_000_000_000,
        },
    )
    .await
    .expect("upsert budget");
    (test, account.id)
}

fn authorized(method: Method, uri: &str) -> axum::http::request::Builder {
    request(method, uri).header("authorization", format!("Bearer {TEST_TOKEN}"))
}

#[tokio::test]
async fn export_json_contains_all_datasets() {
    let (test, account_id) = seeded_app().await;

    let (status, headers, body) = send(
        &test.app,
        authorized(Method::GET, "/api/v1/export?format=json")
            .body(Body::empty())
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let content_type = headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(
        content_type.starts_with("application/json"),
        "{content_type}"
    );
    let disposition = headers
        .get("content-disposition")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(disposition.starts_with("attachment; filename=\"llm-stats-export-"));
    assert!(disposition.ends_with(".json\""), "{disposition}");

    assert!(body["exported_at"]
        .as_str()
        .is_some_and(|value| !value.is_empty()));
    assert_eq!(body["accounts"].as_array().map(Vec::len), Some(1));
    let account = &body["accounts"][0];
    assert_eq!(account["id"], account_id);
    assert_eq!(account["label"], "Work, primary");
    assert_eq!(account["provider"], "ollama");
    assert_eq!(account["enabled"], true);
    assert!(account.get("encrypted_secret").is_none());

    assert_eq!(body["snapshots"].as_array().map(Vec::len), Some(1));
    let snapshot = &body["snapshots"][0];
    assert_eq!(snapshot["account_id"], account_id);
    assert_eq!(snapshot["fetched_at"], "2026-12-31T09:00:00Z");
    assert_eq!(snapshot["remaining"], 12.5);
    assert_eq!(snapshot["unit"], "USD");

    assert_eq!(body["alert_rules"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["alert_rules"][0]["rule_type"], "percent_threshold");
    assert_eq!(body["alert_rules"][0]["threshold"], 25.0);

    assert_eq!(body["budgets"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["budgets"][0]["provider"], "ollama");
    assert_eq!(body["budgets"][0]["amount"], 50.0);
}

#[tokio::test]
async fn export_csv_has_section_headers_and_rows() {
    let (test, account_id) = seeded_app().await;

    let (status, headers, body) = send_raw(
        &test.app,
        authorized(Method::GET, "/api/v1/export?format=csv")
            .body(Body::empty())
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let content_type = headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(content_type.starts_with("text/csv"), "{content_type}");
    let disposition = headers
        .get("content-disposition")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(disposition.ends_with(".csv\""), "{disposition}");

    assert!(body.contains("# Accounts\nid,label,provider,enabled\n"));
    assert!(body.contains(&format!("{account_id},\"Work, primary\",ollama,true\n")));
    assert!(body.contains("# Latest snapshots\n"));
    assert!(body.contains(&format!(
        "{account_id},2026-12-31T09:00:00Z,ok,USD,12.5,100.0,87.5\n"
    )));
    assert!(
        body.contains("# Alert rules\nid,account_id,type,threshold,enabled,last_triggered_at\n")
    );
    assert!(body.contains(&format!(
        "rule-1,{account_id},percent_threshold,25.0,true,1234\n"
    )));
    assert!(body.contains("# Budgets\nid,provider,amount,currency\n"));
    assert!(body.contains("budget-1,ollama,50.0,USD\n"));
}

#[tokio::test]
async fn export_rejects_unknown_format() {
    let (test, _) = seeded_app().await;

    let (status, _, body) = send(
        &test.app,
        authorized(Method::GET, "/api/v1/export?format=xml")
            .body(Body::empty())
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "bad_request");
}

#[tokio::test]
async fn export_requires_authentication() {
    let test = test_app().await;

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/export?format=json")
            .body(Body::empty())
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], "unauthorized");
}

#[tokio::test]
async fn export_includes_only_the_latest_snapshot_per_account() {
    let test = test_app().await;
    let account = create_account(&test.db, "Solo").await;
    snapshots::insert(
        &test.db,
        &snapshot(&account.id, "2026-12-31T08:00:00Z", STATUS_OK, Some(40.0)),
    )
    .await
    .expect("older snapshot");
    snapshots::insert(
        &test.db,
        &snapshot(&account.id, "2026-12-31T09:00:00Z", STATUS_OK, Some(45.0)),
    )
    .await
    .expect("newer snapshot");

    let (status, _, body) = send(
        &test.app,
        authorized(Method::GET, "/api/v1/export?format=json")
            .body(Body::empty())
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    let snapshots = body["snapshots"].as_array().expect("snapshots");
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0]["fetched_at"], "2026-12-31T09:00:00Z");
    assert_eq!(snapshots[0]["remaining"], 45.0);
}
