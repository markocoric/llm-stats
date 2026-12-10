//! Functional (end-to-end) tests over a real TCP listener.
//!
//! Unlike `functional_api.rs` (in-process `Router::oneshot`), every request
//! here travels over the wire: `axum::serve` binds `127.0.0.1:0`, and a real
//! `reqwest::Client` talks to the dynamically assigned port. This is where the
//! transport-level behaviour is locked: security headers on the health
//! endpoint, the hardened session cookie, idempotent deletes, structured error
//! JSON, and concurrent client races against the account cap and the refresh
//! throttle.
//!
//! Concurrent cases use `tokio::task::JoinSet` and assert only the **final**
//! state — never the interleaving of requests, which is not deterministic over
//! TCP.
//!
//! Run it with `cargo test --test functional_wire` (also part of plain
//! `cargo test`): loopback only, no Docker, no external network.

mod common;

use common::app::{read_json, TestServer, TEST_PASSWORD, TEST_TOKEN};
use llm_stats_server::db::accounts::MAX_ACCOUNTS;
use reqwest::StatusCode;
use serde_json::{json, Value};
use tokio::task::JoinSet;

/// Builds the `Authorization` header value used by every authenticated wire
/// call.
fn bearer() -> String {
    format!("Bearer {TEST_TOKEN}")
}

/// Creates an account whose provider config is invalid on purpose: the
/// background refresh then fails fast without spawning processes or touching
/// the network, keeping the test deterministic.
fn new_account_body(label: &str) -> Value {
    json!({
        "label": label,
        "provider": "qwen_token_plan",
        "secret": "placeholder-secret",
        "config_json": { "command": "definitely-not-bl" },
    })
}

/// POSTs an account creation body and returns the status with the parsed JSON
/// response.
///
/// # Panics
///
/// Panics if the request cannot be sent or the response body is not JSON.
async fn post_account(server: &TestServer, body: &Value) -> (StatusCode, Value) {
    let response = server
        .client
        .post(server.url("/api/v1/accounts"))
        .header("authorization", bearer())
        .json(body)
        .send()
        .await
        .expect("POST /api/v1/accounts");
    let (status, _, body) = read_json(response).await;
    (status, body)
}

/// Fetches the summary endpoint and returns the status with the parsed JSON
/// response.
///
/// # Panics
///
/// Panics if the request cannot be sent or the response body is not JSON.
async fn get_summary(server: &TestServer) -> (StatusCode, Value) {
    let response = server
        .client
        .get(server.url("/api/v1/summary"))
        .header("authorization", bearer())
        .send()
        .await
        .expect("GET /api/v1/summary");
    let (status, _, body) = read_json(response).await;
    (status, body)
}

/// Checks the public health endpoint still carries the hardened security
/// headers over the wire.
#[tokio::test]
async fn wire_health_is_public_and_hardened() {
    let server = TestServer::start_default().await;

    let response = server
        .client
        .get(server.url("/api/v1/health"))
        .send()
        .await
        .expect("GET /api/v1/health");
    let (status, headers, body) = read_json(response).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert!(headers.get("content-security-policy").is_some());
    assert_eq!(
        headers
            .get("x-content-type-options")
            .and_then(|value| value.to_str().ok()),
        Some("nosniff")
    );
}

