//! Shared application state passed to every handler and background task.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::auth::SessionSigner;
use crate::config::Config;
use crate::crypto::SecretCipher;
use crate::db::Database;
use crate::poller::Poller;

/// Maximum password-login attempts accepted within [`LOGIN_WINDOW_SECS`].
pub const LOGIN_MAX_ATTEMPTS: usize = 5;
/// Sliding window for the login throttle, in seconds.
pub const LOGIN_WINDOW_SECS: u64 = 60;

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
}

/// Global sliding-window throttle for password login attempts.
///
/// The deployment has a single admin principal, so one shared budget is
/// sufficient: it caps both online brute force and the CPU cost of Argon2id
/// verification. Excess attempts are rejected with `429` before any hashing.
pub struct LoginThrottle {
    attempts: Mutex<VecDeque<Instant>>,
}

impl LoginThrottle {
    pub fn new() -> Self {
        Self {
            attempts: Mutex::new(VecDeque::new()),
        }
    }

    /// Records one attempt and reports whether it fits the budget.
    pub fn allow(&self) -> bool {
        let now = Instant::now();
        let window = Duration::from_secs(LOGIN_WINDOW_SECS);
        let mut attempts = self.attempts.lock();
        while attempts
            .front()
            .is_some_and(|oldest| now.saturating_duration_since(*oldest) >= window)
        {
            attempts.pop_front();
        }
        if attempts.len() >= LOGIN_MAX_ATTEMPTS {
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
    fn login_throttle_caps_attempts() {
        let throttle = LoginThrottle::new();
        for _ in 0..LOGIN_MAX_ATTEMPTS {
            assert!(throttle.allow());
        }
        assert!(!throttle.allow());
        assert!(!throttle.allow());
    }
}
