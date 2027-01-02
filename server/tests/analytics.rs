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
            tag: "Personal".to_string(),
            plan_id: None,
            conversion_rate: None,
            api_conversion_rate: None,
            vibe_conversion_rate: None,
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

#[tokio::test]
async fn analytics_endpoint_aggregates_daily_usage_for_7d() {
    use chrono::{Duration, Utc};
    use llm_stats_server::db::daily_usage;

    let test = test_app().await;
    let mistral = accounts::create(
        &test.db,
        NewAccount {
            label: "Mistral".to_string(),
            provider: "mistral".to_string(),
            encrypted_secret: "ciphertext".to_string(),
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
    .expect("create mistral account");
    let deepseek = accounts::create(
        &test.db,
        NewAccount {
            label: "DeepSeek".to_string(),
            provider: "deepseek".to_string(),
            encrypted_secret: "ciphertext".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: None,
            sort_order: 1,
            tag: "Personal".to_string(),
            plan_id: None,
            conversion_rate: None,
            api_conversion_rate: None,
            vibe_conversion_rate: None,
        },
    )
    .await
    .expect("create deepseek account");

    let today = Utc::now().date_naive();
    let day = |offset: i64| {
        (today + Duration::days(offset))
            .format("%Y-%m-%d")
            .to_string()
    };

    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &mistral.id,
        "mistral",
        &day(0),
        Some(2.0),
        Some(100),
        None,
        None,
    )
    .await
    .expect("upsert");
    // Same day, lower reading: MAX semantics must keep 2.0.
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &mistral.id,
        "mistral",
        &day(0),
        Some(1.0),
        Some(50),
        None,
        None,
    )
    .await
    .expect("upsert");
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &mistral.id,
        "mistral",
        &day(-1),
        Some(3.0),
        Some(200),
        None,
        None,
    )
    .await
    .expect("upsert");
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &deepseek.id,
        "deepseek",
        &day(0),
        Some(5.0),
        Some(400),
        None,
        None,
    )
    .await
    .expect("upsert");
    // Outside the 7d window.
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &deepseek.id,
        "deepseek",
        &day(-10),
        Some(99.0),
        Some(999),
        None,
        None,
    )
    .await
    .expect("upsert");

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/analytics?range=7d")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("analytics request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["range"], "7d");
    assert_eq!(body["total_spend_usd"], 10.0);
    assert_eq!(body["total_tokens"], 700);
    assert_eq!(body["total_input_tokens"], 0);
    assert_eq!(body["total_output_tokens"], 750);
    assert_eq!(body["tokens_per_dollar"], 70.0);

    let daily = body["daily_data"].as_array().expect("daily_data");
    assert_eq!(daily.len(), 2);
    assert_eq!(daily[0]["date"], day(-1));
    assert_eq!(daily[0]["spend_usd"], 3.0);
    assert_eq!(daily[0]["output_tokens"], 200);
    assert_eq!(daily[1]["date"], day(0));
    assert_eq!(daily[1]["spend_usd"], 7.0);
    assert_eq!(daily[1]["tokens"], 500);
    assert_eq!(daily[1]["input_tokens"], 0);
    assert_eq!(daily[1]["output_tokens"], 550);

    let breakdown = body["provider_breakdown"].as_array().expect("breakdown");
    assert_eq!(breakdown.len(), 2);
    assert_eq!(breakdown[0]["provider"], "deepseek");
    assert_eq!(breakdown[0]["spend_usd"], 5.0);
    assert_eq!(breakdown[0]["percentage"], 50.0);
    assert_eq!(breakdown[1]["provider"], "mistral");
    assert_eq!(breakdown[1]["spend_usd"], 5.0);
}

#[tokio::test]
async fn analytics_endpoint_rejects_invalid_ranges() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");
    for query in [
        "range=1y",
        "range=custom",
        "from=2026-12-01",
        "from=bad&to=2026-12-02",
    ] {
        let (status, _, _) = send(
            &test.app,
            request(Method::GET, &format!("/api/v1/analytics?{query}"))
                .header("authorization", auth.as_str())
                .body(Body::empty())
                .expect("analytics request"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "query={query}");
    }
}

