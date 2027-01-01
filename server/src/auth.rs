//! Authentication for the two client boundaries:
//! - Web dashboard: Argon2id password login + signed, HttpOnly session cookie.
//! - API clients: static bearer token compared in constant time.

use std::collections::HashSet;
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
use parking_lot::Mutex;
use sha2::Sha256;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::ApiError;
use crate::state::AppState;

/// Session cookie name.
pub const SESSION_COOKIE_NAME: &str = "llmstats_session";

/// Upper bound on individually revoked session ids. Revocations live in
/// memory only, so the set must not grow without limit: when it is full, the
/// global revocation epoch is bumped instead, invalidating every previously
/// issued cookie at once.
const MAX_REVOKED_SESSIONS: usize = 4096;

type HmacSha256 = Hmac<Sha256>;

/// Issues and verifies stateless session cookies
/// (`v1.<expires>.<epoch>.<id>.<hmac>`).
///
/// * The expiry and the per-process epoch are signed into the payload.
/// * `id` is a fresh random value per session, so a single session can be
///   revoked without disturbing any other logged-in client.
/// * The epoch is a global revocation counter: `revoke_all` bumps it,
///   instantly invalidating every previously issued cookie without any
///   server-side session storage.
pub struct SessionSigner {
    key: Zeroizing<[u8; 32]>,
    epoch: AtomicU64,
    revoked: Mutex<HashSet<String>>,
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
            revoked: Mutex::new(HashSet::new()),
        }
    }

    /// Builds a signed session value that expires after `ttl`.
    pub fn issue(&self, ttl: Duration) -> String {
        let now = Utc::now().timestamp();
        let ttl_secs = i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX);
        let expires = now.saturating_add(ttl_secs);
        let epoch = self.epoch.load(Ordering::Relaxed);
        let id = self.fresh_session_id();
        let payload = format!("v1.{expires}.{epoch}.{id}");
        let signature = self.sign(&payload);
        format!("{payload}.{signature}")
    }

    /// Verifies signature, revocation state and expiry, returning the
    /// session id of a valid cookie.
    pub fn verify<'a>(&self, raw: &'a str) -> Option<&'a str> {
        let mut parts = raw.split('.');
        let version = parts.next();
        let expires = parts.next();
        let epoch = parts.next();
        let id = parts.next();
        let signature = parts.next();
        let extra = parts.next();

        let (expires, epoch, id, signature) = match (version, expires, epoch, id, signature, extra)
        {
            (Some("v1"), Some(expires), Some(epoch), Some(id), Some(signature), None) => {
                (expires, epoch, id, signature)
            }
            _ => return None,
        };

        let expected = self.sign(&format!("v1.{expires}.{epoch}.{id}"));
        if !constant_time_eq(expected.as_bytes(), signature.as_bytes()) {
            return None;
        }
        let epoch_matches = epoch
            .parse::<u64>()
            .is_ok_and(|value| value == self.epoch.load(Ordering::Relaxed));
        if !epoch_matches {
            return None;
        }
        if self.revoked.lock().contains(id) {
            return None;
        }
        match expires.parse::<i64>() {
            Ok(expires_at) if expires_at > Utc::now().timestamp() => Some(id),
            _ => None,
        }
    }

    /// Revokes one session without touching any other logged-in client.
    pub fn revoke_session(&self, raw: &str) {
        if let Some(id) = self.verify(raw) {
            let mut revoked = self.revoked.lock();
            if revoked.len() >= MAX_REVOKED_SESSIONS {
                revoked.clear();
                self.epoch.fetch_add(1, Ordering::Relaxed);
                return;
            }
            revoked.insert(id.to_string());
        }
    }

    /// Invalidates every session issued so far.
    pub fn revoke_all(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
        self.revoked.lock().clear();
    }

    fn fresh_session_id(&self) -> String {
        // CSPRNG output via the existing crypto helper; a fresh value per
        // session is what makes selective revocation possible.
        crate::crypto::random_token()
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

/// Axum middleware requiring an administrator session cookie.
///
/// Unlike [`require_auth`], the static client API bearer token is not enough:
/// mutating administrative resources must come from a logged-in dashboard
/// session obtained with the admin password.
pub async fn require_admin_session(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    if session_authorized(&state, request.headers()) {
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
        .is_some_and(|cookie| state.sessions.verify(cookie.value()).is_some())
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
        assert!(signer.verify(&cookie).is_some());
        // Every session carries a unique id.
        let other = signer.issue(Duration::from_secs(60));
        assert_ne!(
            signer.verify(&cookie),
            signer.verify(&other),
            "session ids must be unique"
        );
    }

    #[test]
    fn rejects_expired_session() {
        let signer = SessionSigner::new(&[9u8; 32]);
        let cookie = signer.issue(Duration::ZERO);
        assert!(signer.verify(&cookie).is_none());
    }

    #[test]
    fn rejects_tampered_or_malformed_sessions() {
        let signer = SessionSigner::new(&[9u8; 32]);
        let cookie = signer.issue(Duration::from_secs(60));
        assert!(signer.verify("").is_none());
        assert!(signer.verify("v1").is_none());
        assert!(signer.verify("v1.123").is_none());
        assert!(signer.verify("v2.123.signature").is_none());
        assert!(signer.verify(&format!("{cookie}.extra")).is_none());

        let tampered = cookie
            .strip_suffix('A')
            .map(|prefix| format!("{prefix}B"))
            .unwrap_or_else(|| format!("{cookie}x"));
        assert!(signer.verify(&tampered).is_none());
    }

    #[test]
    fn rejects_session_signed_with_another_key() {
        let first = SessionSigner::new(&[1u8; 32]);
        let second = SessionSigner::new(&[2u8; 32]);
        let cookie = first.issue(Duration::from_secs(60));
        assert!(first.verify(&cookie).is_some());
        assert!(second.verify(&cookie).is_none());
    }

    #[test]
    fn revoke_session_invalidates_only_the_revoked_cookie() {
        let signer = SessionSigner::new(&[9u8; 32]);
        let logging_out = signer.issue(Duration::from_secs(60));
        let other_device = signer.issue(Duration::from_secs(60));

        signer.revoke_session(&logging_out);
        assert!(signer.verify(&logging_out).is_none());
        assert!(signer.verify(&other_device).is_some());
        // Revoking an already revoked or invalid cookie is a no-op.
        signer.revoke_session(&logging_out);
        signer.revoke_session("v1.123.0.bad.bad");
    }

    #[test]
    fn revoke_all_invalidates_existing_sessions() {
        let signer = SessionSigner::new(&[9u8; 32]);
        let cookie = signer.issue(Duration::from_secs(60));
        assert!(signer.verify(&cookie).is_some());

        signer.revoke_all();
        assert!(signer.verify(&cookie).is_none());

        let fresh = signer.issue(Duration::from_secs(60));
        assert!(signer.verify(&fresh).is_some());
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
