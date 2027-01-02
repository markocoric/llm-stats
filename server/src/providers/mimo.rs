//! Xiaomi MiMo adapter for both surfaces: pay-as-you-go balance and Token Plan.
//!
//! * **PAYG balance** (default, `config_json.product = "payg"`): official
//!   endpoint <https://mimo.mi.com/docs/en-US/api/asset/balance-get>,
//!   authenticated with the `api-key` header.
//! * **Token Plan** (`config_json.product = "token_plan"`): community-observed
//!   endpoint (`token-plan-sgp.xiaomimimo.com/v1/tokenPlan/usage` or
//!   `platform.xiaomimimo.com/api/v1/tokenPlan/usage` via `config_json.host`).
//!   Defaults to Bearer auth; set `config_json.auth_mode = "cookie"` to send
//!   `Cookie: api-platform_serviceToken="<secret>"`. No live capture exists yet,
//!   so parsing is defensive. See `docs/provider-research.md` §3.2.

use serde::Deserialize;
use serde_json::Value;

use super::{
    as_amount, clamp_percent, get_json_with, ratio_to_percent, safe_sub, sanitize_error_text,
    NormalizedSnapshot, ProviderError, QuotaWindow, Unit,
};

const BALANCE_URL: &str = "https://api.xiaomimimo.com/v1/platform/balance";
const TOKEN_PLAN_SGP_URL: &str = "https://token-plan-sgp.xiaomimimo.com/v1/tokenPlan/usage";
const TOKEN_PLAN_PLATFORM_URL: &str = "https://platform.xiaomimimo.com/api/v1/tokenPlan/usage";

const PRODUCT_KEY: &str = "llm_stats_product";
const PRODUCT_PAYG: &str = "payg";
const PRODUCT_TOKEN_PLAN: &str = "token_plan";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Product {
    Payg,
    TokenPlan,
}

