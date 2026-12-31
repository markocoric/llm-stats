//! Server-side usage analytics tests (Phase 4).

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use llm_stats_server::analytics::{calculate_analytics, UsageAnalytics};
use llm_stats_server::db::accounts::{self, NewAccount};
use llm_stats_server::db::snapshots::{self, NewSnapshot, STATUS_OK};
use llm_stats_server::routes::api::HistoryPoint;

use common::app::{request, send, test_app, TEST_TOKEN};

fn point(
    fetched_at: &str,
    status: &str,
    unit: &str,
    remaining: Option<f64>,
    limit_total: Option<f64>,
    used: Option<f64>,
) -> HistoryPoint {
    HistoryPoint {
        fetched_at: fetched_at.to_string(),
        status: status.to_string(),
        error_message: None,
        unit: unit.to_string(),
        remaining,
        limit_total,
        used,
        usage_24h_usd: None,
        usage_24h_tokens: None,
        windows: Vec::new(),
    }
}

#[test]
fn analytics_computes_total_burn_rate_and_days_left() {
    let points = vec![
        point(
            "2026-12-07T00:00:00Z",
            "ok",
            "USD",
            Some(90.0),
            Some(100.0),
            Some(10.0),
        ),
        point(
            "2026-12-09T00:00:00Z",
            "ok",
            "USD",
            Some(86.0),
            Some(100.0),
            Some(14.0),
        ),
    ];

    let analytics = calculate_analytics(&points, Some(100.0), Some(86.0)).expect("analytics");
    assert_eq!(
        analytics,
        UsageAnalytics {
            total_used: 4.0,
            avg_daily_usage: 2.0,
            days_until_exhaustion: Some(7.0),
            unit: "USD".to_string(),
        }
    );
}

#[test]
fn analytics_zero_usage_has_no_forecast() {
    let points = vec![
        point(
            "2026-12-07T00:00:00Z",
            "ok",
            "USD",
            Some(100.0),
            Some(100.0),
            Some(0.0),
        ),
        point(
            "2026-12-09T00:00:00Z",
            "ok",
            "USD",
            Some(100.0),
            Some(100.0),
            Some(0.0),
        ),
    ];

    let analytics = calculate_analytics(&points, Some(100.0), Some(100.0)).expect("analytics");
    assert_eq!(analytics.total_used, 0.0);
    assert_eq!(analytics.avg_daily_usage, 0.0);
    assert_eq!(analytics.days_until_exhaustion, None);
    assert_eq!(analytics.unit, "USD");
}

#[test]
fn analytics_returns_none_with_fewer_than_two_points() {
    let empty: Vec<HistoryPoint> = Vec::new();
    assert!(calculate_analytics(&empty, Some(100.0), Some(50.0)).is_none());

    let single = vec![point(
        "2026-12-07T00:00:00Z",
        "ok",
        "USD",
        Some(90.0),
        Some(100.0),
        Some(10.0),
    )];
    assert!(calculate_analytics(&single, Some(100.0), Some(90.0)).is_none());
}

#[test]
fn analytics_falls_back_to_limit_minus_remaining_when_used_is_missing() {
    let points = vec![
        point(
            "2026-12-07T00:00:00Z",
            "ok",
            "USD",
            Some(90.0),
            Some(100.0),
            None,
        ),
        point(
            "2026-12-09T00:00:00Z",
            "ok",
            "USD",
            Some(80.0),
            Some(100.0),
            None,
        ),
    ];

    let analytics = calculate_analytics(&points, Some(100.0), Some(80.0)).expect("analytics");
    assert_eq!(analytics.total_used, 10.0);
    assert_eq!(analytics.avg_daily_usage, 5.0);
    assert_eq!(analytics.days_until_exhaustion, Some(4.0));
}

#[test]
fn analytics_without_limit_has_no_forecast() {
    let points = vec![
        point(
            "2026-12-07T00:00:00Z",
            "ok",
            "PERCENT",
            Some(80.0),
            None,
            Some(20.0),
        ),
        point(
            "2026-12-09T00:00:00Z",
            "ok",
            "PERCENT",
            Some(60.0),
            None,
            Some(40.0),
        ),
    ];

    let analytics = calculate_analytics(&points, None, Some(60.0)).expect("analytics");
    assert_eq!(analytics.total_used, 20.0);
    assert_eq!(analytics.avg_daily_usage, 10.0);
    assert_eq!(analytics.days_until_exhaustion, None);
    assert_eq!(analytics.unit, "PERCENT");
}

#[tokio::test]
async fn history_endpoint_returns_usage_analytics() {
    let test = test_app().await;
    let account = accounts::create(
        &test.db,
        NewAccount {
            label: "Mistral".to_string(),
            provider: "mistral".to_string(),
            encrypted_secret: "ciphertext".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: None,
            sort_order: 0,
        },
    )
    .await
    .expect("create account");

    for (fetched_at, remaining, used) in [
        ("2026-12-29T09:00:00Z", 90.0, 10.0),
        ("2026-12-31T09:00:00Z", 86.0, 14.0),
    ] {
        snapshots::insert(
            &test.db,
            &NewSnapshot {
                account_id: account.id.clone(),
                fetched_at: fetched_at.to_string(),
                status: STATUS_OK.to_string(),
                error_message: None,
                unit: "USD".to_string(),
                remaining: Some(remaining),
                limit_total: Some(100.0),
                used: Some(used),
                secondary_balance: None,
                secondary_label: None,
                reset_at: None,
                usage_24h_usd: None,
                usage_24h_tokens: None,
                raw_json: "{}".to_string(),
            },
        )
        .await
        .expect("insert snapshot");
    }

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(
            Method::GET,
            &format!("/api/v1/accounts/{}/history?range=7d", account.id),
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("history request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let analytics = &body["usage_analytics"];
    assert_eq!(analytics["total_used"], 4.0);
    assert_eq!(analytics["avg_daily_usage"], 2.0);
    assert_eq!(analytics["days_until_exhaustion"], 7.0);
    assert_eq!(analytics["unit"], "USD");
}
