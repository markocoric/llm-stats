//! Cost intelligence endpoint tests (Phase 2, Item #13).

mod common;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use chrono::Utc;
use llm_stats_server::db::accounts::{self, NewAccount};
use llm_stats_server::db::daily_usage::{self, DailyUsage};
use llm_stats_server::routes::cost_intelligence::{calculate_cost_intelligence, PricingData};

use common::app::{request, send, test_app, TEST_TOKEN};

fn usage(provider: &str, date: &str, spend_usd: f64, tokens: i64) -> DailyUsage {
    DailyUsage {
        id: format!("{provider}-{date}"),
        account_id: format!("acct-{provider}"),
        provider: provider.to_string(),
        date: date.to_string(),
        quota_type: None,
        max_usage_24h_usd: spend_usd,
        total_usage_usd: 0.0,
        max_usage_24h_tokens: tokens,
        total_tokens: 0,
        input_tokens: 0,
        output_tokens: tokens,
        snapshot_count: 1,
        is_estimated: false,
        created_at: 0,
    }
}

fn pricing_from_json(raw: &str) -> PricingData {
    serde_json::from_str(raw).expect("valid pricing JSON")
}

const MOCK_PRICING: &str = r#"{
  "providers": {
    "openai": { "avg_input": 15.0, "avg_output": 60.0, "currency": "USD" },
    "deepseek": { "avg_input": 1.0, "avg_output": 2.0, "currency": "USD" },
    "mistral": { "avg_input": 5.0, "avg_output": 15.0, "currency": "USD" },
    "ollama": { "avg_input": 0.0, "avg_output": 0.0, "currency": "USD", "note": "Localhost, free" }
  }
}"#;

#[test]
fn cost_intelligence_classifies_expensive_and_good_deals() {
    let pricing = pricing_from_json(MOCK_PRICING);
    let records = vec![
        usage("openai", "2026-12-30", 25.0, 1_000_000),
        usage("mistral", "2026-12-30", 20.0, 1_000_000),
        usage("deepseek", "2026-12-30", 1.5, 1_000_000),
    ];

    let response = calculate_cost_intelligence(&records, &pricing);

    assert_eq!(response.period, "30d");
    assert_eq!(response.total_spend, 46.5);
    assert_eq!(response.total_tokens, 3_000_000);
    assert_eq!(response.providers.len(), 3);

    let openai = &response.providers[0];
    assert_eq!(openai.name, "openai");
    assert_eq!(openai.your_cost_per_m, 25.0);
    assert_eq!(openai.market_avg_per_m, 37.5);
    assert_eq!(openai.status, "good");
    assert_eq!(openai.recommendation.as_deref(), Some("Great deal!"));
    assert!((openai.diff_percentage - (-33.333_333)).abs() < 0.001);

    let mistral = &response.providers[1];
    assert_eq!(mistral.name, "mistral");
    assert_eq!(mistral.your_cost_per_m, 20.0);
    assert_eq!(mistral.market_avg_per_m, 10.0);
    assert_eq!(mistral.status, "expensive");
    assert_eq!(
        mistral.recommendation.as_deref(),
        Some("Expensive: Consider switching to DeepSeek.")
    );
    assert!((mistral.diff_percentage - 100.0).abs() < 0.001);

    let deepseek = &response.providers[2];
    assert_eq!(deepseek.name, "deepseek");
    assert_eq!(deepseek.status, "good");
    assert_eq!(deepseek.recommendation, None);
}

#[test]
fn cost_intelligence_sums_provider_records_and_handles_zero_tokens() {
    let pricing = pricing_from_json(MOCK_PRICING);
    let records = vec![
        usage("mistral", "2026-12-29", 2.0, 100_000),
        usage("mistral", "2026-12-30", 3.0, 150_000),
        usage("ollama", "2026-12-30", 0.0, 0),
    ];

    let response = calculate_cost_intelligence(&records, &pricing);

    assert_eq!(response.total_spend, 5.0);
    assert_eq!(response.total_tokens, 250_000);

    let mistral = response
        .providers
        .iter()
        .find(|provider| provider.name == "mistral")
        .expect("mistral row");
    assert_eq!(mistral.your_cost_per_m, 20.0);
    assert_eq!(mistral.status, "expensive");

    let ollama = response
        .providers
        .iter()
        .find(|provider| provider.name == "ollama")
        .expect("ollama row");
    assert_eq!(ollama.your_cost_per_m, 0.0);
    assert_eq!(ollama.market_avg_per_m, 0.0);
    assert_eq!(ollama.diff_percentage, 0.0);
    assert_eq!(ollama.status, "good");
    assert_eq!(ollama.recommendation, None);
}

#[test]
fn cost_intelligence_maps_aliased_provider_names_to_pricing() {
    let pricing = pricing_from_json(
        r#"{
          "providers": {
            "qwen": { "avg_input": 2.0, "avg_output": 6.0, "currency": "USD" },
            "kimi": { "avg_input": 4.0, "avg_output": 12.0, "currency": "USD" }
          }
        }"#,
    );
    let records = vec![
        usage("qwen_token_plan", "2026-12-30", 5.0, 1_000_000),
        usage("kimi_coding", "2026-12-30", 9.0, 1_000_000),
    ];

    let response = calculate_cost_intelligence(&records, &pricing);

    let qwen = response
        .providers
        .iter()
        .find(|provider| provider.name == "qwen_token_plan")
        .expect("qwen row");
    assert_eq!(qwen.market_avg_per_m, 4.0);
    assert_eq!(qwen.status, "good");

    let kimi = response
        .providers
        .iter()
        .find(|provider| provider.name == "kimi_coding")
        .expect("kimi row");
    assert_eq!(kimi.market_avg_per_m, 8.0);
    assert_eq!(kimi.status, "good");
}

#[tokio::test]
async fn cost_intelligence_endpoint_returns_provider_comparison() {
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

    let today = Utc::now().format("%Y-%m-%d").to_string();
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &mistral.id,
        "mistral",
        &today,
        Some(20.0),
        Some(1_000_000),
        None,
        None,
    )
    .await
    .expect("upsert mistral");
    daily_usage::upsert_daily_usage_for_date(
        &test.db,
        &deepseek.id,
        "deepseek",
        &today,
        Some(1.0),
        Some(500_000),
        None,
        None,
    )
    .await
    .expect("upsert deepseek");

    let auth = format!("Bearer {TEST_TOKEN}");
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/cost-intelligence")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("cost intelligence request"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["period"], "30d");
    assert_eq!(body["total_spend"], 21.0);
    assert_eq!(body["total_tokens"], 1_500_000);

    let providers = body["providers"].as_array().expect("providers");
    assert_eq!(providers.len(), 2);

    assert_eq!(providers[0]["name"], "mistral");
    assert_eq!(providers[0]["your_cost_per_m"], 20.0);
    assert_eq!(providers[0]["market_avg_per_m"], 10.0);
    assert_eq!(providers[0]["status"], "expensive");
    assert_eq!(
        providers[0]["recommendation"],
        "Expensive: Consider switching to DeepSeek."
    );

    assert_eq!(providers[1]["name"], "deepseek");
    assert_eq!(providers[1]["your_cost_per_m"], 2.0);
    assert_eq!(providers[1]["market_avg_per_m"], 1.5);
    assert_eq!(providers[1]["status"], "good");
    assert!(providers[1]["recommendation"].is_null());
}

#[tokio::test]
async fn cost_intelligence_endpoint_requires_authentication() {
    let test = test_app().await;
    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/cost-intelligence")
            .body(Body::empty())
            .expect("cost intelligence request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