impl Product {
    fn resolve(config: &Value) -> Result<Self, ProviderError> {
        match config.get("product") {
            None | Some(Value::Null) => Ok(Self::Payg),
            Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
                "" | "payg" | "pay_as_you_go" | "balance" => Ok(Self::Payg),
                "token_plan" | "token-plan" | "plan" | "subscription" => Ok(Self::TokenPlan),
                other => Err(ProviderError::Config(format!(
                    "unknown MiMo product {other:?} (expected \"payg\" or \"token_plan\")"
                ))),
            },
            Some(other) => Err(ProviderError::Config(format!(
                "config_json.product must be a string, got {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenPlanHost {
    Sgp,
    Platform,
}

impl TokenPlanHost {
    fn resolve(config: &Value) -> Result<Self, ProviderError> {
        match config.get("host").or_else(|| config.get("region")) {
            None | Some(Value::Null) => Ok(Self::Sgp),
            Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
                "" | "sgp" | "intl" | "token-plan" | "token_plan" => Ok(Self::Sgp),
                "platform" | "cn" => Ok(Self::Platform),
                other => Err(ProviderError::Config(format!(
                    "unknown MiMo Token Plan host {other:?} (expected \"sgp\" or \"platform\")"
                ))),
            },
            Some(other) => Err(ProviderError::Config(format!(
                "config_json.host must be a string, got {other}"
            ))),
        }
    }

    fn url(self) -> &'static str {
        match self {
            Self::Sgp => TOKEN_PLAN_SGP_URL,
            Self::Platform => TOKEN_PLAN_PLATFORM_URL,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenPlanAuthMode {
    Bearer,
    Cookie,
}

impl TokenPlanAuthMode {
    fn resolve(config: &Value) -> Result<Self, ProviderError> {
        match config.get("auth_mode") {
            None | Some(Value::Null) => Ok(Self::Bearer),
            Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
                "" | "bearer" | "api_key" => Ok(Self::Bearer),
                "cookie" => Ok(Self::Cookie),
                other => Err(ProviderError::Config(format!(
                    "unknown MiMo auth_mode {other:?} (expected \"bearer\" or \"cookie\")"
                ))),
            },
            Some(other) => Err(ProviderError::Config(format!(
                "config_json.auth_mode must be a string, got {other}"
            ))),
        }
    }
}

#[derive(Debug, Deserialize)]
struct BalanceResponse {
    /// `false` when `total_available − frozen_balance` reaches zero (official
    /// docs); in-flight requests then get rejected even while a positive
    /// `total_available` is still reported.
    #[serde(default)]
    is_available: Option<bool>,
    #[serde(default)]
    balance_infos: Vec<BalanceInfo>,
}

#[derive(Debug, Deserialize)]
struct BalanceInfo {
    /// Per entry, so the currency is never guessed from the host.
    #[serde(default)]
    currency: String,
    /// Gross figure: cash plus gift, **including** `frozen_balance` (the docs
    /// define `is_available` as `total_available − frozen_balance > 0`). Not
    /// the spendable amount while `frozen_balance > 0`.
    #[serde(default)]
    total_available: Option<Value>,
    /// Promotional credit that expires; shown as the secondary figure.
    #[serde(default)]
    gift_balance: Option<Value>,
    /// Unfrozen cash credit.
    #[serde(default)]
    cash_balance: Option<Value>,
    /// Committed by in-flight requests; still counted inside `total_available`
    /// but not spendable.
    #[serde(default)]
    frozen_balance: Option<Value>,
}

pub async fn fetch(
    client: &reqwest::Client,
    secret: &str,
    config: &Value,
) -> Result<NormalizedSnapshot, ProviderError> {
    let token = secret.trim();
    if token.is_empty() {
        return Err(ProviderError::Config(
            "a Xiaomi MiMo API key is required".to_string(),
        ));
    }

    match Product::resolve(config)? {
        Product::Payg => {
            let value = get_json_with(client, BALANCE_URL, |request| {
                request.header(reqwest::header::HeaderName::from_static("api-key"), token)
            })
            .await?;
            normalize(&value)
        }
        Product::TokenPlan => {
            let host = TokenPlanHost::resolve(config)?;
            let auth_mode = TokenPlanAuthMode::resolve(config)?;
            fetch_token_plan_with_url(client, host.url(), token, auth_mode).await
        }
    }
}

async fn fetch_token_plan_with_url(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    auth_mode: TokenPlanAuthMode,
) -> Result<NormalizedSnapshot, ProviderError> {
    let value = get_json_with(client, url, |request| match auth_mode {
        TokenPlanAuthMode::Bearer => request.bearer_auth(token),
        TokenPlanAuthMode::Cookie => request.header(
            reqwest::header::COOKIE,
            format!("api-platform_serviceToken=\"{token}\""),
        ),
    })
    .await?;
    normalize_token_plan(&value)
}

/// Turns a MiMo balance payload into a snapshot.
///
/// Pure so the payload handling stays testable without a network.
fn normalize(value: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    let response = BalanceResponse::deserialize(value).map_err(|error| {
        ProviderError::InvalidResponse(format!(
            "mimo balance: {}",
            super::sanitize_error_text(&error.to_string(), 200)
        ))
    })?;

    // The API returns an array but currently reports a single currency per key.
    let info = response.balance_infos.first().ok_or_else(|| {
        ProviderError::InvalidResponse(
            "mimo balance payload had no balance_infos entry".to_string(),
        )
    })?;

    let total_available = info
        .total_available
        .as_ref()
        .and_then(as_amount)
        .ok_or_else(|| {
            ProviderError::InvalidResponse(
                "total_available was missing or not a number".to_string(),
            )
        })?;

    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(
            PRODUCT_KEY.to_string(),
            Value::String(PRODUCT_PAYG.to_string()),
        );
        // The frozen portion is not broken out of `total_available` but explains
        // why `is_available` can be false while a balance is still reported.
        if let Some(frozen) = info.frozen_balance.as_ref().and_then(as_amount) {
            object.insert("llm_stats_frozen_balance".to_string(), Value::from(frozen));
        }
        if let Some(cash) = info.cash_balance.as_ref().and_then(as_amount) {
            object.insert("llm_stats_cash_balance".to_string(), Value::from(cash));
        }
        // A false flag with a positive balance means requests are rejected right
        // now; keep it visible instead of letting the number look healthy.
        if response.is_available == Some(false) {
            object.insert("llm_stats_blocked".to_string(), Value::Bool(true));
        }
    }

    Ok(NormalizedSnapshot {
        unit: currency_to_unit(&info.currency)?,
        // Documented mapping, but `total_available` is the *gross* balance: it
        // still contains `frozen_balance`, which in-flight requests have
        // committed and which cannot be spent. So this is an upper bound on
        // what is spendable, not the spendable amount; the frozen part is
        // exposed separately as `raw_json.llm_stats_frozen_balance`.
        remaining: Some(total_available),
        limit_total: None,
        used: None,
        secondary_balance: info.gift_balance.as_ref().and_then(as_amount),
        secondary_label: info
            .gift_balance
            .as_ref()
            .map(|_| "gift_balance".to_string()),
        reset_at: None,
        usage_24h_usd: None,
        usage_24h_tokens: None,
        input_tokens: None,
        output_tokens: None,
        rate_limit_remaining: None,
        rate_limit_limit: None,
        rate_limit_reset: None,
        rate_limit_remaining_requests: None,
        rate_limit_limit_requests: None,
        rate_limit_remaining_tokens: None,
        rate_limit_limit_tokens: None,
        raw_json: raw,
    })
}

/// `CNY` is the only documented currency; an unknown code stays visible as an
/// error instead of being mislabelled as one of the two known units, and a
/// missing code is an error too rather than an assumed `CNY`.
fn currency_to_unit(raw: &str) -> Result<Unit, ProviderError> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "CNY" => Ok(Unit::Cny),
        "USD" => Ok(Unit::Usd),
        "" => Err(ProviderError::InvalidResponse(
            "mimo balance payload had no currency field; refusing to assume CNY".to_string(),
        )),
        other => Err(ProviderError::InvalidResponse(format!(
            "unsupported MiMo balance currency {other:?}"
        ))),
    }
}

fn month_usage_object(payload: &Value) -> Option<&serde_json::Map<String, Value>> {
    let data = payload.get("data").unwrap_or(payload);
    data.get("monthUsage")
        .or_else(|| data.get("month_usage"))
        .and_then(Value::as_object)
}

fn select_token_item(month_usage: &serde_json::Map<String, Value>) -> Option<(f64, f64)> {
    let items = month_usage.get("items").and_then(Value::as_array)?;
    let preferred = items.iter().find(|item| {
        item.get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.eq_ignore_ascii_case("month_total_token"))
    });

