//! Alert rule CRUD, evaluation, cooldown and summary contract tests.

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use llm_stats_server::alerts::{self, ActiveAlert, COOLDOWN_MILLIS};
use llm_stats_server::db::accounts;
use llm_stats_server::db::alert_rules::{self, AlertRule};
use llm_stats_server::db::snapshots::{self, NewSnapshot, STATUS_OK};
use llm_stats_server::providers::{NormalizedSnapshot, Unit};
use serde_json::json;

use common::app::{request, send, test_app, TEST_TOKEN};
use common::db::{create_account, test_db};

fn rule(
    id: &str,
    account_id: &str,
    rule_type: &str,
    threshold: f64,
    last_triggered_at: Option<i64>,
) -> AlertRule {
    AlertRule {
        id: id.to_string(),
        account_id: account_id.to_string(),
        rule_type: rule_type.to_string(),
        threshold,
        enabled: true,
        last_triggered_at,
    }
}

fn normalized(remaining: f64, limit_total: f64) -> NormalizedSnapshot {
    NormalizedSnapshot {
        unit: Unit::Percent,
        remaining: Some(remaining),
        limit_total: Some(limit_total),
        used: None,
        secondary_balance: None,
        secondary_label: None,
        reset_at: None,
        usage_24h_usd: None,
        usage_24h_tokens: None,
        input_tokens: None,
        output_tokens: None,
        rate_limit_remaining: None,
        rate_limit_limit: None,
        rate_limit_reset: None,
        rate_limit_remaining_requests: None,
        rate_limit_limit_requests: None,
        rate_limit_remaining_tokens: None,
        rate_limit_limit_tokens: None,
        raw_json: json!({}),
    }
}

#[tokio::test]
async fn alert_rules_crud_round_trip() {
    let test = test_db().await;
    let account = create_account(&test.db, "Ollama").await;
    let input = rule("rule-1", &account.id, "percent_threshold", 25.0, None);

    alert_rules::upsert_rule(&test.db, &input)
        .await
        .expect("upsert");
    let listed = alert_rules::list_rules(&test.db, &account.id)
        .await
        .expect("list");
    assert_eq!(listed, vec![input.clone()]);
    assert_eq!(
        alert_rules::list_all_rules(&test.db)
            .await
            .expect("list all"),
        vec![input.clone()]
    );

    alert_rules::update_last_triggered(&test.db, "rule-1", 1234)
        .await
        .expect("update last triggered");
    let updated = alert_rules::list_rules(&test.db, &account.id)
        .await
        .expect("list after update");
    assert_eq!(updated[0].last_triggered_at, Some(1234));

    // Disabled rules are hidden from the evaluation list but remain editable.
    let mut disabled = input.clone();
    disabled.enabled = false;
    alert_rules::upsert_rule(&test.db, &disabled)
        .await
        .expect("upsert disabled");
    assert!(alert_rules::list_rules(&test.db, &account.id)
        .await
        .expect("list enabled")
        .is_empty());

    alert_rules::delete_rule(&test.db, "rule-1")
        .await
        .expect("delete");
    assert!(alert_rules::list_all_rules(&test.db)
        .await
        .expect("list all after delete")
        .is_empty());

    // Deleting an account removes its alert rules explicitly.
    alert_rules::upsert_rule(&test.db, &input)
        .await
        .expect("upsert before cascade");
    assert!(accounts::delete(&test.db, &account.id)
        .await
        .expect("delete account"));
    assert!(alert_rules::list_all_rules(&test.db)
        .await
        .expect("list all after account delete")
        .is_empty());
}

#[tokio::test]
async fn evaluation_triggers_percent_and_exhausted_rules() {
    let test = test_db().await;
    let account = create_account(&test.db, "Ollama").await;

    alert_rules::upsert_rule(
        &test.db,
        &rule("percent", &account.id, "percent_threshold", 25.0, None),
    )
    .await
    .expect("upsert percent");
    alert_rules::upsert_rule(
        &test.db,
        &rule("exhausted", &account.id, "quota_exhausted", 0.0, None),
    )
    .await
    .expect("upsert exhausted");

    let triggered = alerts::evaluate_alerts(&test.db, &account.id, &normalized(20.0, 100.0))
        .await
        .expect("evaluate");
    assert_eq!(triggered.len(), 1);
    assert_eq!(triggered[0].rule_id, "percent");
    assert_eq!(triggered[0].current_value, 20.0);
    assert!(triggered[0].message.contains("20.0%"));

    let exhausted = alerts::evaluate_alerts(&test.db, &account.id, &normalized(0.0, 100.0))
        .await
        .expect("evaluate exhausted");
    assert_eq!(exhausted.len(), 1);
    assert_eq!(exhausted[0].rule_id, "exhausted");
    assert_eq!(exhausted[0].message, "Quota exhausted");
}

