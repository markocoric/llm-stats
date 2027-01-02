//! Versioned JSON API (`/api/v1`).

use std::collections::BTreeMap;
use std::str::FromStr;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use axum::Json;
use axum_extra::extract::cookie::{Cookie, CookieJar};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::alerts::{self, ActiveAlert};
use crate::analytics::{self, UsageAnalytics};
use crate::auth::{self, SESSION_COOKIE_NAME};
use crate::budgets::BudgetAlert;
use crate::db;
use crate::db::accounts::{self, Account, AccountChanges, NewAccount};
use crate::db::alert_rules::{self, AlertRule};
use crate::db::budgets::{self, Budget};
use crate::db::snapshots::{self, Bucket, Snapshot};
use crate::error::ApiError;
use crate::model_breakdown::ModelBreakdownItem;
use crate::poller::{RefreshAllOutcome, RefreshOutcome};
use crate::pricing;
use crate::providers::{safe_add, safe_sub, ModelUsage, ProviderKind, QuotaWindow};
use crate::state::{self, AppState};
use crate::VERSION;

// ---------------------------------------------------------------------------
// Health
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
}

pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: VERSION,
    })
}

// ---------------------------------------------------------------------------
// Login / logout
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct SimpleResponse {
    pub ok: bool,
}

pub async fn login(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: axum::http::HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Result<(CookieJar, Json<SimpleResponse>), ApiError> {
    // Throttle before any Argon2id work so brute force and CPU-exhaustion
    // attempts are rejected cheaply. The budget is per source, so an
    // attacker's noise cannot lock out the legitimate administrator.
    let source = crate::state::login_source_key(&headers);
    if !state.login_throttle.allow(&source) {
        return Err(ApiError::TooManyRequests {
            retry_after_secs: state::LOGIN_WINDOW_SECS,
        });
    }

    if body.password.is_empty() {
        return Err(ApiError::BadRequest("password is required".to_string()));
    }

    let valid =
        auth::verify_admin_password(state.config.admin_password_hash.as_str(), &body.password)
            .await?;

    if !valid {
        return Err(ApiError::Unauthorized);
    }

    // A successful login clears the source's failed-attempt window so the
    // same administrator is never blocked by earlier noise from that source.
    state.login_throttle.clear(&source);

    let session = state.sessions.issue(state.config.session_ttl);
    let cookie = auth::session_cookie(session, state.config.cookie_secure);
    Ok((jar.add(cookie), Json(SimpleResponse { ok: true })))
}

pub async fn logout(
    State(state): State<AppState>,
    jar: CookieJar,
) -> (CookieJar, Json<SimpleResponse>) {
    // Revoke only the presented session: other devices keep their sessions.
    // A server restart clears the in-memory revocation set, at which point
    // every outstanding cookie is still bounded by its signed expiry.
    if let Some(cookie) = jar.get(SESSION_COOKIE_NAME) {
        state.sessions.revoke_session(cookie.value());
    }
    (
        jar.remove(Cookie::from(SESSION_COOKIE_NAME)),
        Json(SimpleResponse { ok: true }),
    )
}

// ---------------------------------------------------------------------------
// Summary
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct ProviderUsage {
    pub provider: String,
    pub usage_usd: f64,
}

#[derive(Debug, Serialize)]
pub struct SummaryResponse {
    pub generated_at: String,
    pub totals_by_currency: BTreeMap<String, f64>,
    pub has_warnings: bool,
    pub accounts: Vec<AccountView>,
    /// Sum of `usage_24h_usd` across every latest snapshot that reports it.
    /// `None` when no account exposes monetary spend.
    pub total_usage_24h_usd: Option<f64>,
    /// Per-provider 24h spend, highest first.
    pub provider_usage_24h: Vec<ProviderUsage>,
    /// Pre-rendered badge text for the requested mode and preferences.
    ///
    /// Clients that know this field use it directly; older clients and
    /// responses without a `badge_mode` query parameter leave it as `null` and
    /// fall back to their local calculation.
    pub badge_text: Option<String>,
    /// Rules currently firing on the server. Older servers omit this field and
    /// clients fall back to local evaluation.
    pub active_alerts: Vec<ActiveAlert>,
    /// Budgets whose spend has reached the configured amount. Older servers
    /// omit this field and clients fall back to local evaluation.
    pub budget_alerts: Vec<BudgetAlert>,
}

#[derive(Debug, Serialize)]
pub struct AccountView {
    pub id: String,
    pub label: String,
    pub provider: String,
    pub enabled: bool,
    pub sort_order: i64,
    pub tag: String,
    pub warn_threshold: Option<f64>,
    pub is_warning: bool,
    pub config: Value,
    pub created_at: String,
    pub updated_at: String,
    pub plan_id: Option<String>,
    pub conversion_rate: Option<f64>,
    pub api_conversion_rate: Option<f64>,
    pub vibe_conversion_rate: Option<f64>,
    pub latest: Option<SnapshotView>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotView {
    pub fetched_at: String,
    pub status: String,
    pub error_message: Option<String>,
    pub unit: String,
    pub remaining: Option<f64>,
    pub limit_total: Option<f64>,
    pub used: Option<f64>,
    pub secondary_balance: Option<f64>,
    pub secondary_label: Option<String>,
    pub reset_at: Option<String>,
    pub usage_24h_usd: Option<f64>,
    pub usage_24h_tokens: Option<i64>,
    pub rate_limit_remaining: Option<i64>,
    pub rate_limit_limit: Option<i64>,
    pub rate_limit_reset: Option<i64>,
    pub rate_limit_remaining_requests: Option<i64>,
    pub rate_limit_limit_requests: Option<i64>,
    pub rate_limit_remaining_tokens: Option<i64>,
    pub rate_limit_limit_tokens: Option<i64>,
    /// Additional provider quota windows (e.g. Ollama legacy session + weekly).
    pub windows: Vec<QuotaWindow>,
    /// Per-model (or per-tool) usage when the provider exposes a breakdown.
    pub model_usage: Vec<ModelUsage>,
    /// Sorted, percentage-annotated model breakdown ready for rendering.
    pub model_breakdown: Vec<ModelBreakdownItem>,
}

impl SnapshotView {
    fn for_provider(snapshot: &Snapshot, provider: &str) -> Self {
        let mut view = Self::from(snapshot);
        view.windows = visible_windows(provider, snapshot);
        let raw_models = ProviderKind::from_str(provider)
            .map(|kind| crate::providers::model_usage(kind, &snapshot.raw_json))
            .unwrap_or_default();
        view.model_breakdown = crate::model_breakdown::calculate_model_breakdown(&raw_models);
        view.model_usage = raw_models;
        view
    }
}

impl From<&Snapshot> for SnapshotView {
    fn from(snapshot: &Snapshot) -> Self {
        Self {
            fetched_at: snapshot.fetched_at.clone(),
            status: snapshot.status.clone(),
            error_message: snapshot.error_message.clone(),
            unit: snapshot.unit.clone(),
            remaining: snapshot.remaining,
            limit_total: snapshot.limit_total,
            used: snapshot.used,
            secondary_balance: snapshot.secondary_balance,
            secondary_label: snapshot.secondary_label.clone(),
            reset_at: snapshot.reset_at.clone(),
            usage_24h_usd: snapshot.usage_24h_usd,
            usage_24h_tokens: snapshot.usage_24h_tokens,
            rate_limit_remaining: snapshot.rate_limit_remaining,
            rate_limit_limit: snapshot.rate_limit_limit,
            rate_limit_reset: snapshot.rate_limit_reset,
            rate_limit_remaining_requests: snapshot.rate_limit_remaining_requests,
            rate_limit_limit_requests: snapshot.rate_limit_limit_requests,
            rate_limit_remaining_tokens: snapshot.rate_limit_remaining_tokens,
            rate_limit_limit_tokens: snapshot.rate_limit_limit_tokens,
            windows: Vec::new(),
            model_usage: Vec::new(),
            model_breakdown: Vec::new(),
        }
    }
}

/// Returns extra windows that are not already represented by the primary metric.
fn visible_windows(provider: &str, snapshot: &Snapshot) -> Vec<QuotaWindow> {
    let kind = match ProviderKind::from_str(provider) {
        Ok(kind) => kind,
        Err(_) => return Vec::new(),
    };

    let mut windows = crate::providers::quota_windows(kind, &snapshot.raw_json);
    // The primary metric is derived from one of the provider windows. Remove
    // only that single match: when two distinct windows happen to report the
    // same remaining value and reset time (for example Ollama's session and
    // weekly both at 100% without reset metadata), filtering every match would
    // hide the weekly window too.
    if let Some(index) = windows
        .iter()
        .position(|window| matches_primary(window, snapshot))
    {
        windows.remove(index);
    }
    windows
}

fn matches_primary(window: &QuotaWindow, snapshot: &Snapshot) -> bool {
    if window.unit.as_str() != snapshot.unit.as_str() {
        return false;
    }
    let remaining_matches = match (window.remaining, snapshot.remaining) {
        (Some(left), Some(right)) => safe_sub(left, right).is_some_and(|diff| diff.abs() < 1e-6),
        (None, None) => true,
        _ => false,
    };
    remaining_matches && window.reset_at == snapshot.reset_at
}

#[derive(Debug, Default, Deserialize)]
pub struct SummaryQuery {
    #[serde(default)]
    pub badge_mode: Option<String>,
    #[serde(default)]
    pub preferred_provider: String,
    #[serde(default)]
    pub preferred_account_id: String,
}

pub async fn summary(
    State(state): State<AppState>,
    Query(query): Query<SummaryQuery>,
) -> Result<Json<SummaryResponse>, ApiError> {
    let mut response = build_summary(&state).await?;
    apply_badge_query(&mut response, &query);
    Ok(Json(response))
}

fn apply_badge_query(response: &mut SummaryResponse, query: &SummaryQuery) {
    let badge = query.badge_mode.as_deref().and_then(|mode| {
        compute_badge_text(
            response,
            mode,
            &query.preferred_provider,
            &query.preferred_account_id,
        )
    });
    response.badge_text = badge;
}

async fn build_summary(state: &AppState) -> Result<SummaryResponse, ApiError> {
    let accounts = accounts::list(&state.db, false).await?;
    let mut latest = snapshots::latest_all(&state.db).await?;

    let all_budgets = budgets::list_all(&state.db).await?;

    let mut totals_by_currency: BTreeMap<String, f64> = BTreeMap::new();
    let mut has_warnings = false;
    let mut active_alerts = Vec::new();
    let mut budget_alerts = Vec::new();
    let mut provider_usage: BTreeMap<String, f64> = BTreeMap::new();
    let mut views = Vec::with_capacity(accounts.len());

    for account in &accounts {
        let snapshot = latest.remove(&account.id);

        if is_warning(account, snapshot.as_ref()) {
            has_warnings = true;
        }

        // Cross-provider 24h spend: only monetary snapshots contribute, so
        // percent and token plans are skipped instead of skewing the total.
        if let Some(usage) = snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.usage_24h_usd)
            .filter(|value| value.is_finite())
        {
            let provider = ProviderKind::from_str(&account.provider)
                .map(|kind| kind.as_str().to_string())
                .unwrap_or_else(|_| account.provider.clone());
            let entry = provider_usage.entry(provider).or_insert(0.0);
            if let Some(sum) = safe_add(*entry, usage) {
                *entry = sum;
            }
        }

        if account.enabled {
            if let Some(snapshot) = snapshot.as_ref().filter(|snapshot| snapshot.is_ok()) {
                if let Some(remaining) = snapshot.remaining.filter(|value| value.is_finite()) {
                    if matches!(snapshot.unit.as_str(), "USD" | "CNY") {
                        let entry = totals_by_currency
                            .entry(snapshot.unit.clone())
                            .or_insert(0.0);
                        // Money aggregation is overflow-safe: non-finite sums are
                        // rejected instead of silently poisoning the total.
                        if let Some(sum) = safe_add(*entry, remaining) {
                            *entry = sum;
                        }
                    }
                }
                let triggered =
                    alerts::active_alerts_for_snapshot(&state.db, &account.id, snapshot).await?;
                active_alerts.extend(triggered);

                if !all_budgets.is_empty() {
                    let normalized = crate::budgets::normalized_snapshot(snapshot);
                    budget_alerts.extend(crate::budgets::evaluate_budgets(
                        &all_budgets,
                        &account.id,
                        &account.provider,
                        &normalized,
                    ));
                }
            }
        }

        views.push(account_view(account, snapshot));
    }

    let total_usage_24h_usd = if provider_usage.is_empty() {
        None
    } else {
        let mut total = 0.0;
        for value in provider_usage.values() {
            if let Some(sum) = safe_add(total, *value) {
                total = sum;
            }
        }
        Some(total)
    };
    let mut provider_usage_24h: Vec<ProviderUsage> = provider_usage
        .into_iter()
        .map(|(provider, usage_usd)| ProviderUsage {
            provider,
            usage_usd,
        })
        .collect();
    provider_usage_24h.sort_by(|left, right| {
        right
            .usage_usd
            .total_cmp(&left.usage_usd)
            .then_with(|| left.provider.cmp(&right.provider))
    });

    Ok(SummaryResponse {
        generated_at: db::now_rfc3339(),
        totals_by_currency,
        has_warnings,
        accounts: views,
        total_usage_24h_usd,
        provider_usage_24h,
        badge_text: None,
        active_alerts,
        budget_alerts,
    })
}

fn account_view(account: &Account, latest: Option<Snapshot>) -> AccountView {
    let is_warning = is_warning(account, latest.as_ref());
    let config = match account.parse_config() {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(
                account_id = %account.id,
                %error,
                "config_json could not be parsed for API output"
            );
            Value::Null
        }
    };

    // Canonical id, so a stored alias (e.g. "moonshot") cannot split the
    // dashboard grouping or lose its accent colour.
    let provider = ProviderKind::from_str(&account.provider)
        .map(|kind| kind.as_str().to_string())
        .unwrap_or_else(|_| account.provider.clone());

    AccountView {
        id: account.id.clone(),
        label: account.label.clone(),
        provider: provider.clone(),
        enabled: account.enabled,
        sort_order: account.sort_order,
        tag: account.tag.clone(),
        warn_threshold: account.warn_threshold,
        is_warning,
        config,
        created_at: account.created_at.clone(),
        updated_at: account.updated_at.clone(),
        plan_id: account.plan_id.clone(),
        conversion_rate: account.conversion_rate,
        api_conversion_rate: account.api_conversion_rate,
        vibe_conversion_rate: account.vibe_conversion_rate,
        latest: latest
            .as_ref()
            .map(|snapshot| SnapshotView::for_provider(snapshot, &provider)),
    }
}