    let candidates = preferred.into_iter().chain(items.iter());
    for item in candidates {
        let Some(limit) = item.get("limit").and_then(as_amount) else {
            continue;
        };
        let Some(used) = item.get("used").and_then(as_amount) else {
            continue;
        };
        if limit.is_finite() && limit > 0.0 && used.is_finite() && used >= 0.0 {
            return Some((used, limit));
        }
    }
    None
}

fn parse_token_plan_window(payload: &Value) -> Option<QuotaWindow> {
    let month_usage = month_usage_object(payload)?;
    if let Some((used, limit)) = select_token_item(month_usage) {
        let remaining = safe_sub(limit, used)?.max(0.0);
        return Some(QuotaWindow {
            label: "Monthly".to_string(),
            unit: Unit::Tokens,
            remaining: Some(remaining),
            limit_total: Some(limit),
            used: Some(used),
            reset_at: None,
        });
    }

    // Fallback when `items[]` is absent: `percent` is documented as a 0..=1 ratio.
    let pct_raw = month_usage.get("percent").and_then(as_amount)?;
    let used_pct = if (0.0..=1.0).contains(&pct_raw) {
        ratio_to_percent(pct_raw)?
    } else {
        clamp_percent(pct_raw)?
    };
    let remaining_pct = clamp_percent(100.0 - used_pct)?;
    Some(QuotaWindow {
        label: "Monthly".to_string(),
        unit: Unit::Percent,
        remaining: Some(remaining_pct),
        limit_total: Some(100.0),
        used: Some(used_pct),
        reset_at: None,
    })
}

