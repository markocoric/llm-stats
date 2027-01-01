//! Application harness shared by the functional tests.
//!
//! Two entry points are provided:
//! - [`crate::common::app::TestApp`] — the full axum `Router` driven in-process
//!   via `tower::ServiceExt::oneshot`. Fast, deterministic, ideal for the broad
//!   API contract matrix.
//! - [`crate::common::app::TestServer`] — the *real* HTTP server bound to
//!   `127.0.0.1:0` and driven by a real `reqwest` client over TCP. Used for
//!   end-to-end flows, concurrent client races and the container-backed
//!   provider test.
//!
//! Both are built by [`crate::common::app::build_app`], which wires the
//! production router against a fresh tempdir database, fixed test credentials
//! and a deterministic [`llm_stats_server::config::Config`].

use std::sync::Arc;
use std::time::Duration;

use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
use argon2::Argon2;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use llm_stats_server::auth::SessionSigner;
use llm_stats_server::config::Config;
use llm_stats_server::crypto::SecretCipher;
use llm_stats_server::db::Database;
use llm_stats_server::poller::Poller;
use llm_stats_server::routes;
use llm_stats_server::state::{self, AppState, LoginThrottle};
use serde_json::{json, Value};
use tower::ServiceExt;
use zeroize::Zeroizing;

/// Bearer token every harness app accepts as its `client_api_token`.
pub const TEST_TOKEN: &str = "test-client-token-0123456789";
/// Admin password the harness hashes with Argon2; login tests use it verbatim.
pub const TEST_PASSWORD: &str = "correct horse battery staple";

/// Wires up a complete application against a fresh, migrated local database.
/// `configure` can override any [`llm_stats_server::config::Config`] field
/// before the router is built.
///
/// # Panics
///
/// Panics if the tempdir or database cannot be created, the fixed test
/// password cannot be hashed, or any harness component (cipher, session signer,
/// HTTP client) fails to construct — all of which are programming errors in
/// the harness itself, not test outcomes.
pub async fn build_app(configure: impl FnOnce(&mut Config)) -> BuiltApp {
    let dir = tempfile::tempdir().expect("temporary directory");
    let db = Database::open_local(
        dir.path()
            .join(format!("test_{}.db", uuid::Uuid::new_v4().simple())),
    )
    .await
    .expect("open database");

    // Hash through the real Argon2 path so login tests exercise production
    // password verification instead of a stubbed comparison.
    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(TEST_PASSWORD.as_bytes(), &salt)
        .expect("hash test password")
        .to_string();

    // Deterministic harness defaults: port 0 lets the OS pick a free loopback
    // port (parallel test binaries never collide), cookies work over plain
    // HTTP, and the poll interval is far longer than any test so the
    // background poller never races assertions. `configure` overrides only
    // what a specific test needs (e.g. longer timeouts in the container test).
    let mut config = Config {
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
    };
    configure(&mut config);
    let config = Arc::new(config);

    let cipher = Arc::new(SecretCipher::new(&config.master_key).expect("cipher"));
    let sessions = Arc::new(SessionSigner::new(&config.session_secret));
    let http = state::build_http_client(&config).expect("http client");
    let poller = Arc::new(Poller::new(
        db.clone(),
        cipher.clone(),
        config.clone(),
        http.clone(),
    ));

    // Seed an isolated copy of pricing.json per test app so admin CRUD tests
    // can persist plans without touching the checked-in file or each other.
    let pricing_path = dir.path().join("pricing.json");
    std::fs::write(
        &pricing_path,
        llm_stats_server::pricing::EMBEDDED_PRICING_JSON,
    )
    .expect("seed pricing.json");

    let app = routes::build_router(AppState {
        config: config.clone(),
        db: db.clone(),
        cipher: cipher.clone(),
        sessions,
        http,
        poller: poller.clone(),
        login_throttle: Arc::new(LoginThrottle::new()),
        pricing_path: Arc::new(pricing_path),
    });

    BuiltApp {
        _dir: dir,
        db,
        cipher,
        poller,
        app,
    }
}

