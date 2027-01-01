//! Shared application state passed to every handler and background task.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::auth::SessionSigner;
use crate::config::Config;
use crate::crypto::SecretCipher;
use crate::db::Database;
use crate::poller::Poller;

/// Maximum failed password-login attempts accepted per source within
/// [`LOGIN_WINDOW_SECS`].
pub const LOGIN_MAX_ATTEMPTS_PER_SOURCE: usize = 5;
/// Sliding-window cap on all Argon2id verifications within
/// [`LOGIN_WINDOW_SECS`], so spoofed sources cannot buy unlimited CPU.
pub const LOGIN_MAX_ATTEMPTS_GLOBAL: usize = 20;
/// Sliding window for the login throttle, in seconds.
pub const LOGIN_WINDOW_SECS: u64 = 60;
/// Upper bound on tracked sources; excess entries are dropped wholesale so a
/// flood of fake source keys cannot grow memory without limit.
const MAX_TRACKED_SOURCES: usize = 1024;

/// Cheap-to-clone handle to all long-lived server resources.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: Database,
    pub cipher: Arc<SecretCipher>,
    pub sessions: Arc<SessionSigner>,
    pub http: reqwest::Client,
    pub poller: Arc<Poller>,
    pub login_throttle: Arc<LoginThrottle>,
    pub pricing_path: Arc<PathBuf>,
}

/// Sliding-window login throttle: a per-source budget blocks online brute
/// force while a larger shared budget caps the total CPU cost of Argon2id
/// verification. Failed attempts are recorded before hashing; a successful
/// login clears the source's window so an attacker's noise cannot lock out
/// the legitimate administrator.
pub struct LoginThrottle {
    per_source: Mutex<HashMap<String, VecDeque<Instant>>>,
    global: Mutex<VecDeque<Instant>>,
}

impl LoginThrottle {
    pub fn new() -> Self {
        Self {
            per_source: Mutex::new(HashMap::new()),
            global: Mutex::new(VecDeque::new()),
        }
    }

    /// Records one attempt for `source` and reports whether it fits both the
    /// per-source and the global budget.
    pub fn allow(&self, source: &str) -> bool {
        let now = Instant::now();
        let window = Duration::from_secs(LOGIN_WINDOW_SECS);
        if !self.record_global(now, window) {
            return false;
        }
        self.record_source(now, window, source)
    }

    /// Clears the recorded attempts for `source` after a successful login.
    pub fn clear(&self, source: &str) {
        self.per_source.lock().remove(source);
    }

    fn record_global(&self, now: Instant, window: Duration) -> bool {
        let mut attempts = self.global.lock();
        while attempts
            .front()
            .is_some_and(|oldest| now.saturating_duration_since(*oldest) >= window)
        {
            attempts.pop_front();
        }
        if attempts.len() >= LOGIN_MAX_ATTEMPTS_GLOBAL {
            return false;
        }
        attempts.push_back(now);
        true
    }

    fn record_source(&self, now: Instant, window: Duration, source: &str) -> bool {
        let mut sources = self.per_source.lock();
        if sources.len() >= MAX_TRACKED_SOURCES && !sources.contains_key(source) {
            sources.clear();
        }
        let attempts = sources.entry(source.to_string()).or_default();
        while attempts
            .front()
            .is_some_and(|oldest| now.saturating_duration_since(*oldest) >= window)
        {
            attempts.pop_front();
        }
        if attempts.len() >= LOGIN_MAX_ATTEMPTS_PER_SOURCE {
            return false;
        }
        attempts.push_back(now);
        true
    }
}

impl Default for LoginThrottle {
    fn default() -> Self {
        Self::new()
    }
}

/// Extracts the throttling key for a login request.
///
/// The server listens on loopback (or inside a private container network), so
/// the last `X-Forwarded-For` entry — appended by the reverse proxy that is
/// closest to the server — is the address to hold accountable. Client-supplied
/// values earlier in the list are ignored, and requests that arrive without
/// the header (direct local access) share a single budget.
pub fn login_source_key(headers: &axum::http::HeaderMap) -> String {
    headers
        .get(axum::http::HeaderName::from_static("x-forwarded-for"))
        .and_then(|value| value.to_str().ok())
        .and_then(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .rfind(|_| true)
        })
        .unwrap_or("local")
        .to_string()
}

/// Builds the shared HTTP client with strict, explicit timeouts.
pub fn build_http_client(config: &Config) -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .user_agent(format!("llm-stats-server/{}", crate::VERSION))
        .connect_timeout(config.http_connect_timeout)
        .timeout(config.http_request_timeout)
        .pool_max_idle_per_host(4)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_throttle_caps_attempts_per_source() {
        let throttle = LoginThrottle::new();
        for _ in 0..LOGIN_MAX_ATTEMPTS_PER_SOURCE {
            assert!(throttle.allow("a"));
        }
        assert!(!throttle.allow("a"));
        // A second source still has its own budget.
        assert!(throttle.allow("b"));
    }

    #[test]
    fn successful_login_clears_the_source_window() {
        let throttle = LoginThrottle::new();
        for _ in 0..LOGIN_MAX_ATTEMPTS_PER_SOURCE {
            assert!(throttle.allow("attacker"));
        }
        assert!(!throttle.allow("attacker"));
        // The legitimate source is unaffected while the attacker's window
        // is full, and clearing a source frees its whole budget.
        assert!(throttle.allow("admin"));
        throttle.clear("admin");
        assert!(throttle.allow("admin"));
    }

    #[test]
    fn global_budget_caps_argon2_cost_across_sources() {
        let throttle = LoginThrottle::new();
        let mut allowed = 0;
        for index in 0..(LOGIN_MAX_ATTEMPTS_GLOBAL + 3) {
            if throttle.allow(&format!("source-{index}")) {
                allowed += 1;
            }
        }
        assert_eq!(allowed, LOGIN_MAX_ATTEMPTS_GLOBAL);
    }

    #[test]
    fn login_source_key_uses_the_last_forwarded_value() {
        use axum::http::HeaderMap;

        let mut headers = HeaderMap::new();
        assert_eq!(login_source_key(&headers), "local");

        headers.insert(
            "x-forwarded-for",
            "1.2.3.4, 5.6.7.8".parse().expect("valid header value"),
        );
        assert_eq!(login_source_key(&headers), "5.6.7.8");

        headers.insert("x-forwarded-for", "".parse().expect("empty value"));
        assert_eq!(login_source_key(&headers), "local");
    }
}