/// Extracts monthly Token Plan window from a stored MiMo payload.
/// PAYG balance snapshots have no reset windows and return an empty list.
pub fn quota_windows(raw: &Value) -> Vec<QuotaWindow> {
    if raw.get(PRODUCT_KEY).and_then(Value::as_str) == Some(PRODUCT_PAYG) {
        return Vec::new();
    }
    match parse_token_plan_window(raw) {
        Some(window) => vec![window],
        None => Vec::new(),
    }
}

/// Turns a MiMo Token Plan payload into a normalized snapshot.
fn normalize_token_plan(value: &Value) -> Result<NormalizedSnapshot, ProviderError> {
    if let Some(code) = value.get("code").and_then(Value::as_i64) {
        if code != 0 {
            let msg = value
                .get("message")
                .or_else(|| value.get("msg"))
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            return Err(ProviderError::InvalidResponse(format!(
                "mimo token plan error (code {code}): {}",
                sanitize_error_text(msg, 200)
            )));
        }
    }

    let window = parse_token_plan_window(value).ok_or_else(|| {
        ProviderError::InvalidResponse(
            "mimo token plan payload missing monthUsage items or percent".to_string(),
        )
    })?;

    let mut raw = value.clone();
    if let Some(object) = raw.as_object_mut() {
        object.insert(
            PRODUCT_KEY.to_string(),
            Value::String(PRODUCT_TOKEN_PLAN.to_string()),
        );
    }

    Ok(NormalizedSnapshot {
        unit: window.unit,
        remaining: window.remaining,
        limit_total: window.limit_total,
        used: window.used,
        secondary_balance: None,
        secondary_label: None,
        reset_at: window.reset_at,
        usage_24h_usd: None,
        usage_24h_tokens: None,
        input_tokens: None,
        output_tokens: None,
        rate_limit_remaining: None,
        rate_limit_limit: None,
        rate_limit_reset: None,
        rate_limit_remaining_requests: None,
        rate_limit_limit_requests: None,
        rate_limit_remaining_tokens: None,
        rate_limit_limit_tokens: None,
        raw_json: raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BALANCE_FIXTURE: &str = include_str!("../../tests/fixtures/mimo_balance.json");

    fn fixture() -> Value {
        serde_json::from_str(BALANCE_FIXTURE).expect("fixture is valid JSON")
    }

    #[test]
    fn normalizes_documented_balance() {
        let snapshot = normalize(&fixture()).expect("documented payload");
        assert_eq!(snapshot.unit, Unit::Cny);
        assert_eq!(snapshot.remaining, Some(15.0));
        assert_eq!(snapshot.secondary_balance, Some(2.5));
        assert_eq!(snapshot.secondary_label.as_deref(), Some("gift_balance"));
        assert_eq!(snapshot.reset_at, None);
        assert_eq!(
            snapshot.raw_json["llm_stats_frozen_balance"].as_f64(),
            Some(0.0)
        );
        assert_eq!(
            snapshot.raw_json["llm_stats_cash_balance"].as_f64(),
            Some(12.5)
        );
    }

    #[test]
    fn honors_a_usd_currency_field() {
        let value = json!({
            "balance_infos": [{ "currency": "USD", "total_available": "7.25" }]
        });
        let snapshot = normalize(&value).expect("usd payload");
        assert_eq!(snapshot.unit, Unit::Usd);
        assert_eq!(snapshot.remaining, Some(7.25));
        // Optional fields must not fabricate a secondary figure.
        assert_eq!(snapshot.secondary_balance, None);
        assert_eq!(snapshot.secondary_label, None);
    }

    #[test]
    fn keeps_the_first_entry_of_the_array() {
        let value = json!({
            "balance_infos": [
                { "currency": "CNY", "total_available": "10.00" },
                { "currency": "USD", "total_available": "99.00" }
            ]
        });
        let snapshot = normalize(&value).expect("first entry");
        assert_eq!(snapshot.remaining, Some(10.0));
        assert_eq!(snapshot.unit, Unit::Cny);
    }

    #[test]
    fn rejects_an_empty_balance_infos() {
        let value = json!({ "object": "balance", "balance_infos": [] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn deserialization_errors_do_not_echo_secrets() {
        let value = json!({ "is_available": "9f8e7d6c5b4a39281706f5e4d3c2b1a0" });
        let message = normalize(&value).expect_err("wrong shape").to_string();
        assert!(
            !message.contains("9f8e7d6c5b4a39281706f5e4d3c2b1a0"),
            "{message}"
        );
        assert!(message.contains("[REDACTED]"), "{message}");
    }

    #[test]
    fn rejects_a_missing_total() {
        let value = json!({ "balance_infos": [{ "currency": "CNY" }] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn rejects_an_unparseable_amount() {
        let value = json!({ "balance_infos": [{ "total_available": "n/a" }] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn rejects_an_unknown_currency() {
        let value = json!({
            "balance_infos": [{ "currency": "EUR", "total_available": "1.00" }]
        });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn rejects_a_missing_currency() {
        let value = json!({ "balance_infos": [{ "total_available": "1.00" }] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn accepts_plain_numbers_too() {
        let value = json!({
            "balance_infos": [{
                "currency": "CNY",
                "total_available": 15,
                "gift_balance": 2.5,
                "cash_balance": 12.5
            }]
        });
        let snapshot = normalize(&value).expect("numeric payload");
        assert_eq!(snapshot.remaining, Some(15.0));
        assert_eq!(snapshot.secondary_balance, Some(2.5));
        assert_eq!(
            snapshot.raw_json["llm_stats_cash_balance"].as_f64(),
            Some(12.5)
        );
    }

    #[test]
    fn rejects_a_non_numeric_total() {
        let value = json!({ "balance_infos": [{ "total_available": true }] });
        assert!(matches!(
            normalize(&value),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn zero_balance_is_a_reading_not_an_error() {
        let value = json!({
            "object": "balance",
            "is_available": false,
            "balance_infos": [{ "currency": "CNY", "total_available": "0.00" }]
        });
        let snapshot = normalize(&value).expect("exhausted account");
        assert_eq!(snapshot.remaining, Some(0.0));
        assert_eq!(snapshot.raw_json["llm_stats_blocked"].as_bool(), Some(true));
    }

    #[test]
    fn flags_a_blocked_account_that_still_reports_credit() {
        // Frozen credit can make `is_available` false while the balance is > 0.
        let value = json!({
            "is_available": false,
            "balance_infos": [{
                "currency": "CNY",
                "total_available": "5.00",
                "frozen_balance": "5.00"
            }]
        });
        let snapshot = normalize(&value).expect("frozen account");
        assert_eq!(snapshot.remaining, Some(5.0));
        assert_eq!(snapshot.raw_json["llm_stats_blocked"].as_bool(), Some(true));
        assert_eq!(
            snapshot.raw_json["llm_stats_frozen_balance"].as_f64(),
            Some(5.0)
        );
    }

    #[test]
    fn an_available_account_is_not_flagged() {
        let snapshot = normalize(&fixture()).expect("documented payload");
        assert_eq!(snapshot.raw_json.get("llm_stats_blocked"), None);
        assert!(quota_windows(&snapshot.raw_json).is_empty());
    }

    const TOKEN_PLAN_FIXTURE: &str = include_str!("../../tests/fixtures/mimo_token_plan.json");

    #[test]
    fn normalizes_documented_token_plan() {
        let payload: Value =
            serde_json::from_str(TOKEN_PLAN_FIXTURE).expect("token plan fixture is valid JSON");
        let snapshot = normalize_token_plan(&payload).expect("token plan payload");

        assert_eq!(snapshot.unit, Unit::Tokens);
        assert_eq!(snapshot.used, Some(265_741_632.0));
        assert_eq!(snapshot.limit_total, Some(1_600_000_000.0));
        assert_eq!(snapshot.remaining, Some(1_334_258_368.0));
        assert_eq!(snapshot.reset_at, None);
        assert_eq!(
            snapshot.raw_json[PRODUCT_KEY].as_str(),
            Some(PRODUCT_TOKEN_PLAN)
        );

        let windows = quota_windows(&snapshot.raw_json);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Monthly");
        assert_eq!(windows[0].unit, Unit::Tokens);
        assert_eq!(windows[0].remaining, Some(1_334_258_368.0));
    }

    #[test]
    fn token_plan_clamps_remaining_at_zero() {
        let payload = json!({
            "code": 0,
            "data": {
                "monthUsage": {
                    "items": [{ "name": "month_total_token", "used": 2000, "limit": 1000 }]
                }
            }
        });
        let snapshot = normalize_token_plan(&payload).expect("over-limit clamps to zero");
        assert_eq!(snapshot.remaining, Some(0.0));
        assert_eq!(snapshot.used, Some(2000.0));
        assert_eq!(snapshot.limit_total, Some(1000.0));
    }

    #[test]
    fn token_plan_falls_back_to_percent_when_items_missing() {
        let payload = json!({
            "code": 0,
            "data": {
                "monthUsage": {
                    "percent": 0.25
                }
            }
        });
        let snapshot = normalize_token_plan(&payload).expect("percent fallback");
        assert_eq!(snapshot.unit, Unit::Percent);
        assert_eq!(snapshot.used, Some(25.0));
        assert_eq!(snapshot.remaining, Some(75.0));
    }

    #[test]
    fn token_plan_rejects_nonzero_code() {
        let payload = json!({
            "code": 401,
            "message": "unauthorized"
        });
        assert!(matches!(
            normalize_token_plan(&payload),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn resolves_product_host_and_auth_mode_config() {
        assert_eq!(Product::resolve(&json!({})).ok(), Some(Product::Payg));
        assert_eq!(
            Product::resolve(&json!({"product": "token_plan"})).ok(),
            Some(Product::TokenPlan)
        );
        assert!(matches!(
            Product::resolve(&json!({"product": "bogus"})),
            Err(ProviderError::Config(_))
        ));
        assert_eq!(
            TokenPlanHost::resolve(&json!({})).ok(),
            Some(TokenPlanHost::Sgp)
        );
        assert_eq!(
            TokenPlanHost::resolve(&json!({"host": "platform"})).ok(),
            Some(TokenPlanHost::Platform)
        );
        assert!(matches!(
            TokenPlanHost::resolve(&json!({"host": "evil.example"})),
            Err(ProviderError::Config(_))
        ));
        assert_eq!(
            TokenPlanAuthMode::resolve(&json!({"auth_mode": "cookie"})).ok(),
            Some(TokenPlanAuthMode::Cookie)
        );
    }

    #[tokio::test]
    async fn fetch_token_plan_sends_bearer_and_cookie_headers() {
        use axum::{http::HeaderMap, routing::get, Router};

        let app = Router::new()
            .route(
                "/bearer",
                get(|headers: HeaderMap| async move {
                    assert_eq!(
                        headers
                            .get(reqwest::header::AUTHORIZATION)
                            .and_then(|v| v.to_str().ok()),
                        Some("Bearer test-key")
                    );
                    TOKEN_PLAN_FIXTURE
                }),
            )
            .route(
                "/cookie",
                get(|headers: HeaderMap| async move {
                    assert_eq!(
                        headers
                            .get(reqwest::header::COOKIE)
                            .and_then(|v| v.to_str().ok()),
                        Some("api-platform_serviceToken=\"sess-tok\"")
                    );
                    TOKEN_PLAN_FIXTURE
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = reqwest::Client::new();
        let bearer_snap = fetch_token_plan_with_url(
            &client,
            &format!("http://{addr}/bearer"),
            "test-key",
            TokenPlanAuthMode::Bearer,
        )
        .await
        .expect("bearer fetch ok");
        assert_eq!(bearer_snap.unit, Unit::Tokens);

        let cookie_snap = fetch_token_plan_with_url(
            &client,
            &format!("http://{addr}/cookie"),
            "sess-tok",
            TokenPlanAuthMode::Cookie,
        )
        .await
        .expect("cookie fetch ok");
        assert_eq!(cookie_snap.remaining, Some(1_334_258_368.0));

        server.abort();
    }
}
