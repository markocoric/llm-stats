//! Pricing history endpoint and repository tests (Phase 2, Item #15).

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use chrono::Utc;
use llm_stats_server::db::pricing_history;

use common::app::{request, send, test_app, TEST_TOKEN};

#[tokio::test]
async fn record_pricing_adds_one_row_per_provider_and_get_returns_points() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let (status, _, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/admin/record-pricing")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("record pricing request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["recorded"], 11);
    assert!(body["recorded_at"]
        .as_str()
        .is_some_and(|value| value.ends_with('Z')));

    let (status, _, body) = send(
        &test.app,
        request(
            Method::GET,
            "/api/v1/pricing-history?provider=openai&range=30d",
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("pricing history request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let points = body.as_array().expect("points array");
    assert_eq!(points.len(), 1);
    assert_eq!(points[0]["input_price"], 15.0);
    assert_eq!(points[0]["output_price"], 60.0);
    assert!(points[0]["date"]
        .as_str()
        .is_some_and(|value| value.ends_with('Z')));

    // An unknown provider has no recorded points.
    let (status, _, body) = send(
        &test.app,
        request(
            Method::GET,
            "/api/v1/pricing-history?provider=unknown&range=30d",
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("unknown provider request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_array().map(Vec::len), Some(0));
}

#[tokio::test]
async fn pricing_history_records_accumulate_and_respect_range() {
    let test = test_app().await;
    let now = Utc::now().timestamp();

    pricing_history::record_snapshot(&test.db, "openai", 10.0, 40.0, now - 120 * 86_400)
        .await
        .expect("old snapshot");
    pricing_history::record_snapshot(&test.db, "openai", 12.0, 48.0, now - 10 * 86_400)
        .await
        .expect("recent snapshot");
    pricing_history::record_snapshot(&test.db, "openai", 15.0, 60.0, now)
        .await
        .expect("current snapshot");

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(
            Method::GET,
            "/api/v1/pricing-history?provider=openai&range=30d",
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("pricing history request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let points = body.as_array().expect("points array");
    assert_eq!(points.len(), 2);
    assert_eq!(points[0]["input_price"], 12.0);
    assert_eq!(points[1]["input_price"], 15.0);

    let (status, _, body) = send(
        &test.app,
        request(
            Method::GET,
            "/api/v1/pricing-history?provider=openai&range=all",
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("pricing history request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_array().map(Vec::len), Some(3));
}

#[tokio::test]
async fn pricing_history_validates_query_and_requires_auth() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/pricing-history")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("missing provider request"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &test.app,
        request(
            Method::GET,
            "/api/v1/pricing-history?provider=openai&range=1y",
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("invalid range request"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/pricing-history?provider=openai")
            .body(Body::empty())
            .expect("unauthenticated get request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = send(
        &test.app,
        request(Method::POST, "/api/v1/admin/record-pricing")
            .body(Body::empty())
            .expect("unauthenticated post request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn pricing_history_repository_round_trips_rows() {
    let test = test_app().await;

    pricing_history::record_snapshot(&test.db, "deepseek", 1.0, 2.0, 100)
        .await
        .expect("record");
    pricing_history::record_snapshot(&test.db, "deepseek", 1.5, 3.0, 200)
        .await
        .expect("record");
    pricing_history::record_snapshot(&test.db, "openai", 15.0, 60.0, 300)
        .await
        .expect("record");

    let records = pricing_history::get_history(&test.db, "deepseek", None)
        .await
        .expect("history");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].avg_input_price, 1.0);
    assert_eq!(records[0].avg_output_price, 2.0);
    assert_eq!(records[0].recorded_at, 100);
    assert_eq!(records[1].avg_input_price, 1.5);

    let filtered = pricing_history::get_history(&test.db, "deepseek", Some(150))
        .await
        .expect("filtered history");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].recorded_at, 200);
}
