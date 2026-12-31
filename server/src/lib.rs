//! `llm-stats-server` library crate.
//!
//! The binary in `main.rs` is a thin wrapper around these modules so that the
//! database, provider and routing layers can be exercised from integration
//! tests without spawning a server process.

pub mod alerts;
pub mod analytics;
pub mod auth;
pub mod budgets;
pub mod config;
pub mod crypto;
pub mod db;
pub mod error;
pub mod export;
pub mod model_breakdown;
pub mod poller;
pub mod pricing;
pub mod providers;
pub mod routes;
pub mod state;

/// Version string advertised by `/api/v1/health`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
