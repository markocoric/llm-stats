//! Container-backed end-to-end test running on OrbStack.
//!
//! A real HTTP upstream runs inside an ephemeral container (dynamic host port,
//! a startup marker waited on by testcontainers, plus an explicit probe of the
//! mapped port before the first real call). The production QwenCloud CLI
//! adapter reaches it through a host-side `bl` shim, so the whole chain is
//! exercised unmodified:
//!
//! ```text
//! reqwest -> axum server -> poller -> qwen::fetch -> `bl` shim -> curl
//!         -> containerised mock upstream -> libSQL -> /api/v1/summary
//! ```
//!
//! This is the only suite that needs a container runtime (OrbStack on the
//! macOS dev box): it is the only place a real HTTP dependency, a real process
//! spawn and the real CLI adapter are exercised together.
//!
//! Opt-in: skips unless `DOCKER_HOST` (or `LLM_STATS_CONTAINER_TESTS`) is set,
//! so plain `cargo test` stays usable offline. Run it explicitly with:
//!
//! ```text
//! DOCKER_HOST="${DOCKER_HOST:-unix://$HOME/.orbstack/run/docker.sock}" \
//!   cargo test --test integration_containers
//! ```
//!
//! See `common/containers.rs` for the readiness and port-mapping details.

mod common;

use std::time::Duration;

use common::app::{read_json, TestServer, TEST_TOKEN};
use common::containers::{
    bl_shim_script, docker_host, require_orbstack, start_mock_upstream, unique_prefix,
    write_bl_shim,
};
use reqwest::StatusCode;
use serde_json::{json, Value};

/// Provider secret that must never appear in any API response or error text.
const SECRET: &str = "container-test-provider-secret";

/// Builds the qwen account `config_json` pointing at a `bl` shim executable.
fn account_config(command: &std::path::Path) -> Value {
    json!({
        "command": command.to_string_lossy().into_owned(),
        "args": ["usage", "token-plan", "--output", "json"],
        "timeout_secs": 10,
    })
}

/// Creates an account over HTTP and returns its id.
///
/// # Panics
///
/// Panics if the API does not answer `201 Created` or omits the account id.
async fn create_account(server: &TestServer, label: &str, config: &Value) -> String {
    let response = server
        .client
        .post(server.url("/api/v1/accounts"))
        .header("authorization", format!("Bearer {TEST_TOKEN}"))
        .json(&json!({
            "label": label,
            "provider": "qwen_token_plan",
            "secret": SECRET,
            "config_json": config,
            "warn_threshold": 1.0,
        }))
        .send()
        .await
        .expect("POST /api/v1/accounts");
    let (status, _, body) = read_json(response).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().expect("account id").to_string()
}

/// Drives the whole provider chain against the containerised mock and asserts
/// the parsed success snapshot, the clean failure snapshot, and that the
/// provider secret never reaches a response body.
#[tokio::test]
async fn orbstack_mock_provider_drives_end_to_end_refresh() {
    if !require_orbstack() {
        return;
    }
    if let Some(host) = docker_host().await {
        eprintln!("container test using DOCKER_HOST={host}");
    }

    let prefix = unique_prefix();
    let upstream = start_mock_upstream().await;

    // The qwen adapter allowlists the executable name `bl`, so each shim lives
    // in its own temp directory as a file named exactly `bl`.
    let (_ok_dir, ok_bl) =
        write_bl_shim(&bl_shim_script(&upstream.base_url, &prefix, "token-plan"));
    let (_broken_dir, broken_bl) =
        write_bl_shim(&bl_shim_script(&upstream.base_url, &prefix, "broken"));

    // A longer provider timeout: the shim performs real localhost HTTP calls.
    let server = TestServer::start(|config| {
        config.http_connect_timeout = Duration::from_secs(5);
        config.http_request_timeout = Duration::from_secs(15);
    })
    .await;

    // Readiness is not just a log line: the dynamic port must really answer.
    let probe = server
        .client
        .get(upstream.url(&prefix, "token-plan"))
        .send()
        .await
        .expect("probe containerised mock upstream");
    assert_eq!(probe.status(), StatusCode::OK);
    let raw: Value = probe.json().await.expect("mock upstream JSON");
    assert_eq!(raw["hasQuotaData"], true);
    assert_ne!(
        raw["per1MonthPercentage"].as_f64(),
        None,
        "mock upstream must serve the real fixture"
    );

    let ok_id = create_account(&server, "Qwen OK", &account_config(&ok_bl)).await;
    let broken_id = create_account(&server, "Qwen Broken", &account_config(&broken_bl)).await;

    // A single full refresh drives both accounts. Per-account refresh is
    // avoided because account creation also schedules a background refresh,
    // which would race on the per-account throttle.
    let response = server
        .client
        .post(server.url("/api/v1/refresh"))
        .header("authorization", format!("Bearer {TEST_TOKEN}"))
        .send()
        .await
        .expect("POST /api/v1/refresh");
    let (status, _, _) = read_json(response).await;
    assert_eq!(status, StatusCode::OK);

    let response = server
        .client
        .get(server.url("/api/v1/summary"))
        .header("authorization", format!("Bearer {TEST_TOKEN}"))
        .send()
        .await
        .expect("GET /api/v1/summary");
    let (status, _, summary) = read_json(response).await;
    assert_eq!(status, StatusCode::OK);

    // No provider secret may ever leave the server.
    let rendered = serde_json::to_string(&summary).expect("serialize summary");
    assert!(
        !rendered.contains(SECRET),
        "secret leaked into API response"
    );
    assert!(rendered.contains("Qwen OK"));
    assert!(rendered.contains("Qwen Broken"));

    let accounts = summary["accounts"].as_array().expect("accounts array");
    let ok = accounts
        .iter()
        .find(|account| account["id"] == ok_id)
        .expect("ok account view");
    let broken = accounts
        .iter()
        .find(|account| account["id"] == broken_id)
        .expect("broken account view");

    // Happy path: the CLI stdout (banner + JSON) is parsed through the real
    // adapter, normalized, persisted and projected back over the wire.
    assert_eq!(ok["latest"]["status"], "ok", "{ok}");
    assert_eq!(ok["latest"]["unit"], "PERCENT");
    assert_eq!(ok["latest"]["limit_total"], 100.0);
    let remaining = ok["latest"]["remaining"]
        .as_f64()
        .expect("remaining percent");
    assert!(
        (remaining - 63.244_458_597_185_804).abs() < 1e-9,
        "unexpected remaining {remaining}"
    );
    let used = ok["latest"]["used"].as_f64().expect("used percent");
    assert!(
        (used - 36.755_541_402_814_196).abs() < 1e-9,
        "unexpected used {used}"
    );
    assert_eq!(ok["latest"]["reset_at"], "2026-12-26T16:00:00Z");

    // The optional console credit lookup produced the extra TOKENS window.
    let windows = ok["latest"]["windows"].as_array().expect("quota windows");
    assert!(
        windows
            .iter()
            .any(|window| window["unit"] == "TOKENS" && window["limit_total"] == 200_000.0),
        "expected Monthly tokens window from the containerised console call: {windows:?}"
    );

    // Failure path: a 500 from the containerised upstream must become a clean
    // error snapshot, never a panic or a leaked credential.
    assert_eq!(broken["latest"]["status"], "error", "{broken}");
    assert!(broken["latest"]["error_message"].is_string(), "{broken}");
    assert!(
        !broken["latest"]["error_message"]
            .as_str()
            .unwrap_or_default()
            .contains(SECRET),
        "secret leaked into the error message"
    );
}
