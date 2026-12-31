//! Mistral (API budget + Vibe Code) adapter.
//!
//! Official billing endpoints:
//!
//! * `GET https://api.mistral.ai/v1/billing/budget` — the monthly USD budgets
//!   (`api_budget` and `vibe_budget`), each with its own `windows[]`.
//! * `GET https://api.mistral.ai/v1/billing/subscription` — the plan name
//!   (`plan_name`), kept in the raw payload as `llm_stats_plan_name`.
//!
//! Amounts are in **USD** (`windows[].used` and `initial_budget` are money,
//! never percentages). When present, `windows[].used` is authoritative and
//! `usage_percentage` is only a fallback used to derive the spent amount when
//! the count is missing.
//!
//! The primary metric is `api_budget`: `remaining = initial_budget - used` and
//! `limit_total = initial_budget`. `vibe_budget` and the individual budget
//! windows are exposed as [`QuotaWindow`]s.
//!
//! There is no `base_url` override: `config_json` is writable with any API
//! credential, so a configurable host would let a dashboard write leak the
//! Bearer secret to an arbitrary server.

use serde_json::Value;

use super::{
    as_amount, get_json_keep_forbidden, get_json_keep_forbidden_meta, safe_div, safe_mul, safe_sub,
    NormalizedSnapshot, ProviderError, QuotaBalance, QuotaWindow, RateLimitInfo, Unit,
};

const BASE_URL: &str = "https://api.mistral.ai";
const BUDGET_PATH: &str = "/v1/billing/budget";
const SUBSCRIPTION_PATH: &str = "/v1/billing/subscription";

/// Raw-payload marker naming the product, mirroring MiniMax's
/// `llm_stats_product`.
const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT: &str = "mistral";
/// Plan name from `/v1/billing/subscription`, stored in the raw payload.
const PLAN_KEY: &str = "llm_stats_plan_name";
/// Non-fatal failure of the secondary subscription lookup.
const SUBSCRIPTION_ERROR_KEY: &str = "subscription_error";

const VIBE_LABEL: &str = "Vibe Code monthly";
const FORBIDDEN_HINT: &str = "Mistral API key lacks see_org_inference_usage permission";

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    // No config keys are read on purpose: no `base_url` override (it would leak
    // the Bearer secret to a host chosen by a dashboard write).
    let _ = config;
    fetch_with_base(client, BASE_URL, secret).await
}

async fn fetch_with_base(
    client: &reqwest::Client,
    base_url: &str,
    secret: &str,
) -> Result<NormalizedSnapshot, ProviderError> {
    if secret.trim().is_empty() {
        return Err(ProviderError::Config(
            "a Mistral API key is required".to_string(),
        ));
    }

    let budget_url = format!("{base_url}{BUDGET_PATH}");
    let (budget, rate_limit) = match get_json_keep_forbidden_meta(client, &budget_url, secret).await
    {
        Ok(result) => result,
        Err(ProviderError::HttpStatus { status: 403, .. }) => {
            return Err(ProviderError::Config(FORBIDDEN_HINT.to_string()));
        }
        Err(error) => return Err(error),
    };
    let mut snapshot = normalize(&budget)?;
    apply_rate_limit(&mut snapshot, rate_limit);

    // Subscription details are a bonus; a failure there must not hide a valid
    // budget reading.
    let subscription_url = format!("{base_url}{SUBSCRIPTION_PATH}");
    match get_json_keep_forbidden(client, &subscription_url, secret).await {
        Ok(subscription) => {
            if let Some(plan) = subscription.get("plan_name").and_then(Value::as_str) {
                if let Some(object) = snapshot.raw_json.as_object_mut() {
                    object.insert(PLAN_KEY.to_string(), Value::String(plan.to_string()));
                }
            }
        }
        Err(error) => {
            tracing::warn!(%error, provider = "mistral", "subscription endpoint failed");
            if let Some(object) = snapshot.raw_json.as_object_mut() {
                object.insert(
                    SUBSCRIPTION_ERROR_KEY.to_string(),
                    Value::String(error.to_string()),
                );
            }
        }
    }

    Ok(snapshot)
}

