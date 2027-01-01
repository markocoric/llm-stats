//! Phase 3 contract tests: account tags, local Ollama reports and API docs.

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use chrono::Utc;
use llm_stats_server::db::accounts::{self, NewAccount};
use llm_stats_server::db::daily_usage;
use serde_json::json;

use common::app::{request, send, send_raw, test_app, TEST_TOKEN};

fn authorized(method: Method, uri: &str) -> axum::http::request::Builder {
    request(method, uri).header("authorization", format!("Bearer {TEST_TOKEN}"))
}

async fn seed_account(
    test: &common::app::TestApp,
    label: &str,
    provider: &str,
    tag: &str,
) -> String {
    accounts::create(
        &test.db,
        NewAccount {
            label: label.to_string(),
            provider: provider.to_string(),
            encrypted_secret: "ciphertext".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: None,
            sort_order: 0,
            tag: tag.to_string(),
            plan_id: None,
            conversion_rate: None,
            api_conversion_rate: None,
            vibe_conversion_rate: None,
        },
    )
    .await
    .expect("create account")
    .id
}

#[tokio::test]
async fn account_tag_defaults_and_updates() {
    let test = test_app().await;

    let (status, _, body) = send(
        &test.app,
        authorized(Method::POST, "/api/v1/accounts")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "label": "Default Tag",
                    "provider": "ollama",
                    "secret": "session=placeholder"
                })
                .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["tag"], "Personal");
    let id = body["id"].as_str().expect("account id").to_string();

    let (status, _, body) = send(
        &test.app,
        authorized(Method::PATCH, &format!("/api/v1/accounts/{id}"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"tag": "Work"}).to_string()))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["tag"], "Work");

    let (status, _, body) = send(
        &test.app,
        authorized(Method::POST, "/api/v1/accounts")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "label": "Explicit",
                    "provider": "deepseek",
                    "secret": "sk-placeholder",
                    "tag": "Work"
                })
                .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["tag"], "Work");

    let (status, _, body) = send(
        &test.app,
        authorized(Method::PATCH, &format!("/api/v1/accounts/{id}"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"tag": "  "}).to_string()))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().is_some());
}

#[tokio::test]
async fn analytics_groups_and_filters_by_tag() {
    let test = test_app().await;
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let personal = seed_account(&test, "Personal account", "mistral", "Personal").await;
    let work = seed_account(&test, "Work account", "deepseek", "Work").await;

    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &personal,
        "mistral",
        &today,
        Some(2.0),
        Some(1000),
        Some(600),
        Some(400),
    )
    .await
    .expect("usage");
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &work,
        "deepseek",
        &today,
        Some(8.0),
        Some(4000),
        Some(2500),
        Some(1500),
    )
    .await
    .expect("usage");

    let (status, _, body) = send(
        &test.app,
        authorized(Method::GET, "/api/v1/analytics?range=7d&group_by=tag")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total_spend_usd"], 10.0);
    let tags = body["tag_breakdown"].as_array().expect("tag breakdown");
    assert_eq!(tags.len(), 2);
    assert_eq!(tags[0]["tag"], "Work");
    assert_eq!(tags[0]["spend_usd"], 8.0);
    assert!((tags[0]["percentage"].as_f64().expect("percentage") - 80.0).abs() < 1e-6);
    assert_eq!(tags[1]["tag"], "Personal");
    assert_eq!(tags[1]["spend_usd"], 2.0);

    let (status, _, body) = send(
        &test.app,
        authorized(Method::GET, "/api/v1/analytics?range=7d&tag=work")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total_spend_usd"], 8.0);
    assert_eq!(body["provider_breakdown"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["provider_breakdown"][0]["provider"], "deepseek");
    assert!(body["tag_breakdown"].as_array().is_some_and(Vec::is_empty));

    let (status, _, _) = send(
        &test.app,
        authorized(Method::GET, "/api/v1/analytics?group_by=provider")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn local_ollama_report_and_latest_status() {
    let test = test_app().await;

    let (status, _, body) = send(
        &test.app,
        authorized(Method::GET, "/api/v1/local-ollama")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["devices"].as_array().map(Vec::len), Some(0));

    let (status, _, body) = send(
        &test.app,
        authorized(Method::POST, "/api/v1/local-ollama/report")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "device_id": "android-1",
                    "status": "ok",
                    "recorded_at": 1000,
                    "models": [
                        {"model_name": "llama3:8b", "size_bytes": 4700000000i64},
                        {"name": "qwen2.5:3b", "size_bytes": 1900000000i64, "vram_usage_bytes": 1000}
                    ]
                })
                .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["ok"], true);
    assert_eq!(body["models_recorded"], 2);
    assert_eq!(body["recorded_at"], 1000);

    // A newer report replaces the device's model list.
    let (status, _, _) = send(
        &test.app,
        authorized(Method::POST, "/api/v1/local-ollama/report")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "device_id": "android-1",
                    "recorded_at": 2000,
                    "models": [{"model_name": "llama3:8b", "size_bytes": 4700000000i64}]
                })
                .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, body) = send(
        &test.app,
        authorized(Method::GET, "/api/v1/local-ollama")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let devices = body["devices"].as_array().expect("devices");
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0]["device_id"], "android-1");
    assert_eq!(devices[0]["recorded_at"], 2000);
    let models = devices[0]["models"].as_array().expect("models");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0]["model_name"], "llama3:8b");
    assert_eq!(models[0]["size_bytes"], 4700000000i64);

    // Missing credential is rejected (protected like every other API route).
    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/local-ollama")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = send(
        &test.app,
        authorized(Method::POST, "/api/v1/local-ollama/report")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"device_id": "android-1", "models": [{"model_name": ""}]}).to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn api_docs_are_served_publicly() {
    let test = test_app().await;
    let (status, headers, body) = send_raw(
        &test.app,
        request(Method::GET, "/docs")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let content_type = headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(content_type.starts_with("text/html"), "{content_type}");
    assert!(body.contains("LLM Stats REST API"));
    assert!(body.contains("/api/v1/summary"));
    assert!(body.contains("/api/v1/analytics"));
    assert!(body.contains("/api/v1/local-ollama/report"));
}