/// The assembled application plus the handles a test may need to set up state
/// or make assertions directly at the database/crypto layer.
pub struct BuiltApp {
    pub _dir: tempfile::TempDir,
    pub db: Database,
    pub cipher: Arc<SecretCipher>,
    pub poller: Arc<Poller>,
    pub app: Router,
}

// ---------------------------------------------------------------------------
// In-process router helpers
// ---------------------------------------------------------------------------

/// An in-process application: the production [`axum::Router`] plus direct
/// handles to its tempdir database, cipher and poller.
pub struct TestApp {
    pub _dir: tempfile::TempDir,
    pub app: Router,
    pub db: Database,
    pub cipher: Arc<SecretCipher>,
    pub poller: Arc<Poller>,
}

/// Builds an in-process application with the default harness configuration.
///
/// # Panics
///
/// Panics if the underlying [`crate::common::app::build_app`] fails.
pub async fn test_app() -> TestApp {
    let built = build_app(|_| {}).await;
    TestApp {
        _dir: built._dir,
        app: built.app,
        db: built.db,
        cipher: built.cipher,
        poller: built.poller,
    }
}

/// Starts an `http::request::Builder` for the given method and URI.
pub fn request(method: Method, uri: &str) -> axum::http::request::Builder {
    Request::builder().method(method).uri(uri)
}

/// Dispatches a request into the router and returns `(status, headers, JSON)`;
/// an empty body becomes [`serde_json::Value::Null`] so `204` responses work.
///
/// # Panics
///
/// Panics if the router errors, the body cannot be collected, or a non-empty
/// body is not valid JSON — a contract violation of the endpoint under test.
pub async fn send(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Value) {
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

/// Like [`crate::common::app::send`], but returns the body as lossy UTF-8 text
/// instead of parsed JSON — used for HTML and JavaScript dashboard assets.
///
/// # Panics
///
/// Panics if the router errors or the body cannot be collected.
pub async fn send_raw(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, String) {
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

/// POSTs `/api/v1/login` with the given password and returns status and
/// response headers (including `set-cookie` on success).
///
/// # Panics
///
/// Panics if the request cannot be built or dispatched.
pub async fn login(app: &Router, password: &str) -> (StatusCode, HeaderMap) {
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

// ---------------------------------------------------------------------------
// Real HTTP server over an ephemeral TCP port
// ---------------------------------------------------------------------------

/// A live axum server plus a real HTTP client. Dropping it shuts the server
/// down gracefully and aborts the serving task, so no port is left bound.
pub struct TestServer {
    pub base_url: String,
    pub client: reqwest::Client,
    pub db: Database,
    pub cipher: Arc<SecretCipher>,
    pub poller: Arc<Poller>,
    _dir: tempfile::TempDir,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    handle: Option<tokio::task::JoinHandle<()>>,
}

impl TestServer {
    /// Binds `127.0.0.1:0`, starts `axum::serve` and returns a real client.
    ///
    /// # Panics
    ///
    /// Panics if the ephemeral port cannot be bound or the serving task fails
    /// to spawn — both indicate a broken local environment, not a test case.
    pub async fn start(configure: impl FnOnce(&mut Config)) -> TestServer {
        let built = build_app(configure).await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral loopback port");
        let address = listener.local_addr().expect("bound local address");

        let (shutdown, stopped) = tokio::sync::oneshot::channel::<()>();
        let app = built.app;
        let handle = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .await
                .expect("axum server");
        });

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("test HTTP client");

        TestServer {
            base_url: format!("http://{address}"),
            client,
            db: built.db,
            cipher: built.cipher,
            poller: built.poller,
            _dir: built._dir,
            shutdown: Some(shutdown),
            handle: Some(handle),
        }
    }

    /// Starts the server with the default harness configuration.
    pub async fn start_default() -> TestServer {
        Self::start(|_| {}).await
    }

    /// Builds the absolute URL for `path` on this server's ephemeral port.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

/// Reads a `reqwest::Response` into `(status, headers, JSON)`, tolerating an
/// empty body (e.g. `204 No Content`).
///
/// # Panics
///
/// Panics if the body cannot be read or a non-empty body is not valid JSON.
pub async fn read_json(response: reqwest::Response) -> (StatusCode, HeaderMap, Value) {
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.bytes().await.expect("response body");
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("JSON body")
    };
    (status, headers, json)
}
