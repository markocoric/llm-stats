//! OrbStack / `testcontainers` harness.
//!
//! Socket resolution is intentionally **not** hardcoded here. testcontainers
//! resolves the Docker daemon through standard environment variables
//! (`DOCKER_HOST`) and its documented socket fallbacks. On OrbStack/macOS the
//! recommended shell setup is:
//!
//! ```text
//! DOCKER_HOST="${DOCKER_HOST:-unix://$HOME/.orbstack/run/docker.sock}" cargo test --tests
//! ```
//!
//! Container tests are opt-in at runtime: they skip unless `DOCKER_HOST` or
//! `LLM_STATS_CONTAINER_TESTS` is set. Plain `cargo test` therefore stays
//! fully offline (the project's database is an embedded libSQL file, not a
//! containerised service).
//!
//! The mock upstream is a real HTTP dependency inside an ephemeral container:
//! a dynamic host port, an explicit readiness condition, and a unique
//! `test_<uuid>` path prefix per test so parallel cases cannot collide.

use std::time::Duration;

use testcontainers::core::{IntoContainerPort, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, GenericImage, ImageExt};
use tokio::sync::OnceCell;

/// Provider fixture served at `…/token-plan`; injected into the mock container
/// as an environment variable so the script needs no escaping of JSON.
pub const TOKEN_PLAN_FIXTURE: &str = include_str!("../fixtures/qwen_token_plan.json");
/// Console fixture served at `…/console` for the optional credit lookup call.
pub const CONSOLE_FIXTURE: &str = include_str!("../fixtures/qwen_console_token_plan.json");

/// The container prints this line once the mock script has started.
///
/// It gates only container start-up: the script prints the marker *before*
/// binding the listener, so callers must still probe the mapped host port
/// before sending the first real request.
const READY_MARKER: &str = "MOCK_READY";
/// Port the mock server binds *inside* the container; the host port is dynamic.
const CONTAINER_PORT: u16 = 8080;

static RESOLVED_DOCKER_HOST: OnceCell<Option<String>> = OnceCell::const_new();