/// Walks create → read → update → history → delete over TCP and verifies a
/// second delete answers a clean `404`.
#[tokio::test]
async fn wire_full_account_lifecycle_and_idempotent_delete() {
    let server = TestServer::start_default().await;

    let (status, created) = post_account(&server, &new_account_body("Wire Account")).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().expect("account id").to_string();
    assert!(created.get("secret").is_none());
    assert!(created.get("encrypted_secret").is_none());

    let (status, summary) = get_summary(&server).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(summary["accounts"].as_array().map(Vec::len), Some(1));
    assert_eq!(summary["accounts"][0]["label"], "Wire Account");

    let response = server
        .client
        .patch(server.url(&format!("/api/v1/accounts/{id}")))
        .header("authorization", bearer())
        .json(&json!({ "label": "Renamed", "enabled": false, "warn_threshold": 5.0 }))
        .send()
        .await
        .expect("PATCH /api/v1/accounts/{id}");
    let (status, _, updated) = read_json(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["label"], "Renamed");
    assert_eq!(updated["enabled"], false);
    assert_eq!(updated["warn_threshold"], 5.0);

    let response = server
        .client
        .get(server.url(&format!("/api/v1/accounts/{id}/history?range=24h")))
        .header("authorization", bearer())
        .send()
        .await
        .expect("GET history");
    let (status, _, history) = read_json(response).await;
    assert_eq!(status, StatusCode::OK);
    assert!(history["points"].is_array(), "{history}");
    assert_eq!(history["account_id"], id);

    let response = server
        .client
        .delete(server.url(&format!("/api/v1/accounts/{id}")))
        .header("authorization", bearer())
        .send()
        .await
        .expect("DELETE account");
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Deleting twice is idempotent: the second call is a clean 404, not a 500.
    let response = server
        .client
        .delete(server.url(&format!("/api/v1/accounts/{id}")))
        .header("authorization", bearer())
        .send()
        .await
        .expect("DELETE account again");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let (status, summary) = get_summary(&server).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(summary["accounts"].as_array().map(Vec::len), Some(0));
}

/// Exercises the cookie session lifecycle over TCP (login, authorized read,
/// logout, revoked cookie) and asserts wrong/missing credentials are rejected.
#[tokio::test]
async fn wire_login_cookie_flow_and_bearer_rejection() {
    let server = TestServer::start_default().await;

    let wrong = server
        .client
        .post(server.url("/api/v1/login"))
        .json(&json!({ "password": "wrong-password" }))
        .send()
        .await
        .expect("POST login with wrong password");
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    let ok = server
        .client
        .post(server.url("/api/v1/login"))
        .json(&json!({ "password": TEST_PASSWORD }))
        .send()
        .await
        .expect("POST login");
    assert_eq!(ok.status(), StatusCode::OK);
    let set_cookie = ok
        .headers()
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .expect("set-cookie header")
        .to_string();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Strict"));
    let cookie_pair = set_cookie
        .split(';')
        .next()
        .expect("cookie pair")
        .to_string();

    let response = server
        .client
        .get(server.url("/api/v1/summary"))
        .header("cookie", &cookie_pair)
        .send()
        .await
        .expect("GET summary with session cookie");
    assert_eq!(response.status(), StatusCode::OK);

    let logout = server
        .client
        .post(server.url("/api/v1/logout"))
        .header("cookie", &cookie_pair)
        .send()
        .await
        .expect("POST logout");
    assert_eq!(logout.status(), StatusCode::OK);

    let revoked = server
        .client
        .get(server.url("/api/v1/summary"))
        .header("cookie", &cookie_pair)
        .send()
        .await
        .expect("GET summary with revoked cookie");
    assert_eq!(revoked.status(), StatusCode::UNAUTHORIZED);

    let bad_token = server
        .client
        .get(server.url("/api/v1/summary"))
        .header("authorization", "Bearer wrong-token-000000000000000")
        .send()
        .await
        .expect("GET summary with wrong bearer token");
    assert_eq!(bad_token.status(), StatusCode::UNAUTHORIZED);

    let no_auth = server
        .client
        .get(server.url("/api/v1/summary"))
        .send()
        .await
        .expect("GET summary without credentials");
    assert_eq!(no_auth.status(), StatusCode::UNAUTHORIZED);
}