fn is_warning(account: &Account, latest: Option<&Snapshot>) -> bool {
    let Some(snapshot) = latest else {
        return false;
    };
    if !snapshot.is_ok() {
        return false;
    }
    let Some(threshold) = account.warn_threshold.filter(|value| value.is_finite()) else {
        return false;
    };

    let below_threshold = |value: Option<f64>| {
        value
            .filter(|value| value.is_finite())
            .is_some_and(|value| value <= threshold)
    };

    // Warn on the primary metric or on any extra window in the same unit
    // (e.g. Ollama's weekly limit even when the session limit is healthy).
    if below_threshold(snapshot.remaining) {
        return true;
    }

    let Ok(kind) = ProviderKind::from_str(&account.provider) else {
        return false;
    };
    crate::providers::quota_windows(kind, &snapshot.raw_json)
        .iter()
        .any(|window| {
            window.unit.as_str() == snapshot.unit.as_str() && below_threshold(window.remaining)
        })
}

// ---------------------------------------------------------------------------
// Accounts CRUD
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct AccountsResponse {
    pub accounts: Vec<AccountView>,
}

#[derive(Debug, Deserialize)]
pub struct CreateAccountRequest {
    pub label: String,
    pub provider: String,
    pub secret: String,
    #[serde(default)]
    pub config_json: Option<Value>,
    #[serde(default)]
    pub warn_threshold: Option<f64>,
    #[serde(default)]
    pub sort_order: Option<i64>,
    /// Account tag, e.g. `Personal` or `Work`. Defaults to `Personal`.
    #[serde(default)]
    pub tag: Option<String>,
    /// Subscription plan id from `GET /api/v1/plans`.
    #[serde(default)]
    pub plan_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateAccountRequest {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub warn_threshold: Option<Option<f64>>,
    #[serde(default)]
    pub config_json: Option<Value>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub sort_order: Option<i64>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub plan_id: Option<String>,
}

fn deserialize_double_option<'de, D>(deserializer: D) -> Result<Option<Option<f64>>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<f64>::deserialize(deserializer).map(Some)
}