/// Returns the Docker host that the test process was launched with, if any.
/// Cached so every test in the binary reports the same resolution.
pub async fn docker_host() -> Option<&'static str> {
    RESOLVED_DOCKER_HOST
        .get_or_init(|| async {
            std::env::var("DOCKER_HOST")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .await
        .as_deref()
}

/// Reports whether container tests were opted into via the environment.
///
/// The gate exists so plain `cargo test` stays fully offline on machines
/// without a container runtime.
pub fn container_tests_enabled() -> bool {
    std::env::var_os("DOCKER_HOST").is_some()
        || std::env::var_os("LLM_STATS_CONTAINER_TESTS").is_some()
}

/// Gate for container-backed tests. Returns `false` (and explains why) when no
/// Docker host was supplied, so `cargo test --tests` stays green offline.
pub fn require_orbstack() -> bool {
    if container_tests_enabled() {
        return true;
    }
    eprintln!(
        "skipping container test: set DOCKER_HOST (e.g. \
         unix://$HOME/.orbstack/run/docker.sock) or LLM_STATS_CONTAINER_TESTS=1"
    );
    false
}

/// Unique per-test path prefix for the shared mock upstream.
pub fn unique_prefix() -> String {
    format!("test_{}", uuid::Uuid::new_v4().simple())
}

// A single Python stdlib HTTP server, driven entirely from the command line:
// no Dockerfile, no bind mounts, no image build step. Fixtures are injected as
// environment variables so escaping JSON into the script is unnecessary.
const MOCK_SERVER_SCRIPT: &str = r#"
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

TOKEN = os.environ['TOKEN_PLAN_JSON'].encode()
CONSOLE = os.environ['CONSOLE_JSON'].encode()

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.endswith('/token-plan'):
            self.reply(200, TOKEN)
        elif self.path.endswith('/console'):
            self.reply(200, CONSOLE)
        elif self.path.endswith('/broken'):
            self.reply(500, b'upstream unavailable')
        else:
            self.reply(404, b'not found')

    def reply(self, status, body):
        self.send_response(status)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass

print('MOCK_READY', flush=True)
ThreadingHTTPServer(('0.0.0.0', 8080), Handler).serve_forever()
"#;

/// A started mock upstream. Keeping the `ContainerAsync` alive keeps the
/// container running; `Drop` removes it when the last test using it ends.
pub struct MockUpstream {
    /// Docker-assigned host port mapped to the container's internal port.
    pub host_port: u16,
    /// Base URL (`http://127.0.0.1:<host_port>`) of the mock upstream.
    pub base_url: String,
    _container: ContainerAsync<GenericImage>,
}

impl MockUpstream {
    pub fn url(&self, prefix: &str, resource: &str) -> String {
        format!("{}/{prefix}/{resource}", self.base_url)
    }
}

/// Starts one ephemeral container with a **dynamic** host port and waits for an
/// explicit readiness message before returning.
///
/// The dynamic port lets several test binaries run the mock in parallel
/// without fighting over a fixed host port.
///
/// # Panics
///
/// Panics if the container cannot start or its host port cannot be resolved —
/// both indicate an unavailable or misconfigured container runtime, which the
/// [`crate::common::containers::require_orbstack`] gate already checks for.
pub async fn start_mock_upstream() -> MockUpstream {
    // 120s covers the one-time pull of python:3.12-alpine on a cold cache;
    // subsequent runs start in well under a second.
    let request = GenericImage::new("python", "3.12-alpine")
        .with_exposed_port(CONTAINER_PORT.tcp())
        .with_wait_for(WaitFor::message_on_stdout(READY_MARKER))
        .with_env_var("TOKEN_PLAN_JSON", TOKEN_PLAN_FIXTURE)
        .with_env_var("CONSOLE_JSON", CONSOLE_FIXTURE)
        .with_cmd(["python3", "-c", MOCK_SERVER_SCRIPT])
        .with_startup_timeout(Duration::from_secs(120));

    let container = request
        .start()
        .await
        .expect("start OrbStack mock upstream container");
    let host_port = container
        .get_host_port_ipv4(CONTAINER_PORT)
        .await
        .expect("resolve dynamic host port for mock upstream");

    MockUpstream {
        host_port,
        base_url: format!("http://127.0.0.1:{host_port}"),
        _container: container,
    }
}

/// Writes an executable `bl` shim into a fresh temp directory.
///
/// The qwen adapter allowlists the executable file name `bl` and the
/// `usage token-plan ...` argument shape, so this is the only way to point the
/// production CLI adapter at the containerised upstream without changing any
/// application code. `curl` talks to the container over its dynamic host port.
///
/// # Panics
///
/// Panics if the temp directory cannot be created or the shim cannot be
/// written or made executable — filesystem failures, not test outcomes.
pub fn write_bl_shim(script: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("shim temp directory");
    let path = dir.path().join("bl");
    std::fs::write(&path, script).expect("write bl shim");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = std::fs::metadata(&path)
            .expect("shim metadata")
            .permissions();
        let mut executable = permissions;
        executable.set_mode(0o755);
        std::fs::set_permissions(&path, executable).expect("make bl shim executable");
    }
    (dir, path)
}

/// Builds the shim body. A leading banner line deliberately exercises the
/// adapter's tolerant stdout framing before the JSON payload.
pub fn bl_shim_script(base_url: &str, prefix: &str, usage_resource: &str) -> String {
    format!(
        "#!/bin/sh\n\
         echo 'fetching usage...'\n\
         case \"$1\" in\n\
           usage) exec curl -fsS '{base_url}/{prefix}/{usage_resource}' ;;\n\
           console) exec curl -fsS '{base_url}/{prefix}/console' ;;\n\
           *) echo 'unexpected invocation' >&2; exit 2 ;;\n\
         esac\n"
    )
}