fn apply_rate_limit(snapshot: &mut NormalizedSnapshot, rate_limit: Option<RateLimitInfo>) {
    if let Some(info) = rate_limit {
        snapshot.rate_limit_remaining = Some(info.remaining);
        snapshot.rate_limit_limit = Some(info.limit);
        snapshot.rate_limit_reset = Some(info.reset);
    }
}

/// Turns a Mistral budget payload into a snapshot.
///
/// Pure so the parser stays testable without a network.
fn normalize(value: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let api_budget = value.get("api_budget").ok_or_else(|| {
        ProviderError::InvalidResponse("mistral billing payload had no api_budget".to_string())
    })?;

    let initial_budget = api_budget
        .get("initial_budget")
        .and_then(as_amount)
        .ok_or_else(|| {
            ProviderError::InvalidResponse("mistral api_budget had no initial_budget".to_string())
        })?;

    let used = budget_used(api_budget);
    let remaining = match used {
        Some(used) => safe_sub(initial_budget, used),
        // A zero budget has no remaining money even when the spent count is
        // absent.
        None if initial_budget == 0.0 => Some(0.0),
        None => None,
    };
    let reset_at = api_budget
        .get("reset_at")
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(PRODUCT_KEY.to_string(), Value::String(PRODUCT.to_string()));
    }

    Ok(NormalizedSnapshot {
        unit: Unit::Usd,
        remaining,
        limit_total: Some(initial_budget),
        used,
        secondary_balance: None,
        secondary_label: None,
        reset_at,
        usage_24h_usd: None,
        usage_24h_tokens: None,
        input_tokens: None,
        output_tokens: None,
        rate_limit_remaining: None,
        rate_limit_limit: None,
        rate_limit_reset: None,
        raw_json: raw,
    })
}

/// Spent amount of one budget object, in USD.
///
/// `windows[].used` is authoritative; `usage_percentage` is only a fallback so
/// a percentage rounding difference can never override the recorded amount.
fn budget_used(budget: &Value) -> Option<f64> {
    if let Some(used) = budget
        .get("windows")
        .and_then(Value::as_array)
        .and_then(|windows| {
            windows
                .iter()
                .find_map(|window| window.get("used").and_then(as_amount))
        })
    {
        return Some(used);
    }

    let initial = budget.get("initial_budget").and_then(as_amount)?;
    let percentage = budget.get("usage_percentage").and_then(as_amount)?;
    safe_mul(initial, percentage).and_then(|product| safe_div(product, 100.0))
}

/// Independently tracked Mistral quotas: the API budget and Vibe Code budget.
///
/// The two budgets are independent, so their spend must never be merged into a
/// single quota row.
pub(crate) fn quota_balances(raw: &Value) -> Vec<QuotaBalance> {
    let mut balances = Vec::new();

    if let Some(api_budget) = raw.get("api_budget") {
        if let Some(remaining) = api_budget_remaining(api_budget) {
            balances.push(QuotaBalance {
                quota_type: "api_budget".to_string(),
                quota_label: "API Budget".to_string(),
                remaining: Some(remaining),
            });
        }
    }

    if let Some(vibe) = raw.get("vibe_budget").and_then(vibe_window) {
        if vibe.limit_total.is_some() || vibe.used.is_some() {
            balances.push(QuotaBalance {
                quota_type: "vibe_budget".to_string(),
                quota_label: "Vibe Budget".to_string(),
                remaining: vibe.remaining,
            });
        }
    }

    balances
}

fn api_budget_remaining(api_budget: &Value) -> Option<f64> {
    let initial_budget = api_budget.get("initial_budget").and_then(as_amount)?;
    let used = budget_used(api_budget);
    match used {
        Some(used) => safe_sub(initial_budget, used),
        None if initial_budget == 0.0 => Some(0.0),
        None => None,
    }
}