pub async fn list_accounts(
    State(state): State<AppState>,
) -> Result<Json<AccountsResponse>, ApiError> {
    let summary = build_summary(&state).await?;
    Ok(Json(AccountsResponse {
        accounts: summary.accounts,
    }))
}

pub async fn create_account(
    State(state): State<AppState>,
    Json(body): Json<CreateAccountRequest>,
) -> Result<(StatusCode, Json<AccountView>), ApiError> {
    let label = validate_label(&body.label)?;
    let provider = ProviderKind::from_str(&body.provider).map_err(ApiError::BadRequest)?;
    let secret = validate_secret(&body.secret)?;
    let warn_threshold = validate_threshold(body.warn_threshold)?;
    let tag = match body.tag.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => validate_tag(raw)?,
        _ => "Personal".to_string(),
    };
    let config_json = config_to_string(body.config_json)?;
    let plan_id = body
        .plan_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let (conversion_rate, api_conversion_rate, vibe_conversion_rate) = match plan_id.as_deref() {
        Some(plan_id) => {
            let (rate, api_rate, vibe_rate) =
                resolve_plan_rates(&state.pricing_path, provider.as_str(), plan_id);
            (Some(rate), api_rate, vibe_rate)
        }
        None => (None, None, None),
    };

    let encrypted_secret = state.cipher.encrypt(secret).map_err(|error| {
        ApiError::Internal(anyhow::anyhow!("secret encryption failed: {error}"))
    })?;

    let account = accounts::create(
        &state.db,
        NewAccount {
            label,
            provider: provider.as_str().to_string(),
            encrypted_secret,
            config_json,
            warn_threshold,
            sort_order: body.sort_order.unwrap_or(0),
            tag,
            plan_id,
            conversion_rate,
            api_conversion_rate,
            vibe_conversion_rate,
        },
    )
    .await?;

    state.poller.spawn_refresh_account(account.id.clone());

    Ok((StatusCode::CREATED, Json(account_view(&account, None))))
}

