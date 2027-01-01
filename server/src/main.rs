//! Binary entrypoint: configuration, wiring, startup and graceful shutdown.

use std::sync::Arc;

use anyhow::{Context, Result};
use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
use argon2::Argon2;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use tokio_util::sync::CancellationToken;

use llm_stats_server::auth::SessionSigner;
use llm_stats_server::config::Config;
use llm_stats_server::crypto::{self, SecretCipher};
use llm_stats_server::db::Database;
use llm_stats_server::poller::Poller;
use llm_stats_server::pricing;
use llm_stats_server::routes;
use llm_stats_server::state::{self, AppState};

#[tokio::main]
async fn main() -> Result<()> {
    load_dotenv();

    if let Some(command) = std::env::args().nth(1) {
        return match command.as_str() {
            "hash-password" => hash_password_command(),
            "gen-secrets" => gen_secrets_command(),
            "--help" | "-h" => {
                print_usage();
                Ok(())
            }
            other => anyhow::bail!("unknown command {other:?}; try --help"),
        };
    }

    init_tracing();

    let config = Arc::new(Config::from_env().context("invalid configuration")?);
    tracing::info!(?config, "configuration loaded");

    let db = Database::connect(config.as_ref())
        .await
        .context("database initialization failed")?;

    let cipher = Arc::new(
        SecretCipher::new(&config.master_key).context("MASTER_KEY is not a valid AES-256 key")?,
    );
    let sessions = Arc::new(SessionSigner::new(&config.session_secret));
    let http = state::build_http_client(config.as_ref()).context("HTTP client build failed")?;

    let poller = Arc::new(Poller::new(
        db.clone(),
        cipher.clone(),
        config.clone(),
        http.clone(),
    ));

    let app = routes::build_router(AppState {
        config: config.clone(),
        db,
        cipher,
        sessions,
        http,
        poller: poller.clone(),
        login_throttle: Arc::new(state::LoginThrottle::new()),
        pricing_path: Arc::new(pricing::default_pricing_path()),
    });

    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .with_context(|| format!("failed to bind {}", config.bind_addr))?;
    tracing::info!(address = %config.bind_addr, "llm-stats-server listening");

    let cancel = CancellationToken::new();
    let poller_handle = tokio::spawn(poller.clone().run(cancel.clone()));

    let serve_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(cancel.clone()))
        .await;

    cancel.cancel();
    match poller_handle.await {
        Ok(()) => {}
        Err(error) => tracing::error!(%error, "poller task ended unexpectedly"),
    }
    poller.wait_background().await;

    tracing::info!("shutdown complete");
    serve_result.context("HTTP server error")?;
    Ok(())
}

fn load_dotenv() {
    // A missing `.env` is the normal production case (Docker injects env vars).
    match dotenvy::dotenv() {
        Ok(path) => eprintln!("loaded environment from {}", path.display()),
        Err(error) if error.not_found() => {}
        Err(error) => eprintln!("warning: could not load .env: {error}"),
    }
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("llm_stats_server=info,tower_http=warn"));

    if let Err(error) = tracing_subscriber::fmt().with_env_filter(filter).try_init() {
        eprintln!("warning: tracing was already initialized: {error}");
    }
}

fn hash_password_command() -> Result<()> {
    use std::io::Read;

    eprintln!("Enter the admin password (input is read from stdin):");
    let mut raw = String::new();
    std::io::stdin()
        .read_to_string(&mut raw)
        .context("failed to read password from stdin")?;
    let password = raw.trim_end_matches(['\r', '\n']);

    if password.is_empty() {
        anyhow::bail!("password must not be empty");
    }

    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|error| anyhow::anyhow!("hashing failed: {error}"))?;

    println!("{hash}");
    Ok(())
}

fn gen_secrets_command() -> Result<()> {
    let master_key = crypto::random_key();
    println!("# Store these in your secret manager; never commit them.");
    println!("MASTER_KEY={}", URL_SAFE_NO_PAD.encode(master_key));
    println!("CLIENT_API_TOKEN={}", crypto::random_token());
    println!("# Generate ADMIN_PASSWORD_HASH with:");
    println!("#   llm-stats-server hash-password");
    Ok(())
}

fn print_usage() {
    println!(
        "llm-stats-server {version}

USAGE:
    llm-stats-server                 Start the API server (reads env vars)
    llm-stats-server hash-password   Read a password from stdin and print its Argon2id hash
    llm-stats-server gen-secrets     Generate MASTER_KEY and CLIENT_API_TOKEN values

Required environment variables:
    TURSO_DATABASE_URL   libsql://... (Turso) or file:./dev.db (local)
    TURSO_AUTH_TOKEN     required for remote Turso databases
    MASTER_KEY           32 bytes, base64 or 64-char hex
    CLIENT_API_TOKEN     at least 16 characters
    ADMIN_PASSWORD_HASH  Argon2id PHC string (use hash-password)

Optional environment variables:
    BIND_ADDR (127.0.0.1:8080), COOKIE_SECURE (true), SESSION_SECRET,
    POLL_INTERVAL_SECS (300), REFRESH_THROTTLE_SECS (15),
    HTTP_CONNECT_TIMEOUT_SECS (5), HTTP_REQUEST_TIMEOUT_SECS (15),
    SESSION_TTL_SECS (604800), MAX_HISTORY_POINTS (5000),
    SNAPSHOT_RETENTION_DAYS (90), RUST_LOG

Remote Turso databases require a build with --features turso-remote.",
        version = llm_stats_server::VERSION
    );
}

async fn shutdown_signal(cancel: CancellationToken) {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "failed to listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    tracing::info!("shutdown signal received");
    cancel.cancel();
}