/// Every additional quota window, in a stable order. Never fails on a stored
/// payload: an unusable entry is simply skipped.
pub(crate) fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    let mut windows = Vec::new();

    if let Some(window) = raw.get("vibe_budget").and_then(vibe_window) {
        windows.push(window);
    }

    if let Some(api_budget) = raw.get("api_budget") {
        let fallback_total = api_budget.get("initial_budget").and_then(as_amount);
        let fallback_reset = api_budget.get("reset_at").and_then(Value::as_str);
        if let Some(entries) = api_budget.get("windows").and_then(Value::as_array) {
            for entry in entries {
                if let Some(window) = budget_window(entry, fallback_total, fallback_reset) {
                    windows.push(window);
                }
            }
        }
    }

    windows
}

/// Vibe Code monthly budget as a USD window, shown only when the plan has a
/// budget or recorded spend.
fn vibe_window(vibe: &Value) -> Option<QuotaWindow> {
    let initial = vibe
        .get("initial_budget")
        .and_then(as_amount)
        .or_else(|| vibe.pointer("/windows/0/amount").and_then(as_amount));
    let used = budget_used(vibe);

    let has_numbers =
        initial.is_some_and(|value| value > 0.0) || used.is_some_and(|value| value > 0.0);
    if !has_numbers {
        return None;
    }

    let remaining = match (initial, used) {
        (Some(total), Some(used)) => safe_sub(total, used),
        _ => None,
    };

    Some(QuotaWindow {
        label: VIBE_LABEL.to_string(),
        unit: Unit::Usd,
        remaining,
        limit_total: initial,
        used,
        reset_at: vibe
            .get("reset_at")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// One `api_budget.windows[]` entry.
fn budget_window(
    entry: &Value,
    fallback_total: Option<f64>,
    fallback_reset: Option<&str>,
) -> Option<QuotaWindow> {
    let label = window_label(entry.get("name").and_then(Value::as_str))?;
    let total = entry.get("amount").and_then(as_amount).or(fallback_total);
    let used = entry.get("used").and_then(as_amount).or_else(|| {
        let total = total?;
        let percentage = entry.get("usage_percentage").and_then(as_amount)?;
        safe_mul(total, percentage).and_then(|product| safe_div(product, 100.0))
    });
    let remaining = match (total, used) {
        (Some(total), Some(used)) => safe_sub(total, used),
        _ => None,
    };
    if total.is_none() && used.is_none() {
        return None;
    }

    Some(QuotaWindow {
        label,
        unit: Unit::Usd,
        remaining,
        limit_total: total,
        used,
        reset_at: entry
            .get("resets_at")
            .and_then(Value::as_str)
            .or(fallback_reset)
            .map(str::to_string),
    })
}

/// Maps the API window name to the dashboard label.
fn window_label(raw: Option<&str>) -> Option<String> {
    let name = raw?.trim();
    if name.is_empty() {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let label = match lower.as_str() {
        "month" | "monthly" => "Monthly",
        "week" | "weekly" => "Weekly",
        "5h" | "5h_session" | "session" => "Session (5h)",
        _ => name,
    };
    Some(label.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const BUDGET_FIXTURE: &str = include_str!("../../tests/fixtures/mistral_budget.json");
    const SUBSCRIPTION_BODY: &str = r#"{
        "plan_name": "INDIVIDUAL",
        "payg_enabled": false,
        "vibe_payg_enabled": false,
        "enterprise": false
    }"#;

    fn fixture() -> Value {
        serde_json::from_str(BUDGET_FIXTURE).expect("fixture is valid JSON")
    }

    fn assert_close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("expected a numeric value");
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn normalizes_api_budget_as_primary_in_usd() {
        let snapshot = normalize(&fixture()).expect("budget payload");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.limit_total, Some(30.0));
        assert_close(snapshot.used, 0.43416346);
        assert_close(snapshot.remaining, 29.56583654);
        assert_eq!(snapshot.reset_at.as_deref(), Some("2027-01-18T00:00:00Z"));
        assert_eq!(snapshot.raw_json[PRODUCT_KEY].as_str(), Some("mistral"));
    }

    #[test]
    fn exposes_vibe_and_api_budget_windows() {
        let windows = quota_windows(&fixture());
        let labels: Vec<&str> = windows.iter().map(|window| window.label.as_str()).collect();
        assert_eq!(labels, vec!["Vibe Code monthly", "Monthly"]);
        assert_eq!(
            windows.iter().map(|window| window.unit).collect::<Vec<_>>(),
            vec![Unit::Usd, Unit::Usd]
        );

        assert_eq!(windows[0].limit_total, Some(300.0));
        assert_eq!(windows[0].used, Some(0.0));
        assert_eq!(windows[0].remaining, Some(300.0));

        assert_eq!(windows[1].limit_total, Some(30.0));
        assert_close(windows[1].used, 0.43416346);
        assert_close(windows[1].remaining, 29.56583654);
        assert_eq!(windows[1].reset_at.as_deref(), Some("2027-01-18T00:00:00Z"));
    }

    #[test]
    fn missing_window_used_falls_back_to_usage_percentage() {
        let value = json!({
            "api_budget": {
                "initial_budget": 100.0,
                "usage_percentage": 25.0,
                "reset_at": "2027-01-18T00:00:00Z",
                "windows": [{
                    "name": "month",
                    "amount": 100.0,
                    "usage_percentage": 25.0,
                    "resets_at": "2027-01-18T00:00:00Z"
                }]
            }
        });
        let snapshot = normalize(&value).expect("percentage fallback");
        assert_eq!(snapshot.used, Some(25.0));
        assert_eq!(snapshot.remaining, Some(75.0));

        let windows = quota_windows(&value);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].used, Some(25.0));
        assert_eq!(windows[0].remaining, Some(75.0));
    }

    #[test]
    fn missing_api_budget_is_invalid() {
        let value = json!({
            "vibe_budget": {
                "initial_budget": 300.0,
                "currency": "USD"
            }
        });
        let error = normalize(&value).expect_err("must fail");
        assert!(matches!(error, ProviderError::InvalidResponse(_)));
        assert!(error.to_string().contains("api_budget"));
    }

    #[test]
    fn zero_initial_budget_has_zero_remaining() {
        let value = json!({
            "api_budget": {
                "initial_budget": 0.0,
                "usage_percentage": 0.0,
                "windows": []
            }
        });
        let snapshot = normalize(&value).expect("zero budget");
        assert_eq!(snapshot.limit_total, Some(0.0));
        assert_eq!(snapshot.used, Some(0.0));
        assert_eq!(snapshot.remaining, Some(0.0));
    }

    #[test]
    fn zero_initial_budget_without_usage_still_has_zero_remaining() {
        let value = json!({
            "api_budget": { "initial_budget": 0.0 }
        });
        let snapshot = normalize(&value).expect("zero budget");
        assert_eq!(snapshot.remaining, Some(0.0));
    }

    #[test]
    fn window_labels_cover_known_names() {
        assert_eq!(window_label(Some("month")).as_deref(), Some("Monthly"));
        assert_eq!(window_label(Some("week")).as_deref(), Some("Weekly"));
        assert_eq!(window_label(Some("5h")).as_deref(), Some("Session (5h)"));
        assert_eq!(window_label(Some("custom")).as_deref(), Some("custom"));
        assert_eq!(window_label(Some("  ")), None);
        assert_eq!(window_label(None), None);
    }

    #[test]
    fn quota_windows_never_fail_on_unusable_payloads() {
        assert!(quota_windows(&json!({})).is_empty());
        assert!(quota_windows(&json!({ "vibe_budget": 1 })).is_empty());
        assert!(quota_windows(&json!({ "api_budget": { "windows": [{}] } })).is_empty());
    }

    async fn read_request_path(stream: &mut tokio::net::TcpStream) -> Option<String> {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            let read = stream.read(&mut chunk).await.ok()?;
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
            if buffer.windows(4).any(|window| window == b"\r\n\r\n") || buffer.len() > 8192 {
                break;
            }
        }
        let text = String::from_utf8_lossy(&buffer);
        text.lines()
            .next()?
            .split_whitespace()
            .nth(1)
            .map(str::to_string)
    }

    async fn spawn_mock(routes: Vec<(&'static str, u16, String)>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock listener");
        let address = listener.local_addr().expect("mock listener address");
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _peer)) = listener.accept().await else {
                    break;
                };
                let path = read_request_path(&mut stream).await;
                let (status, body) = routes
                    .iter()
                    .find(|(route, _, _)| path.as_deref() == Some(*route))
                    .map(|(_, status, body)| (*status, body.clone()))
                    .unwrap_or((404, "{}".to_string()));
                let reason = match status {
                    200 => "OK",
                    402 => "Payment Required",
                    403 => "Forbidden",
                    _ => "Error",
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn blank_secret_is_a_config_error() {
        let client = reqwest::Client::new();
        let error = fetch(&client, "   ", &json!({}))
            .await
            .expect_err("blank secret");
        assert!(matches!(error, ProviderError::Config(_)));
    }

    #[tokio::test]
    async fn subscription_plan_name_is_stored_in_raw() {
        let base = spawn_mock(vec![
            (BUDGET_PATH, 200, BUDGET_FIXTURE.to_string()),
            (SUBSCRIPTION_PATH, 200, SUBSCRIPTION_BODY.to_string()),
        ])
        .await;
        let client = reqwest::Client::new();
        let snapshot = fetch_with_base(&client, &base, "test-key")
            .await
            .expect("budget and subscription");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_close(snapshot.remaining, 29.56583654);
        assert_eq!(snapshot.raw_json[PLAN_KEY].as_str(), Some("INDIVIDUAL"));
        assert_eq!(snapshot.raw_json[PRODUCT_KEY].as_str(), Some("mistral"));
    }

    #[tokio::test]
    async fn subscription_failure_does_not_hide_the_budget() {
        let base = spawn_mock(vec![
            (BUDGET_PATH, 200, BUDGET_FIXTURE.to_string()),
            (SUBSCRIPTION_PATH, 500, "{}".to_string()),
        ])
        .await;
        let client = reqwest::Client::new();
        let snapshot = fetch_with_base(&client, &base, "test-key")
            .await
            .expect("budget still usable");
        assert_close(snapshot.remaining, 29.56583654);
        assert!(snapshot.raw_json[SUBSCRIPTION_ERROR_KEY].is_string());
        assert_eq!(snapshot.raw_json.get(PLAN_KEY), None);
    }

    #[tokio::test]
    async fn forbidden_maps_to_the_permission_hint() {
        let base = spawn_mock(vec![(BUDGET_PATH, 403, "{}".to_string())]).await;
        let client = reqwest::Client::new();
        let error = fetch_with_base(&client, &base, "test-key")
            .await
            .expect_err("403 must fail");
        assert!(matches!(error, ProviderError::Config(_)));
        assert!(error.to_string().contains("see_org_inference_usage"));
    }

    #[tokio::test]
    async fn payment_required_maps_to_quota_exhausted() {
        let base = spawn_mock(vec![(BUDGET_PATH, 402, "{}".to_string())]).await;
        let client = reqwest::Client::new();
        let error = fetch_with_base(&client, &base, "test-key")
            .await
            .expect_err("402 must fail");
        assert!(matches!(error, ProviderError::QuotaExhausted));
    }
}