pub async fn update_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateAccountRequest>,
) -> Result<Json<AccountView>, ApiError> {
    let mut changes = AccountChanges::default();

    if let Some(label) = body.label {
        changes.label = Some(validate_label(&label)?);
    }

    // A non-empty secret rotates the key; empty means "leave unchanged".
    if let Some(secret) = body.secret.as_deref() {
        if !secret.trim().is_empty() {
            let secret = validate_secret(secret)?;
            let encrypted = state.cipher.encrypt(secret).map_err(|error| {
                ApiError::Internal(anyhow::anyhow!("secret encryption failed: {error}"))
            })?;
            changes.encrypted_secret = Some(encrypted);
        }
    }

    if let Some(config) = body.config_json {
        changes.config_json = Some(config_to_string(Some(config))?);
    }

    if let Some(threshold) = body.warn_threshold {
        changes.warn_threshold = Some(validate_threshold(threshold)?);
    }

    if let Some(enabled) = body.enabled {
        changes.enabled = Some(enabled);
    }

    if let Some(sort_order) = body.sort_order {
        changes.sort_order = Some(sort_order);
    }

    if let Some(tag) = body.tag {
        changes.tag = Some(validate_tag(&tag)?);
    }

    if let Some(plan_id) = body
        .plan_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let existing = accounts::get(&state.db, &id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let (rate, api_rate, vibe_rate) =
            resolve_plan_rates(&state.pricing_path, &existing.provider, plan_id);
        changes.plan_id = Some(plan_id.to_string());
        changes.conversion_rate = Some(Some(rate));
        changes.api_conversion_rate = Some(api_rate);
        changes.vibe_conversion_rate = Some(vibe_rate);
    }

    let updated = accounts::update(&state.db, &id, changes)
        .await?
        .ok_or(ApiError::NotFound)?;
    let latest = snapshots::latest_for_account(&state.db, &id).await?;

    Ok(Json(account_view(&updated, latest)))
}