#[tokio::test]
async fn analytics_endpoint_reports_input_output_token_split() {
    use chrono::Utc;
    use llm_stats_server::db::daily_usage;

    let test = test_app().await;
    let account = accounts::create(
        &test.db,
        NewAccount {
            label: "Ollama".to_string(),
            provider: "ollama".to_string(),
            encrypted_secret: "ciphertext".to_string(),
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

    let today = Utc::now().format("%Y-%m-%d").to_string();
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &account.id,
        "ollama",
        &today,
        Some(2.0),
        Some(300),
        Some(100),
        Some(200),
    )
    .await
    .expect("upsert");

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/analytics?range=24h")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("analytics request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total_input_tokens"], 100);
    assert_eq!(body["total_output_tokens"], 200);
    assert_eq!(body["total_tokens"], 300);
    assert_eq!(body["tokens_per_dollar"], 150.0);

    let daily = body["daily_data"].as_array().expect("daily_data");
    assert_eq!(daily[0]["input_tokens"], 100);
    assert_eq!(daily[0]["output_tokens"], 200);
}

#[tokio::test]
async fn analytics_endpoint_prefers_total_usage_over_max() {
    use chrono::Utc;
    use llm_stats_server::db::daily_usage;

    let test = test_app().await;
    let account = accounts::create(
        &test.db,
        NewAccount {
            label: "Ollama".to_string(),
            provider: "ollama".to_string(),
            encrypted_secret: "ciphertext".to_string(),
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

    let today = Utc::now().format("%Y-%m-%d").to_string();
    // Legacy max reading is 2.0, but two quota drops sum to 6.0.
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &account.id,
        "ollama",
        &today,
        Some(2.0),
        Some(100),
        None,
        None,
    )
    .await
    .expect("upsert");
    for delta in [4.0, 2.0] {
        daily_usage::increment_total_usage_for_date(&test.db, &account.id, "ollama", &today, delta)
            .await
            .expect("increment");
    }

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/analytics?range=24h")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("analytics request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total_spend_usd"], 6.0);
    let daily = body["daily_data"].as_array().expect("daily_data");
    assert_eq!(daily[0]["spend_usd"], 6.0);
}

#[tokio::test]
async fn analytics_endpoint_returns_per_quota_breakdown() {
    use llm_stats_server::db::daily_usage;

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
            tag: "Personal".to_string(),
            plan_id: None,
            conversion_rate: None,
            api_conversion_rate: None,
            vibe_conversion_rate: None,
        },
    )
    .await
    .expect("create account");

    daily_usage::increment_total_usage(
        &test.db,
        &account.id,
        "mistral",
        Some("api_budget"),
        3.0,
        0,
        false,
    )
    .await
    .expect("api budget");
    daily_usage::increment_total_usage(
        &test.db,
        &account.id,
        "mistral",
        Some("vibe_budget"),
        2.0,
        0,
        false,
    )
    .await
    .expect("vibe budget");

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/analytics?range=24h")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("analytics request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total_spend_usd"], 5.0);

    let breakdown = body["provider_breakdown"].as_array().expect("breakdown");
    assert_eq!(breakdown.len(), 1);
    assert_eq!(breakdown[0]["provider"], "mistral");
    assert_eq!(breakdown[0]["quotas"].as_array().map(Vec::len), Some(2));
    assert_eq!(breakdown[0]["quotas"][0]["quota_type"], "api_budget");
    assert_eq!(breakdown[0]["quotas"][0]["quota_label"], "API Budget");
    assert_eq!(breakdown[0]["quotas"][0]["usage_usd"], 3.0);
    assert_eq!(breakdown[0]["quotas"][1]["quota_type"], "vibe_budget");
    assert_eq!(breakdown[0]["quotas"][1]["quota_label"], "Vibe Budget");
    assert_eq!(breakdown[0]["quotas"][1]["usage_usd"], 2.0);

    let usage = body["provider_usage"].as_array().expect("provider usage");
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0]["provider"], "mistral");
    assert_eq!(usage[0]["total_usage_usd"], 5.0);
    assert_eq!(usage[0]["quotas"].as_array().map(Vec::len), Some(2));
}
