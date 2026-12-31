//! Version endpoint contract tests.

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use llm_stats_server::config::SERVER_VERSION;
use serde_json::json;

use common::app::{request, send, test_app};

#[tokio::test]
async fn version_is_public_and_reports_server_version_and_features() {
    let test = test_app().await;
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/version")
            .body(Body::empty())
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["version"], SERVER_VERSION);
    assert_eq!(body["min_client_version"], SERVER_VERSION);
    assert_eq!(
        body["features"],
        json!([
            "badge_text",
            "active_alerts",
            "budget_alerts",
            "usage_analytics",
            "model_breakdown",
            "export",
        ])
    );
}