/// Races more creations than the cap allows and asserts exactly
/// `MAX_ACCOUNTS` succeed, the rest conflict, and the final count equals the
/// cap.
#[tokio::test]
async fn wire_concurrent_account_creation_respects_cap() {
    let server = TestServer::start_default().await;
    let attempts = MAX_ACCOUNTS as usize + 16;
    let mut tasks = JoinSet::new();

    for index in 0..attempts {
        let client = server.client.clone();
        let url = server.url("/api/v1/accounts");
        let auth = bearer();
        let body = new_account_body(&format!("race-{index}"));
        tasks.spawn(async move {
            client
                .post(url)
                .header("authorization", auth)
                .json(&body)
                .send()
                .await
                .expect("concurrent POST /api/v1/accounts")
                .status()
        });
    }

    let mut created = 0usize;
    let mut conflicts = 0usize;
    while let Some(result) = tasks.join_next().await {
        match result.expect("create task panicked") {
            StatusCode::CREATED => created += 1,
            StatusCode::CONFLICT => conflicts += 1,
            other => panic!("unexpected status {other}"),
        }
    }

    assert_eq!(
        created, MAX_ACCOUNTS as usize,
        "cap must be honoured exactly"
    );
    assert_eq!(conflicts, attempts - MAX_ACCOUNTS as usize);

    // Assert the final state, not the interleaving of the requests.
    let response = server
        .client
        .get(server.url("/api/v1/accounts"))
        .header("authorization", bearer())
        .send()
        .await
        .expect("GET /api/v1/accounts after race");
    let (status, _, body) = read_json(response).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["accounts"].as_array().map(Vec::len),
        Some(MAX_ACCOUNTS as usize),
        "final account count must equal the cap"
    );
}

/// Races twelve refresh calls and asserts only one proceeds while the rest
/// are throttled with `429` and `Retry-After`.
#[tokio::test]
async fn wire_concurrent_full_refresh_is_rate_limited() {
    let server = TestServer::start_default().await;
    let (status, created) = post_account(&server, &new_account_body("Refresh Target")).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");

    let mut tasks = JoinSet::new();
    for _ in 0..12 {
        let client = server.client.clone();
        let url = server.url("/api/v1/refresh");
        let auth = bearer();
        tasks.spawn(async move {
            client
                .post(url)
                .header("authorization", auth)
                .send()
                .await
                .expect("concurrent POST /api/v1/refresh")
        });
    }

    let mut refreshed = 0usize;
    let mut throttled = 0usize;
    while let Some(result) = tasks.join_next().await {
        let response = result.expect("refresh task panicked");
        match response.status() {
            StatusCode::OK => refreshed += 1,
            StatusCode::TOO_MANY_REQUESTS => {
                assert!(
                    response.headers().get("retry-after").is_some(),
                    "429 must advertise Retry-After"
                );
                throttled += 1;
            }
            other => panic!("unexpected refresh status {other}"),
        }
    }

    assert_eq!(refreshed, 1, "only one concurrent full refresh may proceed");
    assert_eq!(throttled, 11);
}

/// Checks malformed JSON, validation failures, unknown accounts and bad
/// ranges all answer with the documented status and a structured error code.
#[tokio::test]
async fn wire_error_paths_return_structured_json() {
    let server = TestServer::start_default().await;

    // Malformed JSON body is rejected before any state change.
    let malformed = server
        .client
        .post(server.url("/api/v1/accounts"))
        .header("authorization", bearer())
        .header("content-type", "application/json")
        .body("{ not json")
        .send()
        .await
        .expect("POST malformed JSON");
    assert!(malformed.status().is_client_error());

    // Validation failure is a structured 400 with a stable error code.
    let response = server
        .client
        .post(server.url("/api/v1/accounts"))
        .header("authorization", bearer())
        .json(&json!({ "label": "   ", "provider": "ollama", "secret": "s" }))
        .send()
        .await
        .expect("POST invalid account");
    let (status, _, body) = read_json(response).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["code"].is_string(), "{body}");

    // Unknown account and unsupported history range.
    let missing = server
        .client
        .get(server.url("/api/v1/accounts/missing/history"))
        .header("authorization", bearer())
        .send()
        .await
        .expect("GET history for unknown account");
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let bad_range = server
        .client
        .get(server.url("/api/v1/accounts/missing/history?range=90d"))
        .header("authorization", bearer())
        .send()
        .await
        .expect("GET history with bad range");
    assert_eq!(bad_range.status(), StatusCode::BAD_REQUEST);
}
