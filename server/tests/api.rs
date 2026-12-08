//! HTTP-level integration tests for the API router (no network providers).

use std::sync::Arc;
use std::time::Duration;

use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
use argon2::Argon2;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::Router;
use chrono::{Duration as ChronoDuration, SecondsFormat, Utc};
use http_body_util::BodyExt;
use llm_stats_server::auth::SessionSigner;
use llm_stats_server::config::Config;
use llm_stats_server::crypto::SecretCipher;
use llm_stats_server::db;
use llm_stats_server::db::accounts::{self, NewAccount};
use llm_stats_server::db::snapshots::{self, NewSnapshot, STATUS_OK};
use llm_stats_server::db::Database;
use llm_stats_server::poller::Poller;
use llm_stats_server::routes;
use llm_stats_server::state::{self, AppState};
use serde_json::{json, Value};
use tower::ServiceExt;
use zeroize::Zeroizing;

const TEST_TOKEN: &str = "test-client-token-0123456789";
const TEST_PASSWORD: &str = "correct horse battery staple";
const LEGACY_BALANCE: &str = include_str!("fixtures/ollama_balance_legacy.json");
const STANDARD_BALANCE: &str = include_str!("fixtures/ollama_balance_standard.json");
const KIMI_BALANCE: &str = include_str!("fixtures/kimi_balance.json");
const MIMO_BALANCE: &str = include_str!("fixtures/mimo_balance.json");
const MINIMAX_TOKEN_PLAN: &str = include_str!("fixtures/minimax_token_plan.json");

struct TestApp {
    _dir: tempfile::TempDir,
    app: Router,
    db: Database,
    cipher: Arc<SecretCipher>,
}

async fn test_app() -> TestApp {
    let dir = tempfile::tempdir().expect("temporary directory");
    let db = Database::open_local(dir.path().join("api-test.db"))
        .await
        .expect("open database");

    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(TEST_PASSWORD.as_bytes(), &salt)
        .expect("hash test password")
        .to_string();

    let config = Arc::new(Config {
        bind_addr: "127.0.0.1:0".parse().expect("socket address"),
        turso_database_url: "file:unused".to_string(),
        turso_auth_token: None,
        master_key: Zeroizing::new([1u8; 32]),
        session_secret: Zeroizing::new([2u8; 32]),
        client_api_token: Zeroizing::new(TEST_TOKEN.to_string()),
        admin_password_hash: Zeroizing::new(password_hash),
        cookie_secure: false,
        session_ttl: Duration::from_secs(3600),
        poll_interval: Duration::from_secs(3600),
        refresh_throttle: Duration::from_secs(15),
        http_connect_timeout: Duration::from_secs(1),
        http_request_timeout: Duration::from_secs(2),
        max_history_points: 1000,
        snapshot_retention_days: 90,
    });

    let cipher = Arc::new(SecretCipher::new(&[1u8; 32]).expect("cipher"));
    let sessions = Arc::new(SessionSigner::new(&[2u8; 32]));
    let http = state::build_http_client(&config).expect("http client");
    let poller = Arc::new(Poller::new(
        db.clone(),
        cipher.clone(),
        config.clone(),
        http.clone(),
    ));

    let app = routes::build_router(AppState {
        config,
        db: db.clone(),
        cipher: cipher.clone(),
        sessions,
        http,
        poller,
        login_throttle: Arc::new(state::LoginThrottle::new()),
    });

    TestApp {
        _dir: dir,
        app,
        db,
        cipher,
    }
}

fn request(method: Method, uri: &str) -> axum::http::request::Builder {
    Request::builder().method(method).uri(uri)
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = app.clone().oneshot(request).await.expect("router call");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("JSON body")
    };
    (status, headers, json)
}

async fn send_raw(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, String) {
    let response = app.clone().oneshot(request).await.expect("router call");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

async fn login(app: &Router, password: &str) -> (StatusCode, axum::http::HeaderMap) {
    let response = app
        .clone()
        .oneshot(
            request(Method::POST, "/api/v1/login")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "password": password }).to_string()))
                .expect("login request"),
        )
        .await
        .expect("login call");
    (response.status(), response.headers().clone())
}

