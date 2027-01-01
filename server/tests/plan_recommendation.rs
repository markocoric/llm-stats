//! Plan recommendation endpoint tests (Phase 2, Item #5).

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use chrono::Utc;
use llm_stats_server::db::accounts::{self, NewAccount};
use llm_stats_server::db::daily_usage::{self, DailyUsage};
use llm_stats_server::routes::plan_recommendation::{calculate_plan_recommendations, PlansData};

use common::app::{request, send, test_app, TEST_TOKEN};

fn usage(provider: &str, date: &str, spend_usd: f64) -> DailyUsage {
    DailyUsage {
        id: format!("{provider}-{date}"),
        account_id: format!("acct-{provider}"),
        provider: provider.to_string(),
        date: date.to_string(),
        quota_type: None,
        max_usage_24h_usd: spend_usd,
        total_usage_usd: 0.0,
        max_usage_24h_tokens: 0,
        total_tokens: 0,
        input_tokens: 0,
        output_tokens: 0,
        snapshot_count: 1,
        is_estimated: false,
        created_at: 0,
    }
}

const MOCK_PLANS: &str = r#"{
  "plans": [
    {
      "provider": "openai",
      "name": "ChatGPT Plus",
      "monthly_cost_usd": 20.0,
      "benefits": ["Priority access"],
      "break_even_usage_usd": 20.0
    },
    {
      "provider": "mistral",
      "name": "Mistral Le Chat Premium",
      "monthly_cost_usd": 20.0,
      "benefits": ["Higher limits"],
      "break_even_usage_usd": 20.0
    }
  ]
}"#;

fn plans_from_json(raw: &str) -> PlansData {
    serde_json::from_str(raw).expect("valid plans JSON")
}

#[test]
fn plan_recommendation_switches_when_spend_exceeds_break_even() {
    let plans = plans_from_json(MOCK_PLANS);
    // 90 days at $1.50/day => $45/month average for OpenAI.
    let openai_records: Vec<DailyUsage> = (0..90)
        .map(|day| usage("openai", &format!("2026-10-{:02}", day % 28 + 1), 1.5))
        .collect();
    // 90 days at $0.333.../day => $10/month average for Mistral.
    let mistral_records: Vec<DailyUsage> = (0..90)
        .map(|day| {
            usage(
                "mistral",
                &format!("2026-10-{:02}", day % 28 + 1),
                10.0 / 30.0,
            )
        })
        .collect();
    let mut records = openai_records;
    records.extend(mistral_records);

    let response = calculate_plan_recommendations(&records, &plans);

    assert_eq!(response.period_days, 90);
    assert_eq!(response.recommendations.len(), 2);

    let openai = &response.recommendations[0];
    assert_eq!(openai.provider, "openai");
    assert_eq!(openai.current_avg_monthly_spend, 45.0);
    assert_eq!(openai.plan_name, "ChatGPT Plus");
    assert_eq!(openai.plan_cost, 20.0);
    assert_eq!(openai.potential_savings, 25.0);
    assert_eq!(openai.action, "switch");
    assert_eq!(
        openai.message,
        "Switch to ChatGPT Plus to save $25.00/month."
    );

    let mistral = &response.recommendations[1];
    assert_eq!(mistral.provider, "mistral");
    assert_eq!(mistral.current_avg_monthly_spend, 10.0);
    assert_eq!(mistral.potential_savings, -10.0);
    assert_eq!(mistral.action, "stay_payg");
    assert_eq!(mistral.message, "PAYG is currently cheaper for you.");
}

#[test]
fn plan_recommendation_treats_missing_provider_spend_as_zero() {
    let plans = plans_from_json(MOCK_PLANS);
    let response = calculate_plan_recommendations(&[], &plans);

    assert_eq!(response.recommendations.len(), 2);
    for recommendation in &response.recommendations {
        assert_eq!(recommendation.current_avg_monthly_spend, 0.0);
        assert_eq!(recommendation.potential_savings, -20.0);
        assert_eq!(recommendation.action, "stay_payg");
    }
}

#[tokio::test]
async fn plan_recommendation_endpoint_returns_recommendations() {
    let test = test_app().await;
    let openai = accounts::create(
        &test.db,
        NewAccount {
            label: "OpenAI".to_string(),
            provider: "openai".to_string(),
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
    .expect("create openai account");
    let mistral = accounts::create(
        &test.db,
        NewAccount {
            label: "Mistral".to_string(),
            provider: "mistral".to_string(),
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
    .expect("create mistral account");

    let today = Utc::now().format("%Y-%m-%d").to_string();
    // One active day: $90 / 90 days * 30 = $30/month average.
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &openai.id,
        "openai",
        &today,
        Some(90.0),
        Some(1000),
        None,
        None,
    )
    .await
    .expect("upsert openai");
    // One active day: $30 / 90 days * 30 = $10/month average.
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &mistral.id,
        "mistral",
        &today,
        Some(30.0),
        Some(1000),
        None,
        None,
    )
    .await
    .expect("upsert mistral");

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/plan-recommendation")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("plan recommendation request"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["period_days"], 90);

    let recommendations = body["recommendations"].as_array().expect("recommendations");
    assert_eq!(recommendations.len(), 3);

    assert_eq!(recommendations[0]["provider"], "openai");
    assert_eq!(recommendations[0]["current_avg_monthly_spend"], 30.0);
    assert_eq!(recommendations[0]["plan_name"], "ChatGPT Plus");
    assert_eq!(recommendations[0]["plan_cost"], 20.0);
    assert_eq!(recommendations[0]["potential_savings"], 10.0);
    assert_eq!(recommendations[0]["action"], "switch");
    assert_eq!(
        recommendations[0]["message"],
        "Switch to ChatGPT Plus to save $10.00/month."
    );

    assert_eq!(recommendations[1]["provider"], "mistral");
    assert_eq!(recommendations[1]["current_avg_monthly_spend"], 10.0);
    assert_eq!(recommendations[1]["potential_savings"], -10.0);
    assert_eq!(recommendations[1]["action"], "stay_payg");
    assert_eq!(
        recommendations[1]["message"],
        "PAYG is currently cheaper for you."
    );

    assert_eq!(recommendations[2]["provider"], "anthropic");
    assert_eq!(recommendations[2]["current_avg_monthly_spend"], 0.0);
    assert_eq!(recommendations[2]["action"], "stay_payg");
}

#[tokio::test]
async fn plan_recommendation_endpoint_requires_authentication() {
    let test = test_app().await;
    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/plan-recommendation")
            .body(Body::empty())
            .expect("plan recommendation request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