pub async fn delete_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if accounts::delete(&state.db, &id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

// ---------------------------------------------------------------------------
// Alert rules CRUD
// ---------------------------------------------------------------------------

pub async fn list_alerts(State(state): State<AppState>) -> Result<Json<Vec<AlertRule>>, ApiError> {
    let rules = alert_rules::list_all_rules(&state.db).await?;
    Ok(Json(rules))
}

pub async fn create_alert(
    State(state): State<AppState>,
    Json(mut rule): Json<AlertRule>,
) -> Result<StatusCode, ApiError> {
    if rule.id.trim().is_empty() {
        rule.id = uuid::Uuid::new_v4().to_string();
    }
    validate_alert_rule(&rule)?;
    if accounts::get(&state.db, &rule.account_id).await?.is_none() {
        return Err(ApiError::NotFound);
    }
    alert_rules::upsert_rule(&state.db, &rule).await?;
    Ok(StatusCode::CREATED)
}

pub async fn delete_alert(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    alert_rules::delete_rule(&state.db, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_alert_rule(rule: &AlertRule) -> Result<(), ApiError> {
    if rule.account_id.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "account_id must not be empty".to_string(),
        ));
    }
    if !matches!(
        rule.rule_type.as_str(),
        "percent_threshold" | "quota_exhausted" | "budget_exceeded"
    ) {
        return Err(ApiError::BadRequest(format!(
            "unsupported alert rule_type {:?}",
            rule.rule_type
        )));
    }
    if !rule.threshold.is_finite() || rule.threshold < 0.0 {
        return Err(ApiError::BadRequest(
            "threshold must be a finite number >= 0".to_string(),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Budgets CRUD
// ---------------------------------------------------------------------------

pub async fn list_budgets(State(state): State<AppState>) -> Result<Json<Vec<Budget>>, ApiError> {
    let budgets = budgets::list_all(&state.db).await?;
    Ok(Json(budgets))
}

pub async fn create_budget(
    State(state): State<AppState>,
    Json(mut budget): Json<Budget>,
) -> Result<StatusCode, ApiError> {
    if budget.id.trim().is_empty() {
        budget.id = uuid::Uuid::new_v4().to_string();
    }
    if budget.created_at <= 0 {
        budget.created_at = chrono::Utc::now().timestamp_millis();
    }
    validate_budget(&budget)?;
    budgets::upsert(&state.db, &budget).await?;
    Ok(StatusCode::CREATED)
}

pub async fn delete_budget(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    budgets::delete(&state.db, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_budget(budget: &Budget) -> Result<(), ApiError> {
    if budget.provider.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "provider must not be empty".to_string(),
        ));
    }
    if !budget.amount.is_finite() || budget.amount <= 0.0 {
        return Err(ApiError::BadRequest(
            "amount must be a finite number > 0".to_string(),
        ));
    }
    if budget.currency.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "currency must not be empty".to_string(),
        ));
    }
    if budget
        .start_balance
        .is_some_and(|value| !value.is_finite() || value < 0.0)
    {
        return Err(ApiError::BadRequest(
            "start_balance must be a finite number >= 0".to_string(),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// History
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    #[serde(default)]
    pub range: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct HistoryResponse {
    pub account_id: String,
    pub range: &'static str,
    pub points: Vec<HistoryPoint>,
    /// Server-computed usage statistics. Older servers omit this field and
    /// clients fall back to their local calculation.
    pub usage_analytics: Option<UsageAnalytics>,
}

#[derive(Debug, Serialize)]
pub struct HistoryPoint {
    pub fetched_at: String,
    pub status: String,
    pub error_message: Option<String>,
    pub unit: String,
    pub remaining: Option<f64>,
    pub limit_total: Option<f64>,
    pub used: Option<f64>,
    pub usage_24h_usd: Option<f64>,
    pub usage_24h_tokens: Option<i64>,
    pub windows: Vec<QuotaWindow>,
}

impl HistoryPoint {
    fn for_provider(snapshot: &Snapshot, provider: &str) -> Self {
        let mut point = Self::from(snapshot);
        point.windows = visible_windows(provider, snapshot);
        point
    }
}

impl From<&Snapshot> for HistoryPoint {
    fn from(snapshot: &Snapshot) -> Self {
        Self {
            fetched_at: snapshot.fetched_at.clone(),
            status: snapshot.status.clone(),
            error_message: snapshot.error_message.clone(),
            unit: snapshot.unit.clone(),
            remaining: snapshot.remaining,
            limit_total: snapshot.limit_total,
            used: snapshot.used,
            usage_24h_usd: snapshot.usage_24h_usd,
            usage_24h_tokens: snapshot.usage_24h_tokens,
            windows: Vec::new(),
        }
    }
}

pub async fn history(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<HistoryResponse>, ApiError> {
    let (range, days, bucket) = range_to_days(query.range.as_deref())?;

    let account = accounts::get(&state.db, &id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let since = db::rfc3339_days_ago(days);
    let snapshots = snapshots::history(
        &state.db,
        &id,
        &since,
        bucket,
        state.config.max_history_points,
    )
    .await?;
    let points: Vec<HistoryPoint> = snapshots
        .iter()
        .map(|snapshot| HistoryPoint::for_provider(snapshot, &account.provider))
        .collect();

    let latest_ok = points.iter().rev().find(|point| point.status == "ok");
    let limit_total = latest_ok.and_then(|point| point.limit_total);
    let current_remaining = latest_ok.and_then(|point| point.remaining);
    let usage_analytics = analytics::calculate_analytics(&points, limit_total, current_remaining);

    Ok(Json(HistoryResponse {
        account_id: id,
        range,
        points,
        usage_analytics,
    }))
}

fn range_to_days(raw: Option<&str>) -> Result<(&'static str, i64, Bucket), ApiError> {
    match raw.unwrap_or("7d") {
        // 24h keeps every 5-minute snapshot.
        "24h" => Ok(("24h", 1, Bucket::Raw)),
        // 7d is bucketed per UTC hour (~168 points).
        "7d" => Ok(("7d", 7, Bucket::Hour)),
        // 30d is bucketed per 6 hours (~120 points).
        "30d" => Ok(("30d", 30, Bucket::SixHours)),
        other => Err(ApiError::BadRequest(format!(
            "unsupported range {other:?}; use 24h, 7d or 30d"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
pub struct ExportQuery {
    #[serde(default)]
    pub format: Option<String>,
}

/// Serves a complete export as a downloadable JSON or CSV attachment.
///
/// Older clients keep their local export generator and fall back to it when
/// this endpoint returns 404, so the route is additive and needs no version
/// negotiation.
pub async fn export(
    State(state): State<AppState>,
    Query(query): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let format = query
        .format
        .as_deref()
        .unwrap_or("json")
        .trim()
        .to_ascii_lowercase();
    if !matches!(format.as_str(), "json" | "csv") {
        return Err(ApiError::BadRequest(format!(
            "unsupported export format {format:?}; use json or csv"
        )));
    }

    let accounts = accounts::list(&state.db, false).await?;
    let latest = snapshots::latest_all(&state.db).await?;
    let alert_rules = alert_rules::list_all_rules(&state.db).await?;
    let budgets = budgets::list_all(&state.db).await?;
    let document =
        crate::export::build_document(&accounts, &latest, alert_rules, budgets, db::now_rfc3339());

    let (content_type, extension, body) = if format == "csv" {
        (
            "text/csv; charset=utf-8",
            "csv",
            crate::export::encode_csv(&document).into_bytes(),
        )
    } else {
        (
            "application/json",
            "json",
            serde_json::to_vec_pretty(&document)?,
        )
    };

    let date = chrono::Utc::now().format("%Y-%m-%d");
    let disposition = format!("attachment; filename=\"llm-stats-export-{date}.{extension}\"");
    let disposition = HeaderValue::from_str(&disposition)
        .map_err(|error| ApiError::Internal(anyhow::anyhow!("invalid export filename: {error}")))?;

    let mut response = Response::new(Body::from(body));
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
        .headers_mut()
        .insert(header::CONTENT_DISPOSITION, disposition);
    Ok(response)
}

// ---------------------------------------------------------------------------
// Refresh
// ---------------------------------------------------------------------------

pub async fn refresh_account(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SummaryResponse>, ApiError> {
    match state.poller.refresh_account(&id).await {
        RefreshOutcome::Refreshed { success } => {
            if !success {
                tracing::warn!(
                    account_id = %id,
                    "manual refresh completed without an ok snapshot"
                );
            }
            Ok(Json(build_summary(&state).await?))
        }
        RefreshOutcome::Throttled { retry_after_secs } => {
            Err(ApiError::TooManyRequests { retry_after_secs })
        }
        RefreshOutcome::NotFound => Err(ApiError::NotFound),
        RefreshOutcome::Disabled => Err(ApiError::BadRequest(
            "account is disabled; enable it before refreshing".to_string(),
        )),
        RefreshOutcome::Failed => Err(ApiError::Internal(anyhow::anyhow!(
            "failed to load account {id}"
        ))),
    }
}

pub async fn refresh_all(State(state): State<AppState>) -> Result<Json<SummaryResponse>, ApiError> {
    match state.poller.refresh_all().await {
        RefreshAllOutcome::Refreshed => Ok(Json(build_summary(&state).await?)),
        RefreshAllOutcome::Throttled { retry_after_secs } => {
            Err(ApiError::TooManyRequests { retry_after_secs })
        }
    }
}

// ---------------------------------------------------------------------------
// Badge text
// ---------------------------------------------------------------------------

const BADGE_SEPARATOR: &str = " · ";
const PRIMARY_EPSILON: f64 = 0.005;

/// Renders the compact badge for `badge_mode`, matching the shared vectors in
/// `tests/badge-cases.json`. `None` means there is nothing worth showing.
pub fn compute_badge_text(
    summary: &SummaryResponse,
    badge_mode: &str,
    preferred_provider: &str,
    preferred_account_id: &str,
) -> Option<String> {
    match badge_mode {
        "total" => total_badge(summary),
        "lowestPercent" => lowest_percent_badge(summary).or_else(|| total_badge(summary)),
        "preferredProvider" => {
            let text = if preferred_provider.is_empty() {
                None
            } else {
                provider_badge(preferred_provider, summary)
            };
            match text {
                Some(text) => Some(format!(
                    "{} {text}",
                    short_provider_code(preferred_provider)
                )),
                None => total_badge(summary),
            }
        }
        "account" => {
            let account = if preferred_account_id.is_empty() {
                None
            } else {
                summary
                    .accounts
                    .iter()
                    .find(|account| account.id == preferred_account_id)
            };
            let text = account.and_then(account_badge);
            match (account, text) {
                (Some(account), Some(text)) => {
                    Some(format!("{} {text}", short_provider_code(&account.provider)))
                }
                _ => total_badge(summary),
            }
        }
        _ => total_badge(summary),
    }
}

fn total_badge(summary: &SummaryResponse) -> Option<String> {
    if let Some(usd) = summary.totals_by_currency.get("USD").copied() {
        if usd.is_finite() && usd > 0.0 {
            return Some(format_compact_currency(usd, "USD"));
        }
    }
    if let Some(cny) = summary.totals_by_currency.get("CNY").copied() {
        if cny.is_finite() && cny > 0.0 {
            return Some(format_compact_currency(cny, "CNY"));
        }
    }
    lowest_percent_badge(summary)
}

fn lowest_percent_badge(summary: &SummaryResponse) -> Option<String> {
    summary
        .accounts
        .iter()
        .filter(|account| account.enabled)
        .filter_map(|account| account.latest.as_ref().and_then(lowest_percent))
        .min_by(f64::total_cmp)
        .map(format_percent)
}

fn provider_badge(provider: &str, summary: &SummaryResponse) -> Option<String> {
    let accounts: Vec<&AccountView> = summary
        .accounts
        .iter()
        .filter(|account| account.provider == provider && account.enabled)
        .collect();

    if let Some(lowest) = accounts
        .iter()
        .filter_map(|account| account.latest.as_ref().and_then(lowest_percent))
        .min_by(f64::total_cmp)
    {
        return Some(format_percent(lowest));
    }

    for code in ["USD", "CNY"] {
        let mut total = 0.0;
        let mut window_values = Vec::new();

        for account in &accounts {
            let Some(snapshot) = account.latest.as_ref() else {
                continue;
            };
            if snapshot.status != "ok" || snapshot.unit != code {
                continue;
            }
            let Some(remaining) = snapshot.remaining.filter(|value| value.is_finite()) else {
                continue;
            };
            total = safe_add(total, remaining).unwrap_or(f64::INFINITY);

            for window in &snapshot.windows {
                if window.unit.as_str() != code {
                    continue;
                }
                let Some(window_remaining) = window.remaining.filter(|value| value.is_finite())
                else {
                    continue;
                };
                if represents_primary(window_remaining, window.reset_at.as_deref(), snapshot) {
                    continue;
                }
                window_values.push(format!(
                    "{}: {}",
                    shorten_window_label(&window.label),
                    format_compact_currency(window_remaining, code)
                ));
            }
        }

        if total.is_finite() && total > 0.0 {
            let primary_text = format_compact_currency(total, code);
            return if window_values.is_empty() {
                Some(primary_text)
            } else {
                Some(format!(
                    "{primary_text}{BADGE_SEPARATOR}{}",
                    window_values.join(BADGE_SEPARATOR)
                ))
            };
        }
    }

    None
}

fn shorten_window_label(label: &str) -> String {
    let lower = label.to_lowercase();
    if lower.contains("vibe") {
        "Vibe".to_string()
    } else if lower.contains("api") {
        "API".to_string()
    } else if lower.contains("session") {
        "Session".to_string()
    } else if lower.contains("weekly") {
        "Weekly".to_string()
    } else if lower.contains("monthly") {
        "Monthly".to_string()
    } else {
        label.chars().take(10).collect()
    }
}

fn account_badge(account: &AccountView) -> Option<String> {
    let snapshot = account.latest.as_ref()?;
    if snapshot.status != "ok" {
        return None;
    }

    let percentages = percent_windows(snapshot);
    if percentages.len() > 1 {
        let text = percentages
            .iter()
            .map(|value| format_percent(*value))
            .collect::<Vec<_>>()
            .join(BADGE_SEPARATOR);
        return Some(text);
    }
    if let Some(single) = percentages.first() {
        return Some(format_percent(*single));
    }

    let remaining = snapshot.remaining.filter(|value| value.is_finite())?;
    let unit = snapshot.unit.to_uppercase();
    let primary_text = match unit.as_str() {
        "USD" | "CNY" => format_compact_currency(remaining, &unit),
        _ => format_value(remaining, &unit),
    };

    if unit == "USD" || unit == "CNY" {
        let window_values: Vec<String> = snapshot
            .windows
            .iter()
            .filter(|window| window.unit.as_str() == unit)
            .filter_map(|window| {
                let window_remaining = window.remaining.filter(|value| value.is_finite())?;
                if represents_primary(window_remaining, window.reset_at.as_deref(), snapshot) {
                    return None;
                }
                Some(format!(
                    "{}: {}",
                    shorten_window_label(&window.label),
                    format_compact_currency(window_remaining, &unit)
                ))
            })
            .collect();
        if !window_values.is_empty() {
            return Some(format!(
                "{primary_text}{BADGE_SEPARATOR}{}",
                window_values.join(BADGE_SEPARATOR)
            ));
        }
    }

    Some(primary_text)
}

fn percent_windows(snapshot: &SnapshotView) -> Vec<f64> {
    if snapshot.status != "ok" || snapshot.unit != "PERCENT" {
        return Vec::new();
    }

    let mut percentages = Vec::new();
    if let Some(remaining) = snapshot.remaining.filter(|value| value.is_finite()) {
        percentages.push(remaining);
    }
    for window in &snapshot.windows {
        if window.unit.as_str() != "PERCENT" {
            continue;
        }
        let Some(remaining) = window.remaining.filter(|value| value.is_finite()) else {
            continue;
        };
        // The API already drops the primary window; guard anyway so a
        // duplicate can never render as "98% · 98% · 75%".
        if represents_primary(remaining, window.reset_at.as_deref(), snapshot) {
            continue;
        }
        percentages.push(remaining);
    }
    percentages
}

fn represents_primary(remaining: f64, reset_at: Option<&str>, snapshot: &SnapshotView) -> bool {
    let Some(primary) = snapshot.remaining.filter(|value| value.is_finite()) else {
        return false;
    };
    (primary - remaining).abs() < PRIMARY_EPSILON && reset_at == snapshot.reset_at.as_deref()
}

fn lowest_percent(snapshot: &SnapshotView) -> Option<f64> {
    percent_windows(snapshot).into_iter().min_by(f64::total_cmp)
}

fn format_percent(value: f64) -> String {
    format!("{}%", value.round() as i64)
}

fn format_compact_currency(value: f64, code: &str) -> String {
    if !value.is_finite() {
        return format!("— {code}");
    }
    let digits = if value >= 100.0 {
        0
    } else if value >= 10.0 {
        1
    } else {
        2
    };
    format!("{} {code}", format_fixed(value, digits))
}

fn format_fixed(value: f64, digits: u32) -> String {
    let scale = 10_f64.powi(digits as i32);
    let rounded = (value * scale).round();
    let negative = rounded < 0.0;
    let magnitude = rounded.abs();

    if !magnitude.is_finite() || magnitude >= 1e15 {
        let sign = if negative { "-" } else { "" };
        return format!("{sign}{magnitude:.0}");
    }

    let scaled = magnitude as u64;
    let scale_int = scale as u64;
    let integer_part = scaled / scale_int;
    let fraction_part = scaled % scale_int;
    let sign = if negative { "-" } else { "" };
    if digits == 0 {
        return format!("{sign}{integer_part}");
    }
    let fraction = format!("{fraction_part:0width$}", width = digits as usize);
    format!("{sign}{integer_part}.{fraction}")
}

fn format_value(value: f64, unit: &str) -> String {
    match unit.to_uppercase().as_str() {
        "USD" | "CNY" => format_compact_currency(value, &unit.to_uppercase()),
        "PERCENT" => format_percent(value),
        "TOKENS" => format!("{} tokens", compact_name(value)),
        _ => format!("{value:.2} credits"),
    }
}

fn compact_name(value: f64) -> String {
    let absolute = value.abs();
    let (divisor, suffix) = if absolute >= 1_000_000_000.0 {
        (1_000_000_000.0, Some("B"))
    } else if absolute >= 1_000_000.0 {
        (1_000_000.0, Some("M"))
    } else if absolute >= 1_000.0 {
        (1_000.0, Some("K"))
    } else {
        (1.0, None)
    };

    match suffix {
        None => format!("{value:.0}"),
        Some(suffix) => {
            let scaled = (value / divisor * 10.0).round() / 10.0;
            let text = if scaled.fract() == 0.0 {
                format!("{scaled:.0}")
            } else {
                format!("{scaled:.1}")
            };
            format!("{text} {suffix}")
        }
    }
}

fn short_provider_code(provider: &str) -> &'static str {
    match provider {
        "ollama" => "O",
        "deepseek" => "DS",
        "qwen_token_plan" => "Q",
        "kimi" => "K",
        "mimo" => "M",
        "minimax" => "MM",
        "zai" => "Z",
        "kimi_coding" => "KC",
        "opencode_go" => "OC",
        "mistral" => "M",
        "openai_codex" => "CX",
        "openrouter" => "OR",
        "openai" => "OA",
        "antigravity" => "AG",
        "siliconflow" => "SF",
        "xai" => "XA",
        "anthropic" => "AN",
        _ => "•",
    }
}

// ---------------------------------------------------------------------------
// Validation helpers
// ---------------------------------------------------------------------------

fn validate_label(raw: &str) -> Result<String, ApiError> {
    let label = raw.trim();
    if label.is_empty() {
        return Err(ApiError::BadRequest("label must not be empty".to_string()));
    }
    if label.chars().count() > 200 {
        return Err(ApiError::BadRequest(
            "label must be at most 200 characters".to_string(),
        ));
    }
    Ok(label.to_string())
}

fn validate_tag(raw: &str) -> Result<String, ApiError> {
    let tag = raw.trim();
    if tag.is_empty() {
        return Err(ApiError::BadRequest("tag must not be empty".to_string()));
    }
    if tag.chars().count() > 64 {
        return Err(ApiError::BadRequest(
            "tag must be at most 64 characters".to_string(),
        ));
    }
    Ok(tag.to_string())
}

fn validate_secret(raw: &str) -> Result<&str, ApiError> {
    let secret = raw.trim();
    if secret.is_empty() {
        return Err(ApiError::BadRequest("secret must not be empty".to_string()));
    }
    if secret.chars().count() > 8192 {
        return Err(ApiError::BadRequest(
            "secret is unreasonably long (max 8192 characters)".to_string(),
        ));
    }
    Ok(secret)
}

fn validate_threshold(value: Option<f64>) -> Result<Option<f64>, ApiError> {
    match value {
        Some(value) if !value.is_finite() => Err(ApiError::BadRequest(
            "warn_threshold must be a finite number".to_string(),
        )),
        Some(value) if value < 0.0 => Err(ApiError::BadRequest(
            "warn_threshold must be >= 0".to_string(),
        )),
        other => Ok(other),
    }
}

/// Resolves the stored conversion rates for a selected plan.
///
/// Unknown plans (or providers without a plan catalog) fall back to a 1.0
/// conversion rate so older clients sending an arbitrary `plan_id` keep
/// working with raw balance semantics.
fn resolve_plan_rates(
    pricing_path: &std::path::Path,
    provider: &str,
    plan_id: &str,
) -> (f64, Option<f64>, Option<f64>) {
    let plan = pricing::load_pricing_from(pricing_path)
        .ok()
        .and_then(|pricing| pricing.plans_for(provider))
        .and_then(|plans| plans.into_iter().find(|plan| plan.id == plan_id));
    match plan {
        Some(plan) => (
            plan.conversion_rate,
            plan.api_conversion_rate,
            plan.vibe_conversion_rate,
        ),
        None => (1.0, None, None),
    }
}

fn config_to_string(value: Option<Value>) -> Result<String, ApiError> {
    let value = value.unwrap_or_else(|| Value::Object(serde_json::Map::new()));
    if !value.is_object() {
        return Err(ApiError::BadRequest(
            "config_json must be a JSON object".to_string(),
        ));
    }
    serde_json::to_string(&value).map_err(|error| {
        ApiError::Internal(anyhow::anyhow!("config_json serialization failed: {error}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot(raw: Value, remaining: f64, reset_at: Option<&str>) -> Snapshot {
        Snapshot {
            id: 1,
            account_id: "account".to_string(),
            fetched_at: "2026-12-08T09:00:00Z".to_string(),
            status: "ok".to_string(),
            error_message: None,
            unit: "PERCENT".to_string(),
            remaining: Some(remaining),
            limit_total: Some(100.0),
            used: None,
            secondary_balance: None,
            secondary_label: None,
            reset_at: reset_at.map(str::to_string),
            usage_24h_usd: None,
            usage_24h_tokens: None,
            rate_limit_remaining: None,
            rate_limit_limit: None,
            rate_limit_reset: None,
            rate_limit_remaining_requests: None,
            rate_limit_limit_requests: None,
            rate_limit_remaining_tokens: None,
            rate_limit_limit_tokens: None,
            raw_json: raw.to_string(),
        }
    }

    #[test]
    fn snapshot_view_exposes_model_usage_for_supported_providers() {
        let raw = json!({
            "model_remains": [{
                "model_name": "MiniMax-M2.7",
                "current_interval_remaining_percent": 25.0
            }]
        });
        let snapshot = snapshot(raw, 25.0, None);
        let view = SnapshotView::for_provider(&snapshot, "minimax");
        assert_eq!(view.model_usage.len(), 1);
        assert_eq!(view.model_usage[0].model_name, "MiniMax-M2.7");
        assert!((view.model_usage[0].usage - 75.0).abs() < 1e-6);
        assert_eq!(view.model_breakdown.len(), 1);
        assert_eq!(view.model_breakdown[0].model_name, "MiniMax-M2.7");
        assert!((view.model_breakdown[0].share_percentage - 100.0).abs() < 1e-6);

        let ollama_view = SnapshotView::for_provider(&snapshot, "ollama");
        assert!(ollama_view.model_usage.is_empty());
        assert!(ollama_view.model_breakdown.is_empty());
    }

    #[test]
    fn visible_windows_drops_only_the_primary_session_window() {
        let raw = json!({
            "balance": {
                "included": {
                    "session": {
                        "remaining_percent": 75.0,
                        "resets_at": "2026-12-08T15:00:00Z"
                    },
                    "weekly": {
                        "remaining_percent": 40.0,
                        "resets_at": "2026-12-14T00:00:00Z"
                    }
                }
            }
        });
        let snapshot = snapshot(raw, 75.0, Some("2026-12-08T15:00:00Z"));

        let windows = visible_windows("ollama", &snapshot);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Weekly");
        assert_eq!(windows[0].remaining, Some(40.0));
    }

    #[test]
    fn visible_windows_keeps_weekly_when_it_matches_the_primary_values() {
        // Both windows at 100% and without reset metadata (fresh period): the
        // session window is the primary, but the weekly window must survive.
        let raw = json!({
            "balance": {
                "included": {
                    "session": { "remaining_percent": 100.0 },
                    "weekly": { "remaining_percent": 100.0 }
                }
            }
        });
        let snapshot = snapshot(raw, 100.0, None);

        let windows = visible_windows("ollama", &snapshot);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Weekly");
        assert_eq!(windows[0].remaining, Some(100.0));
    }
}