#[tokio::test]
async fn health_is_public() {
    let test = test_app().await;
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/health")
            .body(Body::empty())
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn dashboard_assets_are_served_with_security_headers() {
    let test = test_app().await;

    let (status, headers, body) = send_raw(
        &test.app,
        request(Method::GET, "/")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let content_type = headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(content_type.starts_with("text/html"), "{content_type}");
    assert!(body.contains("llm-stats"));
    assert!(body.contains("/assets/app.js"));
    assert!(headers.get("content-security-policy").is_some());
    assert_eq!(
        headers
            .get("x-content-type-options")
            .and_then(|value| value.to_str().ok()),
        Some("nosniff")
    );

    let (status, headers, body) = send_raw(
        &test.app,
        request(Method::GET, "/assets/app.js")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let content_type = headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(content_type.contains("javascript"), "{content_type}");
    assert_eq!(
        headers
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-cache")
    );
    assert!(body.contains("/api/v1/summary"));

    let (status, headers, _) = send_raw(
        &test.app,
        request(Method::GET, "/assets/vendor/chart.umd.min.js")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cache = headers
        .get("cache-control")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    assert!(cache.contains("immutable"), "{cache}");

    let (status, _, _) = send_raw(
        &test.app,
        request(Method::GET, "/assets/missing.js")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn protected_routes_reject_missing_credentials() {
    let test = test_app().await;
    let cases = [
        (Method::GET, "/api/v1/summary"),
        (Method::GET, "/api/v1/accounts"),
        (Method::POST, "/api/v1/refresh"),
        (Method::POST, "/api/v1/accounts/any/refresh"),
        (Method::GET, "/api/v1/accounts/any/history"),
        (Method::PATCH, "/api/v1/accounts/any"),
        (Method::DELETE, "/api/v1/accounts/any"),
    ];

    for (method, uri) in cases {
        let (status, _, body) = send(
            &test.app,
            request(method.clone(), uri)
                .body(Body::empty())
                .expect("request"),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        assert_eq!(body["error"]["code"], "unauthorized", "{method} {uri}");
    }
}

#[tokio::test]
async fn bearer_token_authorizes_api_calls() {
    let test = test_app().await;
    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", format!("Bearer {TEST_TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["accounts"].as_array().map(Vec::len), Some(0));
    assert_eq!(body["has_warnings"], false);

    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", "Bearer wrong-token-000000000000000")
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_sets_hardened_cookie_that_authorizes_requests() {
    let test = test_app().await;

    let (status, _) = login(&test.app, "wrong-password").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, headers) = login(&test.app, TEST_PASSWORD).await;
    assert_eq!(status, StatusCode::OK);

    let set_cookie = headers
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie header");
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));

    let cookie_pair = set_cookie
        .split(';')
        .next()
        .expect("cookie pair")
        .to_string();

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("cookie", cookie_pair)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["accounts"].as_array().map(Vec::len), Some(0));
}

#[tokio::test]
async fn login_is_rate_limited() {
    let test = test_app().await;

    for _ in 0..state::LOGIN_MAX_ATTEMPTS {
        let (status, _) = login(&test.app, "wrong-password").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // Even the correct password is rejected once the budget is exhausted.
    let (status, headers) = login(&test.app, TEST_PASSWORD).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.get("retry-after").is_some());
}

#[tokio::test]
async fn logout_revokes_session_server_side() {
    let test = test_app().await;

    let (status, headers) = login(&test.app, TEST_PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
    let set_cookie = headers
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie header");
    let cookie_pair = set_cookie
        .split(';')
        .next()
        .expect("cookie pair")
        .to_string();

    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("cookie", cookie_pair.clone())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send(
        &test.app,
        request(Method::POST, "/api/v1/logout")
            .header("cookie", cookie_pair.clone())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The same unexpired cookie must now be rejected server-side.
    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("cookie", cookie_pair)
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn account_creation_over_limit_returns_conflict() {
    let test = test_app().await;

    // The invalid CLI command makes every background refresh fail fast
    // without spawning processes or touching the network.
    let body = json!({
        "label": "bulk",
        "provider": "qwen_token_plan",
        "secret": "placeholder-secret",
        "config_json": { "command": "definitely-not-bl" },
    });

    for _ in 0..llm_stats_server::db::accounts::MAX_ACCOUNTS {
        let (status, _, _) = send(
            &test.app,
            request(Method::POST, "/api/v1/accounts")
                .header("authorization", format!("Bearer {TEST_TOKEN}"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request"),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
    }

    let (status, _, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/accounts")
            .header("authorization", format!("Bearer {TEST_TOKEN}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "label": "overflow",
                    "provider": "qwen_token_plan",
                    "secret": "placeholder-secret",
                })
                .to_string(),
            ))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "conflict");
}

#[tokio::test]
async fn account_creation_encrypts_secret_and_never_returns_it() {
    let test = test_app().await;
    let secret = "super-secret-qwen-token";

    let (status, _, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/accounts")
            .header("authorization", format!("Bearer {TEST_TOKEN}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "label": "Qwen SG",
                    "provider": "qwen_token_plan",
                    "secret": secret,
                    // `false` exits immediately, so the background refresh cannot
                    // reach the network or hang the test.
                    "config_json": { "command": "/usr/bin/false", "args": [], "timeout_secs": 1 },
                    "warn_threshold": 5.0
                })
                .to_string(),
            ))
            .expect("request"),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(body.get("secret").is_none());
    assert!(body.get("encrypted_secret").is_none());

    let id = body["id"].as_str().expect("account id").to_string();
    let stored = accounts::get(&test.db, &id)
        .await
        .expect("get account")
        .expect("account exists");
    assert_ne!(stored.encrypted_secret, secret);
    assert_eq!(
        test.cipher
            .decrypt(&stored.encrypted_secret)
            .expect("decrypt stored secret"),
        secret
    );

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/accounts")
            .header("authorization", format!("Bearer {TEST_TOKEN}"))
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["accounts"][0]["label"], "Qwen SG");
}

#[tokio::test]
async fn create_account_validates_input() {
    let test = test_app().await;

    let cases = [
        json!({ "label": "x", "provider": "unknown", "secret": "s" }),
        json!({ "label": "   ", "provider": "ollama", "secret": "s" }),
        json!({ "label": "x", "provider": "ollama", "secret": "   " }),
        json!({ "label": "x", "provider": "ollama", "secret": "s", "config_json": [1, 2] }),
        json!({ "label": "x", "provider": "ollama", "secret": "s", "warn_threshold": -1.0 }),
    ];

    for case in cases {
        let (status, _, body) = send(
            &test.app,
            request(Method::POST, "/api/v1/accounts")
                .header("authorization", format!("Bearer {TEST_TOKEN}"))
                .header("content-type", "application/json")
                .body(Body::from(case.to_string()))
                .expect("request"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{case}: {body}");
    }
}

#[tokio::test]
async fn legacy_ollama_windows_are_exposed_and_drive_warnings() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let legacy = accounts::create(
        &test.db,
        NewAccount {
            label: "Ollama Old".to_string(),
            provider: "ollama".to_string(),
            encrypted_secret: "placeholder".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: Some(50.0),
            sort_order: 0,
        },
    )
    .await
    .expect("legacy account");

    let credit = accounts::create(
        &test.db,
        NewAccount {
            label: "Ollama Credit".to_string(),
            provider: "ollama".to_string(),
            encrypted_secret: "placeholder".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: Some(10.0),
            sort_order: 1,
        },
    )
    .await
    .expect("credit account");

    let legacy_raw = json!({
        "balance": serde_json::from_str::<Value>(LEGACY_BALANCE).expect("legacy fixture")
    });
    snapshots::insert(
        &test.db,
        &NewSnapshot {
            account_id: legacy.id.clone(),
            fetched_at: db::now_rfc3339(),
            status: STATUS_OK.to_string(),
            error_message: None,
            unit: "PERCENT".to_string(),
            remaining: Some(75.0),
            limit_total: Some(100.0),
            used: Some(25.0),
            secondary_balance: Some(25.0),
            secondary_label: Some("purchased_usd".to_string()),
            reset_at: Some("2026-10-01T07:00:00Z".to_string()),
            usage_24h_usd: None,
            usage_24h_tokens: None,
            raw_json: legacy_raw.to_string(),
        },
    )
    .await
    .expect("insert legacy snapshot");

    let standard_raw = json!({
        "balance": serde_json::from_str::<Value>(STANDARD_BALANCE).expect("standard fixture")
    });
    snapshots::insert(
        &test.db,
        &NewSnapshot {
            account_id: credit.id.clone(),
            fetched_at: db::now_rfc3339(),
            status: STATUS_OK.to_string(),
            error_message: None,
            unit: "USD".to_string(),
            remaining: Some(72.5),
            limit_total: Some(100.0),
            used: Some(27.5),
            secondary_balance: Some(25.0),
            secondary_label: Some("purchased_usd".to_string()),
            reset_at: Some("2026-10-15T09:30:00Z".to_string()),
            usage_24h_usd: Some(1.42),
            usage_24h_tokens: Some(165_600),
            raw_json: standard_raw.to_string(),
        },
    )
    .await
    .expect("insert credit snapshot");

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let accounts_json = body["accounts"].as_array().expect("accounts array");
    let legacy_view = accounts_json
        .iter()
        .find(|account| account["label"] == "Ollama Old")
        .expect("legacy account view");

    let windows = legacy_view["latest"]["windows"]
        .as_array()
        .expect("legacy windows");
    assert_eq!(
        windows.len(),
        1,
        "primary session window must be filtered out"
    );
    assert_eq!(windows[0]["label"].as_str(), Some("Weekly"));
    assert_eq!(windows[0]["remaining"].as_f64(), Some(40.0));
    assert_eq!(windows[0]["used"].as_f64(), Some(60.0));
    assert_eq!(
        windows[0]["reset_at"].as_str(),
        Some("2026-10-05T00:00:00Z")
    );

    // Session is at 75% (above 50), but the weekly window is at 40% (below 50).
    assert_eq!(legacy_view["is_warning"].as_bool(), Some(true));

    let credit_view = accounts_json
        .iter()
        .find(|account| account["label"] == "Ollama Credit")
        .expect("credit account view");
    assert_eq!(
        credit_view["latest"]["windows"].as_array().map(Vec::len),
        Some(0)
    );
    assert_eq!(credit_view["is_warning"].as_bool(), Some(false));
    assert_eq!(body["has_warnings"].as_bool(), Some(true));
}

#[tokio::test]
async fn kimi_prepaid_snapshot_has_no_windows_and_warns_on_low_balance() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let account = accounts::create(
        &test.db,
        NewAccount {
            label: "Kimi PAYG".to_string(),
            provider: "kimi".to_string(),
            encrypted_secret: "placeholder".to_string(),
            config_json: r#"{"region":"intl"}"#.to_string(),
            warn_threshold: Some(10.0),
            sort_order: 0,
        },
    )
    .await
    .expect("kimi account");

    let raw: Value = serde_json::from_str(KIMI_BALANCE).expect("kimi fixture");
    snapshots::insert(
        &test.db,
        &NewSnapshot {
            account_id: account.id.clone(),
            fetched_at: db::now_rfc3339(),
            status: STATUS_OK.to_string(),
            error_message: None,
            unit: "USD".to_string(),
            remaining: Some(9.5),
            limit_total: None,
            used: None,
            secondary_balance: Some(6.5),
            secondary_label: Some("voucher_balance".to_string()),
            reset_at: None,
            usage_24h_usd: None,
            usage_24h_tokens: None,
            raw_json: raw.to_string(),
        },
    )
    .await
    .expect("insert kimi snapshot");

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let view = body["accounts"]
        .as_array()
        .expect("accounts array")
        .iter()
        .find(|account| account["label"] == "Kimi PAYG")
        .expect("kimi account view");

    assert_eq!(view["provider"].as_str(), Some("kimi"));
    assert_eq!(view["latest"]["unit"].as_str(), Some("USD"));
    assert_eq!(view["latest"]["remaining"].as_f64(), Some(9.5));
    assert_eq!(view["latest"]["reset_at"].as_str(), None);
    assert_eq!(
        view["latest"]["secondary_label"].as_str(),
        Some("voucher_balance")
    );
    // Prepaid balance has no reset cycle, so the badge must not invent windows.
    assert_eq!(view["latest"]["windows"].as_array().map(Vec::len), Some(0));
    assert_eq!(view["is_warning"].as_bool(), Some(true));
    assert_eq!(body["has_warnings"].as_bool(), Some(true));
}

#[tokio::test]
async fn prepaid_providers_report_balances_without_windows() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    // Both adapters store a provider payload that has no reset cycle; the API
    // must not synthesize quota windows from it.
    let cases = [
        (
            "mimo",
            MIMO_BALANCE,
            "CNY",
            15.0,
            Some("gift_balance"),
            r#"{}"#,
        ),
        (
            "moonshot",
            KIMI_BALANCE,
            "USD",
            49.58894,
            Some("voucher_balance"),
            r#"{"region":"cn"}"#,
        ),
    ];

    for (index, (provider, fixture, unit, remaining, secondary, config)) in
        cases.into_iter().enumerate()
    {
        let label = format!("Prepaid {provider}");
        let account = accounts::create(
            &test.db,
            NewAccount {
                label: label.clone(),
                provider: provider.to_string(),
                encrypted_secret: "placeholder".to_string(),
                config_json: config.to_string(),
                warn_threshold: Some(100.0),
                sort_order: index as i64,
            },
        )
        .await
        .expect("prepaid account");

        let raw: Value = serde_json::from_str(fixture).expect("provider fixture");
        snapshots::insert(
            &test.db,
            &NewSnapshot {
                account_id: account.id.clone(),
                fetched_at: db::now_rfc3339(),
                status: STATUS_OK.to_string(),
                error_message: None,
                unit: unit.to_string(),
                remaining: Some(remaining),
                limit_total: None,
                used: None,
                secondary_balance: Some(2.5),
                secondary_label: secondary.map(str::to_string),
                reset_at: None,
                usage_24h_usd: None,
                usage_24h_tokens: None,
                raw_json: raw.to_string(),
            },
        )
        .await
        .expect("insert prepaid snapshot");
    }

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let accounts_json = body["accounts"].as_array().expect("accounts array");
    for (provider, _, unit, remaining, secondary, _) in cases {
        let view = accounts_json
            .iter()
            .find(|account| account["label"] == format!("Prepaid {provider}"))
            .unwrap_or_else(|| panic!("{provider} account view"));

        // The alias must normalize to the canonical provider id.
        let canonical = if provider == "moonshot" {
            "kimi"
        } else {
            provider
        };
        assert_eq!(view["provider"].as_str(), Some(canonical));
        assert_eq!(view["latest"]["unit"].as_str(), Some(unit));
        assert_eq!(view["latest"]["remaining"].as_f64(), Some(remaining));
        assert_eq!(view["latest"]["reset_at"].as_str(), None);
        assert_eq!(view["latest"]["secondary_label"].as_str(), secondary);
        assert_eq!(
            view["latest"]["windows"].as_array().map(Vec::len),
            Some(0),
            "{provider} prepaid balance has no windows"
        );
        // warn_threshold of 100 must trip for any finite balance.
        assert_eq!(view["is_warning"].as_bool(), Some(true));
    }
}

#[tokio::test]
async fn minimax_token_plan_windows_are_exposed_and_deduplicated() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let account = accounts::create(
        &test.db,
        NewAccount {
            label: "MiniMax Plan".to_string(),
            provider: "minimax".to_string(),
            encrypted_secret: "sk-api-placeholder".to_string(),
            config_json: r#"{"region":"intl","product":"token_plan"}"#.to_string(),
            warn_threshold: Some(50.0),
            sort_order: 0,
        },
    )
    .await
    .expect("minimax account");

    let raw: Value = serde_json::from_str(MINIMAX_TOKEN_PLAN).expect("minimax fixture");
    snapshots::insert(
        &test.db,
        &NewSnapshot {
            account_id: account.id.clone(),
            fetched_at: db::now_rfc3339(),
            status: STATUS_OK.to_string(),
            error_message: None,
            unit: "PERCENT".to_string(),
            // Primary is the tightest window (session at 6.5%).
            remaining: Some(6.5),
            limit_total: Some(100.0),
            used: Some(93.5),
            secondary_balance: None,
            secondary_label: None,
            // Same value and reset as the session window, so it must be hidden.
            reset_at: Some("2024-04-12T21:00:00Z".to_string()),
            usage_24h_usd: None,
            usage_24h_tokens: None,
            raw_json: raw.to_string(),
        },
    )
    .await
    .expect("insert minimax snapshot");

    let (status, _, body) = send(
        &test.app,
        request(Method::GET, "/api/v1/summary")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let view = body["accounts"]
        .as_array()
        .expect("accounts array")
        .iter()
        .find(|account| account["label"] == "MiniMax Plan")
        .expect("minimax account view");

    let windows = view["latest"]["windows"]
        .as_array()
        .expect("minimax windows");
    assert_eq!(
        windows.len(),
        1,
        "the session window duplicates the primary metric"
    );
    assert_eq!(windows[0]["label"].as_str(), Some("Weekly"));
    assert_eq!(windows[0]["remaining"].as_f64(), Some(77.5));
    assert_eq!(
        windows[0]["reset_at"].as_str(),
        Some("2024-04-15T00:00:00Z")
    );

    // Session at 6.5% is below the 50% threshold.
    assert_eq!(view["is_warning"].as_bool(), Some(true));
}

#[tokio::test]
async fn history_ranges_use_hour_and_six_hour_buckets() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let account = accounts::create(
        &test.db,
        NewAccount {
            label: "Downsample".to_string(),
            provider: "ollama".to_string(),
            encrypted_secret: "placeholder".to_string(),
            config_json: "{}".to_string(),
            warn_threshold: None,
            sort_order: 0,
        },
    )
    .await
    .expect("create account");

    let day = (Utc::now() - ChronoDuration::days(1)).date_naive();
    let at = |hour: u32, minute: u32| {
        day.and_hms_opt(hour, minute, 0)
            .expect("valid time")
            .and_utc()
            .to_rfc3339_opts(SecondsFormat::Secs, true)
    };

    for (timestamp, remaining) in [
        (at(0, 5), 90.0),
        (at(5, 55), 89.0),
        (at(6, 5), 80.0),
        (at(7, 5), 79.0),
    ] {
        snapshots::insert(
            &test.db,
            &NewSnapshot {
                account_id: account.id.clone(),
                fetched_at: timestamp,
                status: STATUS_OK.to_string(),
                error_message: None,
                unit: "USD".to_string(),
                remaining: Some(remaining),
                limit_total: Some(100.0),
                used: Some(100.0 - remaining),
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

    let (status, _, body) = send(
        &test.app,
        request(
            Method::GET,
            &format!("/api/v1/accounts/{}/history?range=7d", account.id),
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let points = body["points"].as_array().expect("7d points");
    assert_eq!(points.len(), 4, "one point per UTC hour");
    let remaining: Vec<f64> = points
        .iter()
        .filter_map(|point| point["remaining"].as_f64())
        .collect();
    assert_eq!(remaining, vec![90.0, 89.0, 80.0, 79.0]);

    let (status, _, body) = send(
        &test.app,
        request(
            Method::GET,
            &format!("/api/v1/accounts/{}/history?range=30d", account.id),
        )
        .header("authorization", auth.as_str())
        .body(Body::empty())
        .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let points = body["points"].as_array().expect("30d points");
    assert_eq!(points.len(), 2, "one point per 6-hour bucket");
    let remaining: Vec<f64> = points
        .iter()
        .filter_map(|point| point["remaining"].as_f64())
        .collect();
    assert_eq!(remaining, vec![89.0, 79.0], "latest row per bucket wins");
}

#[tokio::test]
async fn refresh_all_returns_summary_and_is_throttled() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let (status, _, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/refresh")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["accounts"].as_array().map(Vec::len), Some(0));

    let (status, headers, body) = send(
        &test.app,
        request(Method::POST, "/api/v1/refresh")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "rate_limited");
    assert!(headers.get("retry-after").is_some());
}

#[tokio::test]
async fn unknown_accounts_and_bad_ranges_are_rejected() {
    let test = test_app().await;
    let auth = format!("Bearer {TEST_TOKEN}");

    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/accounts/missing/history")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        &test.app,
        request(Method::GET, "/api/v1/accounts/missing/history?range=90d")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, _) = send(
        &test.app,
        request(Method::PATCH, "/api/v1/accounts/missing")
            .header("authorization", auth.as_str())
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        &test.app,
        request(Method::DELETE, "/api/v1/accounts/missing")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = send(
        &test.app,
        request(Method::POST, "/api/v1/accounts/missing/refresh")
            .header("authorization", auth.as_str())
            .body(Body::empty())
            .expect("request"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
