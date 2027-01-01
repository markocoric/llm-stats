//! Subscription plan catalog and account plan selection tests.

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use llm_stats_server::db::accounts;

use common::app::{request, send, test_app, TEST_TOKEN};

#[tokio::test]
async fn plans_endpoint_returns_plans_with_conversion_rates() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/plans?provider=ollama")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "ollama");
    let plans = body["plans"].as_array().expect("plans array");
    assert_eq!(plans.len(), 3);
    assert_eq!(plans[0]["id"], "payg");
    assert_eq!(plans[1]["id"], "starter");
    assert_eq!(plans[1]["cost_usd"], 20.0);
    assert_eq!(plans[1]["conversion_rate"], 0.333);

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/plans?provider=mistral")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let individual = &body["plans"][1];
    assert_eq!(individual["id"], "individual");
    assert_eq!(individual["api_conversion_rate"], 0.6);
    assert_eq!(individual["vibe_conversion_rate"], 0.06);

    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/plans?provider=kimi")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn plans_endpoint_requires_authentication() {
    let test = test_app().await;
    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/plans?provider=ollama")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn create_account_stores_plan_id_and_resolved_conversion_rate() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let payload = serde_json::json!({
        "label": "Ollama Starter",
        "provider": "ollama",
        "secret": "secret-key",
        "plan_id": "starter"
    });
    let (status, _, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/accounts")
            .header("authorization", auth.as_str())
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["plan_id"], "starter");
    assert_eq!(body["conversion_rate"], 0.333);

    let id = body["id"].as_str().expect("account id").to_string();
    let stored = accounts::get(&test.db, &id)
        .await
        .expect("load account")
        .expect("account exists");
    assert_eq!(stored.plan_id.as_deref(), Some("starter"));
    assert_eq!(stored.conversion_rate, Some(0.333));

    let payload = serde_json::json!({
        "label": "Mistral Individual",
        "provider": "mistral",
        "secret": "secret-key",
        "plan_id": "individual"
    });
    let (status, _, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/accounts")
            .header("authorization", auth.as_str())
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["plan_id"], "individual");
    assert_eq!(body["api_conversion_rate"], 0.6);
    assert_eq!(body["vibe_conversion_rate"], 0.06);
}
