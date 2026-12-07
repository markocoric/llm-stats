//! Authentication for the two client boundaries:
//! - Web dashboard: Argon2id password login + signed, HttpOnly session cookie.
//! - API clients: static bearer token compared in constant time.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use argon2::{Argon2, PasswordHash, PasswordVerifier};
use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::middleware::Next;
use axum::response::Response;
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use chrono::Utc;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::ApiError;
use crate::state::AppState;

/// Session cookie name.
pub const SESSION_COOKIE_NAME: &str = "llmstats_session";

type HmacSha256 = Hmac<Sha256>;

/// Issues and verifies stateless session cookies (`v1.<expires>.<epoch>.<hmac>`).
///
/// The epoch is a revocation counter: `revoke_all` bumps it, instantly
/// invalidating every previously issued cookie without any server-side
/// session storage.
pub struct SessionSigner {
    key: Zeroizing<[u8; 32]>,
    epoch: AtomicU64,
}

impl fmt::Debug for SessionSigner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionSigner([REDACTED])")
    }
}

impl SessionSigner {
    pub fn new(secret: &[u8; 32]) -> Self {
        Self {
            key: Zeroizing::new(*secret),
            epoch: AtomicU64::new(0),
        }
    }

    /// Builds a signed session value that expires after `ttl`.
    pub fn issue(&self, ttl: Duration) -> String {
        let now = Utc::now().timestamp();
        let ttl_secs = i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX);
        let expires = now.saturating_add(ttl_secs);
        let payload = format!("v1.{expires}.{}", self.epoch.load(Ordering::Relaxed));
        let signature = self.sign(&payload);
        format!("{payload}.{signature}")
    }

    /// Verifies signature, revocation epoch and expiry in constant time.
    pub fn verify(&self, raw: &str) -> bool {
        let mut parts = raw.split('.');
        let version = parts.next();
        let expires = parts.next();
        let epoch = parts.next();
        let signature = parts.next();
        let extra = parts.next();

        match (version, expires, epoch, signature, extra) {
            (Some("v1"), Some(expires), Some(epoch), Some(signature), None) => {
                let expected = self.sign(&format!("v1.{expires}.{epoch}"));
                if !constant_time_eq(expected.as_bytes(), signature.as_bytes()) {
                    return false;
                }
                let epoch_matches = epoch
                    .parse::<u64>()
                    .is_ok_and(|value| value == self.epoch.load(Ordering::Relaxed));
                if !epoch_matches {
                    return false;
                }
                match expires.parse::<i64>() {
                    Ok(expires_at) => expires_at > Utc::now().timestamp(),
                    Err(_) => false,
                }
            }
            _ => false,
        }
    }

    /// Invalidates every session issued so far (used by logout).
    pub fn revoke_all(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
    }

    fn sign(&self, payload: &str) -> String {
        let key: &[u8] = &*self.key;
        // HMAC accepts keys of any length, so this can never fail; the fallback
        // is an empty signature which fails verification.
        let mut mac = match HmacSha256::new_from_slice(key) {
            Ok(mac) => mac,
            Err(_) => return String::new(),
        };
        mac.update(payload.as_bytes());
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    }
}

/// Constant-time byte comparison that tolerates different lengths.
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.ct_eq(right).into()
}

/// Builds the session cookie. Max-Age is intentionally omitted; the signed
/// expiry is enforced server-side, so a stale cookie is always rejected.
pub fn session_cookie(value: String, secure: bool) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE_NAME, value))
        .http_only(true)
        .secure(secure)
        .same_site(SameSite::Strict)
        .path("/")
        .build()
}

/// Axum middleware enforcing either a bearer token or a session cookie.
pub async fn require_auth(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    if bearer_authorized(&state, request.headers()) || session_authorized(&state, request.headers())
    {
        Ok(next.run(request).await)
    } else {
        Err(ApiError::Unauthorized)
    }
}

fn bearer_authorized(state: &AppState, headers: &HeaderMap) -> bool {
    let Some(value) = headers.get(axum::http::header::AUTHORIZATION) else {
        return false;
    };
    let Ok(value) = value.to_str() else {
        return false;
    };
    let Some((scheme, token)) = value.split_once(' ') else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return false;
    }
    constant_time_eq(
        token.trim().as_bytes(),
        state.config.client_api_token.as_bytes(),
    )
}

fn session_authorized(state: &AppState, headers: &HeaderMap) -> bool {
    let jar = CookieJar::from_headers(headers);
    jar.get(SESSION_COOKIE_NAME)
        .map(|cookie| state.sessions.verify(cookie.value()))
        .unwrap_or(false)
}

/// Verifies an Argon2id password hash on a blocking thread so the async runtime
/// is never stalled by CPU-bound hashing.
pub async fn verify_admin_password(hash: &str, password: &str) -> Result<bool, ApiError> {
    let hash = Zeroizing::new(hash.to_string());
    let password = Zeroizing::new(password.to_string());

    let result = tokio::task::spawn_blocking(move || {
        let parsed = PasswordHash::new(hash.as_str()).map_err(|error| error.to_string())?;
        Ok::<bool, String>(
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok(),
        )
    })
    .await
    .map_err(|error| {
        ApiError::Internal(anyhow::anyhow!(
            "password verification task failed: {error}"
        ))
    })?;

    result.map_err(|error| {
        ApiError::Internal(anyhow::anyhow!("stored password hash is invalid: {error}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issues_and_verifies_session() {
        let signer = SessionSigner::new(&[9u8; 32]);
        let cookie = signer.issue(Duration::from_secs(60));
        assert!(signer.verify(&cookie));
    }

    #[test]
    fn rejects_expired_session() {
        let signer = SessionSigner::new(&[9u8; 32]);
        let cookie = signer.issue(Duration::ZERO);
        assert!(!signer.verify(&cookie));
    }

    #[test]
    fn rejects_tampered_or_malformed_sessions() {
        let signer = SessionSigner::new(&[9u8; 32]);
        let cookie = signer.issue(Duration::from_secs(60));
        assert!(!signer.verify(""));
        assert!(!signer.verify("v1"));
        assert!(!signer.verify("v1.123"));
        assert!(!signer.verify("v2.123.signature"));
        assert!(!signer.verify(&format!("{cookie}.extra")));

        let tampered = cookie
            .strip_suffix('A')
            .map(|prefix| format!("{prefix}B"))
            .unwrap_or_else(|| format!("{cookie}x"));
        assert!(!signer.verify(&tampered));
    }

    #[test]
    fn rejects_session_signed_with_another_key() {
        let first = SessionSigner::new(&[1u8; 32]);
        let second = SessionSigner::new(&[2u8; 32]);
        let cookie = first.issue(Duration::from_secs(60));
        assert!(first.verify(&cookie));
        assert!(!second.verify(&cookie));
    }

    #[test]
    fn revoke_all_invalidates_existing_sessions() {
        let signer = SessionSigner::new(&[9u8; 32]);
        let cookie = signer.issue(Duration::from_secs(60));
        assert!(signer.verify(&cookie));

        signer.revoke_all();
        assert!(!signer.verify(&cookie));

        let fresh = signer.issue(Duration::from_secs(60));
        assert!(signer.verify(&fresh));
    }

    #[test]
    fn constant_time_comparison_behaves_like_equality() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secret-longer"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn cookie_has_hardened_attributes() {
        let rendered = session_cookie("value".to_string(), true).to_string();
        assert!(rendered.contains("HttpOnly"));
        assert!(rendered.contains("Secure"));
        assert!(rendered.contains("SameSite=Strict"));
        assert!(rendered.contains("Path=/"));
    }
}
