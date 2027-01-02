//! Budget CRUD, evaluation and summary contract tests (Phase 3).

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use llm_stats_server::budgets::{self, BudgetAlert};
use llm_stats_server::db::accounts::{self, NewAccount};
use llm_stats_server::db::budgets::{self as budget_repo, Budget};
use llm_stats_server::db::snapshots::{self, NewSnapshot, STATUS_OK};
use llm_stats_server::providers::{NormalizedSnapshot, Unit};
use serde_json::json;

use common::app::{request, send, test_app, TEST_TOKEN};
use common::db::test_db;

fn budget(id: &str, provider: &str, amount: f64, start_balance: Option<f64>) -> Budget {
    Budget {
        id: id.to_string(),
        provider: provider.to_string(),
        amount,
        currency: "USD".to_string(),
        start_balance,
        created_at: 1_700_000_000_000,
    }
}

fn normalized(
    remaining: Option<f64>,
    limit_total: Option<f64>,
    used: Option<f64>,
) -> NormalizedSnapshot {
    NormalizedSnapshot {
        unit: Unit::Usd,
        remaining,
        limit_total,
        used,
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
async fn budget_repository_crud_round_trip() {
    let test = test_db().await;
    let first = budget("b1", "mistral", 50.0, None);
    let second = budget("b2", "deepseek", 30.0, Some(100.0));

    budget_repo::upsert(&test.db, &first)
        .await
        .expect("upsert first");
    budget_repo::upsert(&test.db, &second)
        .await
        .expect("upsert second");
    assert_eq!(
        budget_repo::list_all(&test.db).await.expect("list all"),
        vec![second.clone(), first.clone()]
    );

    let updated = budget("b1", "mistral", 75.0, None);
    budget_repo::upsert(&test.db, &updated)
        .await
        .expect("update");
    let listed = budget_repo::list_all(&test.db).await.expect("list updated");
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&updated));

    budget_repo::delete(&test.db, "b1").await.expect("delete");
    assert_eq!(
        budget_repo::list_all(&test.db)
            .await
            .expect("list after delete"),
        vec![second]
    );
}

#[tokio::test]
async fn evaluation_uses_limit_total_and_falls_back_to_start_balance() {
    let credit_budget = budget("credit", "mistral", 50.0, None);
    let payg_budget = budget("payg", "deepseek", 40.0, Some(100.0));
    let other_provider = budget("other", "ollama", 1.0, None);
    let budgets = vec![credit_budget.clone(), payg_budget.clone(), other_provider];

    // limit_total - remaining => 100 - 40 = 60 >= 50.
    let credit_alerts = budgets::evaluate_budgets(
        &budgets,
        "account-1",
        "mistral",
        &normalized(Some(40.0), Some(100.0), Some(60.0)),
    );
    assert_eq!(credit_alerts.len(), 1);
    assert_eq!(
        credit_alerts[0],
        BudgetAlert {
            budget_id: "credit".to_string(),
            provider: "mistral".to_string(),
            amount: 50.0,
            spent: 60.0,
            currency: "USD".to_string(),
            message: "mistral budget exceeded: 60.00 / 50.00 USD".to_string(),
        }
    );

    // No limit_total: PAYG spend is start_balance - remaining = 100 - 50 = 50.
    let payg_alerts = budgets::evaluate_budgets(
        &budgets,
        "account-2",
        "deepseek",
        &normalized(Some(50.0), None, None),
    );
    assert_eq!(payg_alerts.len(), 1);
    assert_eq!(payg_alerts[0].budget_id, "payg");
    assert_eq!(payg_alerts[0].spent, 50.0);

    // Below the budget produces no alert.
    assert!(budgets::evaluate_budgets(
        &budgets,
        "account-2",
        "deepseek",
        &normalized(Some(80.0), None, None),
    )
    .is_empty());

    // Other providers are unaffected by this account's snapshot.
    assert!(budgets::evaluate_budgets(
        &budgets,
        "account-3",
        "ollama",
        &normalized(Some(10.0), Some(100.0), Some(90.0)),
    )
    .iter()
    .all(|alert| alert.provider == "ollama"));
}

#[tokio::test]
async fn summary_includes_budget_alerts() {
    let test = test_app().await;
    let account = accounts::create(
        &test.db,
        NewAccount {
            label: "Mistral".to_string(),
            provider: "mistral".to_string(),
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
    .await
    .expect("create account");

    snapshots::insert(
        &test.db,
        &NewSnapshot {
            account_id: account.id.clone(),
            fetched_at: "2026-12-31T09:00:00Z".to_string(),
            status: STATUS_OK.to_string(),
            error_message: None,
            unit: "USD".to_string(),
            remaining: Some(40.0),
            limit_total: Some(100.0),
            used: Some(60.0),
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

    budget_repo::upsert(&test.db, &budget("b1", "mistral", 50.0, None))
        .await
        .expect("upsert budget");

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
    let alerts = body["budget_alerts"]
        .as_array()
        .expect("budget_alerts array");
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0]["budget_id"], "b1");
    assert_eq!(alerts[0]["provider"], "mistral");
    assert_eq!(alerts[0]["amount"], 50.0);
    assert_eq!(alerts[0]["spent"], 60.0);
    assert_eq!(alerts[0]["currency"], "USD");
    assert!(alerts[0]["message"]
        .as_str()
        .expect("message")
        .contains("mistral budget exceeded"));
}

#[tokio::test]
async fn budgets_api_crud() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let (status, _, _) = send(
        &test.app,
        request(Method::POST, "/api/v1/budgets")
            .header("authorization", auth.as_str())
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "id": "api-budget",
                    "provider": "mistral",
                    "amount": 50.0,
                    "currency": "USD"
                })
                .to_string(),
            ))
            .expect("create budget request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/budgets")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("list budgets request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let budgets: Vec<Budget> = serde_json::from_value(body).expect("budgets JSON");
    assert_eq!(budgets.len(), 1);
    assert_eq!(budgets[0].id, "api-budget");
    assert_eq!(budgets[0].amount, 50.0);
    assert!(budgets[0].created_at > 0);

    let (status, _, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/budgets")
            .header("authorization", auth.as_str())
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "id": "bad",
                    "provider": "mistral",
                    "amount": 0.0
                })
                .to_string(),
            ))
            .expect("invalid budget request"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, _, _) = send(
        &test.app,
        request(Method::DELETE, "/api/v1/budgets/api-budget")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("delete budget request"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(budget_repo::list_all(&test.db)
        .await
        .expect("list after delete")
        .is_empty());
}
