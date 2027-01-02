//! Cross-platform badge vectors executed against the server implementation.
//!
//! The same `tests/badge-cases.json` file drives the Android and macOS client
//! tests, so the server-side `badge_text` must produce byte-identical strings.

mod common;

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use llm_stats_server::db;
use llm_stats_server::db::accounts::{self, NewAccount};
use llm_stats_server::db::snapshots::{self, NewSnapshot, STATUS_OK};
use llm_stats_server::model_breakdown::ModelBreakdownItem;
use llm_stats_server::providers::{ModelUsage, QuotaWindow, Unit};
use llm_stats_server::routes::api::{
    compute_badge_text, AccountView, SnapshotView, SummaryResponse,
};
use serde::Deserialize;
use serde_json::{json, Value};

use common::app::{request, send, test_app, TEST_TOKEN};

#[derive(Debug, Deserialize)]
struct CaseFile {
    cases: Vec<BadgeCase>,
}

#[derive(Debug, Deserialize)]
struct BadgeCase {
    name: String,
    mode: String,
    #[serde(rename = "preferredProvider", default)]
    preferred_provider: String,
    #[serde(rename = "preferredAccountId", default)]
    preferred_account_id: String,
    summary: SummaryFixture,
    expected: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SummaryFixture {
    #[serde(rename = "totals_by_currency", default)]
    totals_by_currency: BTreeMap<String, f64>,
    #[serde(default)]
    accounts: Vec<AccountFixture>,
}

#[derive(Debug, Deserialize)]
struct AccountFixture {
    #[serde(default)]
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    provider: String,
    #[serde(default = "default_enabled")]
    enabled: bool,
    #[serde(default)]
    sort_order: i64,
    #[serde(default)]
    warn_threshold: Option<f64>,
    #[serde(default)]
    is_warning: bool,
    #[serde(default)]
    latest: Option<SnapshotFixture>,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct SnapshotFixture {
    #[serde(default)]
    fetched_at: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    error_message: Option<String>,
    #[serde(default)]
    unit: String,
    #[serde(default)]
    remaining: Option<f64>,
    #[serde(default)]
    limit_total: Option<f64>,
    #[serde(default)]
    used: Option<f64>,
    #[serde(default)]
    secondary_balance: Option<f64>,
    #[serde(default)]
    secondary_label: Option<String>,
    #[serde(default)]
    reset_at: Option<String>,
    #[serde(default)]
    usage_24h_usd: Option<f64>,
    #[serde(default)]
    usage_24h_tokens: Option<i64>,
    #[serde(default)]
    windows: Vec<QuotaWindowFixture>,
}

#[derive(Debug, Deserialize)]
struct QuotaWindowFixture {
    #[serde(default)]
    label: String,
    unit: Unit,
    #[serde(default)]
    remaining: Option<f64>,
    #[serde(default)]
    limit_total: Option<f64>,
    #[serde(default)]
    used: Option<f64>,
    #[serde(default)]
    reset_at: Option<String>,
}

impl From<SummaryFixture> for SummaryResponse {
    fn from(summary: SummaryFixture) -> Self {
        Self {
            generated_at: String::new(),
            totals_by_currency: summary.totals_by_currency,
            has_warnings: false,
            accounts: summary
                .accounts
                .into_iter()
                .map(AccountView::from)
                .collect(),
            total_usage_24h_usd: None,
            provider_usage_24h: Vec::new(),
            badge_text: None,
            active_alerts: Vec::new(),
            budget_alerts: Vec::new(),
        }
    }
}

impl From<AccountFixture> for AccountView {
    fn from(account: AccountFixture) -> Self {
        Self {
            id: account.id,
            label: account.label,
            provider: account.provider,
            enabled: account.enabled,
            sort_order: account.sort_order,
            tag: "Personal".to_string(),
            warn_threshold: account.warn_threshold,
            is_warning: account.is_warning,
            config: Value::Null,
            created_at: String::new(),
            updated_at: String::new(),
            plan_id: None,
            conversion_rate: None,
            api_conversion_rate: None,
            vibe_conversion_rate: None,
            latest: account.latest.map(SnapshotView::from),
        }
    }
}

impl From<SnapshotFixture> for SnapshotView {
    fn from(snapshot: SnapshotFixture) -> Self {
        Self {
            fetched_at: snapshot.fetched_at,
            status: snapshot.status,
            error_message: snapshot.error_message,
            unit: snapshot.unit,
            remaining: snapshot.remaining,
            limit_total: snapshot.limit_total,
            used: snapshot.used,
            secondary_balance: snapshot.secondary_balance,
            secondary_label: snapshot.secondary_label,
            reset_at: snapshot.reset_at,
            usage_24h_usd: snapshot.usage_24h_usd,
            usage_24h_tokens: snapshot.usage_24h_tokens,
            windows: snapshot
                .windows
                .into_iter()
                .map(QuotaWindow::from)
                .collect(),
            model_usage: Vec::<ModelUsage>::new(),
            model_breakdown: Vec::<ModelBreakdownItem>::new(),
            rate_limit_remaining: None,
            rate_limit_limit: None,
            rate_limit_reset: None,
            rate_limit_remaining_requests: None,
            rate_limit_limit_requests: None,
            rate_limit_remaining_tokens: None,
            rate_limit_limit_tokens: None,
        }
    }
}

impl From<QuotaWindowFixture> for QuotaWindow {
    fn from(window: QuotaWindowFixture) -> Self {
        Self {
            label: window.label,
            unit: window.unit,
            remaining: window.remaining,
            limit_total: window.limit_total,
            used: window.used,
            reset_at: window.reset_at,
        }
    }
}

fn load_cases() -> Vec<BadgeCase> {
    let file: CaseFile = serde_json::from_str(include_str!("../../tests/badge-cases.json"))
        .expect("tests/badge-cases.json must be valid JSON");
    assert!(file.cases.len() >= 10, "expected at least 10 badge vectors");
    file.cases
}

#[test]
fn vectors_file_is_present_and_well_formed() {
    for case in load_cases() {
        assert!(!case.name.is_empty());
        assert!(
            ["total", "preferredProvider", "lowestPercent", "account"]
                .contains(&case.mode.as_str()),
            "{}: unknown mode {}",
            case.name,
            case.mode
        );
    }
}

#[test]
fn badge_matches_every_vector() {
    let mut failures = Vec::new();
    for case in load_cases() {
        let summary: SummaryResponse = case.summary.into();
        let actual = compute_badge_text(
            &summary,
            &case.mode,
            &case.preferred_provider,
            &case.preferred_account_id,
        );
        if actual != case.expected {
            failures.push(format!(
                "{}: expected {:?} but was {:?}",
                case.name, case.expected, actual
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "badge drifted from the shared vectors:\n{}",
        failures.join("\n")
    );
}

#[test]
fn badge_total_usd() {
    let summary = load_cases()
        .into_iter()
        .find(|case| case.name == "account_mode_prefers_usd_over_cny_in_total_fallback")
        .expect("vector exists");
    let summary: SummaryResponse = summary.summary.into();
    assert_eq!(
        compute_badge_text(&summary, "total", "", ""),
        Some("7.56 USD".to_string())
    );
}

#[test]
fn badge_account_percent_windows() {
    let case = load_cases()
        .into_iter()
        .find(|case| case.name == "account_mode_deduplicates_window_equal_to_primary")
        .expect("vector exists");
    let summary: SummaryResponse = case.summary.into();
    assert_eq!(
        compute_badge_text(&summary, "account", "ollama", "acc-ollama-personal"),
        Some("O 98% · 75%".to_string())
    );
}

#[tokio::test]
async fn summary_endpoint_computes_badge_text_from_query_preferences() {
    let test = test_app().await;

    let account = accounts::create(
        &test.db,
        NewAccount {
            label: "DeepSeek PAYG".to_string(),
            provider: "deepseek".to_string(),
            encrypted_secret: "placeholder".to_string(),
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
    .expect("account");

    snapshots::insert(
        &test.db,
        &NewSnapshot {
            account_id: account.id.clone(),
            fetched_at: db::now_rfc3339(),
            status: STATUS_OK.to_string(),
            error_message: None,
            unit: "USD".to_string(),
            remaining: Some(12.5),
            limit_total: None,
            used: None,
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
            raw_json: json!({}).to_string(),
        },
    )
    .await
    .expect("snapshot");

    let auth = format!("Bearer {TEST_TOKEN}");

    let (status, _, body) = send(
        &test.app,
        request(
            Method::GET,
            &format!(
                "/api/v1/summary?badge_mode=account&preferred_provider=deepseek&preferred_account_id={}",
                account.id
            ),
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["badge_text"], "DS 12.5 USD");

    // Without badge_mode the field stays null, so older/unknown clients keep
    // their local calculation.
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["badge_text"].is_null());
}
