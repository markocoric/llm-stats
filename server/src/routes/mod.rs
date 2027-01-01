//! HTTP routing.

pub mod admin_plans;
pub mod analytics;
pub mod api;
pub mod cost_intelligence;
pub mod local_ollama;
pub mod plan_recommendation;
pub mod plans;
pub mod pricing_history;
pub mod version;
pub mod web;

use std::time::Duration;

use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware;
use axum::routing::{get, patch, post, put};
use axum::Router;
use tower::limit::ConcurrencyLimitLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::auth;
use crate::state::AppState;

/// Maximum requests processed at once; excess requests queue and eventually
/// hit the timeout instead of exhausting memory or provider sockets.
const MAX_CONCURRENT_REQUESTS: usize = 128;
/// Backstop request timeout. Sized above the worst-case full refresh
/// (64 accounts / 5 concurrent polls / 15s provider timeout ≈ 200s).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

/// Content Security Policy for the embedded dashboard.
///
/// `style-src` allows inline styles because the dashboard sets progress-bar
/// widths through the CSSOM; scripts remain same-origin only.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; \
     img-src 'self' data:; \
     style-src 'self' 'unsafe-inline'; \
     script-src 'self'; \
     connect-src 'self'; \
     frame-ancestors 'none'; \
     base-uri 'none'; \
     form-action 'self'";

/// Builds the full application router.
pub fn build_router(state: AppState) -> Router {
    let protected = Router::new()
        .route("/summary", get(api::summary))
        .route(
            "/accounts",
            get(api::list_accounts).post(api::create_account),
        )
        .route(
            "/accounts/{id}",
            patch(api::update_account).delete(api::delete_account),
        )
        .route("/accounts/{id}/history", get(api::history))
        .route("/accounts/{id}/refresh", post(api::refresh_account))
        .route("/alerts", get(api::list_alerts).post(api::create_alert))
        .route("/alerts/{id}", axum::routing::delete(api::delete_alert))
        .route("/budgets", get(api::list_budgets).post(api::create_budget))
        .route("/budgets/{id}", axum::routing::delete(api::delete_budget))
        .route("/refresh", post(api::refresh_all))
        .route("/export", get(api::export))
        .route("/analytics", get(analytics::get_analytics))
        .route(
            "/cost-intelligence",
            get(cost_intelligence::get_cost_intelligence),
        )
        .route(
            "/plan-recommendation",
            get(plan_recommendation::get_plan_recommendation),
        )
        .route("/plans", get(plans::get_plans))
        .route(
            "/pricing-history",
            get(pricing_history::get_pricing_history),
        )
        .route("/local-ollama", get(local_ollama::latest))
        .route("/local-ollama/report", post(local_ollama::report))
        .route(
            "/admin/record-pricing",
            post(pricing_history::record_pricing),
        )
        .route(
            "/admin/plans",
            get(admin_plans::list_all_plans)
                .post(admin_plans::create_plan)
                .route_layer(middleware::from_fn_with_state(
                    state.clone(),
                    auth::require_admin_session,
                )),
        )
        .route(
            "/admin/plans/{provider}/{plan_id}",
            put(admin_plans::update_plan)
                .delete(admin_plans::delete_plan)
                .route_layer(middleware::from_fn_with_state(
                    state.clone(),
                    auth::require_admin_session,
                )),
        )
        .route("/logout", post(api::logout))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    Router::new()
        .route("/api/v1/health", get(api::health))
        .route("/api/v1/version", get(version::get_version))
        .route("/api/v1/login", post(api::login))
        .nest("/api/v1", protected)
        .route("/", get(web::index))
        .route("/admin-plans.html", get(web::admin_plans))
        .route("/docs", get(web::api_docs))
        .route("/assets/{*path}", get(web::asset))
        .with_state(state)
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CONTENT_SECURITY_POLICY),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(ConcurrencyLimitLayer::new(MAX_CONCURRENT_REQUESTS))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            REQUEST_TIMEOUT,
        ))
        .layer(TraceLayer::new_for_http())
}