#[tokio::test]
async fn evaluation_respects_the_24_hour_cooldown() {
    let test = test_db().await;
    let account = create_account(&test.db, "Ollama").await;
    let now = chrono::Utc::now().timestamp_millis();

    alert_rules::upsert_rule(
        &test.db,
        &rule(
            "recent",
            &account.id,
            "percent_threshold",
            25.0,
            Some(now - COOLDOWN_MILLIS + 60_000),
        ),
    )
    .await
    .expect("upsert recent");
    assert!(
        alerts::evaluate_alerts(&test.db, &account.id, &normalized(5.0, 100.0))
            .await
            .expect("evaluate during cooldown")
            .is_empty()
    );

    alert_rules::upsert_rule(
        &test.db,
        &rule(
            "expired",
            &account.id,
            "percent_threshold",
            25.0,
            Some(now - COOLDOWN_MILLIS - 60_000),
        ),
    )
    .await
    .expect("upsert expired");
    let triggered = alerts::evaluate_alerts(&test.db, &account.id, &normalized(5.0, 100.0))
        .await
        .expect("evaluate after cooldown");
    assert_eq!(triggered.len(), 1);
    assert_eq!(triggered[0].rule_id, "expired");

    // The trigger stamps last_triggered_at, so an immediate second poll is quiet.
    assert!(
        alerts::evaluate_alerts(&test.db, &account.id, &normalized(5.0, 100.0))
            .await
            .expect("second evaluation")
            .is_empty()
    );
}

#[tokio::test]
async fn summary_includes_active_alerts() {
    let test = test_app().await;
    let account = create_account(&test.db, "Ollama").await;

    snapshots::insert(
        &test.db,
        &NewSnapshot {
            account_id: account.id.clone(),
            fetched_at: "2026-12-31T09:00:00Z".to_string(),
            status: STATUS_OK.to_string(),
            error_message: None,
            unit: "PERCENT".to_string(),
            remaining: Some(20.0),
            limit_total: Some(100.0),
            used: Some(80.0),
            secondary_balance: None,
            secondary_label: None,
            reset_at: None,
            usage_24h_usd: None,
            usage_24h_tokens: None,
            rate_limit_remaining: None,
            rate_limit_limit: None,
            rate_limit_reset: None,
            rate_limit_remaining_requests: None,
            rate_limit_limit_requests: None,
            rate_limit_remaining_tokens: None,
            rate_limit_limit_tokens: None,
            raw_json: "{}".to_string(),
        },
    )
    .await
    .expect("insert snapshot");

    alert_rules::upsert_rule(
        &test.db,
        &rule("percent", &account.id, "percent_threshold", 25.0, None),
    )
    .await
    .expect("upsert rule");

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("summary request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let active = body["active_alerts"]
        .as_array()
        .expect("active_alerts array");
    assert_eq!(active.len(), 1);
    assert_eq!(active[0]["rule_id"], "percent");
    assert_eq!(active[0]["account_id"], account.id);
    assert_eq!(active[0]["rule_type"], "percent_threshold");
    assert_eq!(active[0]["current_value"], 20.0);
    assert!(active[0]["message"]
        .as_str()
        .expect("message")
        .contains("20.0%"));

    // The rule remains active on the next summary: the poller owns the cooldown.
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("second summary request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["active_alerts"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn alert_rules_api_crud() {
    let test = test_app().await;
    let account = create_account(&test.db, "Ollama").await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let (status, _, _) = send(
        &test.app,
        request(Method::POST, "/api/v1/alerts")
            .header("authorization", auth.as_str())
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "id": "api-rule",
                    "account_id": account.id,
                    "rule_type": "percent_threshold",
                    "threshold": 25.0,
                    "enabled": true
                })
                .to_string(),
            ))
            .expect("create alert request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/alerts")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("list alerts request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let rules: Vec<AlertRule> = serde_json::from_value(body).expect("rules JSON");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, "api-rule");
    assert_eq!(rules[0].threshold, 25.0);

    let (status, _, _) = send(
        &test.app,
        request(Method::DELETE, "/api/v1/alerts/api-rule")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("delete alert request"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(alert_rules::list_all_rules(&test.db)
        .await
        .expect("list after delete")
        .is_empty());

    let _: Vec<ActiveAlert> = serde_json::from_value(json!([])).expect("empty alerts decode");
}
