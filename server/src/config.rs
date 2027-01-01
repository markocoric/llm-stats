//! Environment configuration.
//!
//! Every value is validated once at startup so that a misconfigured process
//! fails fast instead of accepting traffic with a broken security posture.

use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;
use std::time::Duration;

use argon2::password_hash::PasswordHash;
use base64::engine::general_purpose::{
    STANDARD as BASE64_STANDARD, STANDARD_NO_PAD as BASE64_STANDARD_NO_PAD,
    URL_SAFE as BASE64_URL_SAFE, URL_SAFE_NO_PAD as BASE64_URL_SAFE_NO_PAD,
};
use base64::Engine as _;
use sha2::{Digest, Sha256};
use thiserror::Error;
use zeroize::Zeroizing;

/// Version advertised by `GET /api/v1/version`.
///
/// Clients require at least this version; bump it whenever the wire contract
/// changes in a way that removes compatibility fallbacks.
pub const SERVER_VERSION: &str = "1.3.0";

/// Errors raised while reading and validating the process environment.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("missing required environment variable {0}")]
    Missing(&'static str),
    #[error("invalid value for {key}: {message}")]
    Invalid { key: &'static str, message: String },
    #[error("MASTER_KEY must decode to exactly 32 bytes (base64 or 64-char hex)")]
    InvalidMasterKey,
    #[error("ADMIN_PASSWORD_HASH is not a valid Argon2 PHC string: {0}")]
    InvalidPasswordHash(String),
    #[error("ADMIN_PASSWORD_HASH must use Argon2id")]
    PasswordHashNotArgon2id,
    #[error("CLIENT_API_TOKEN must be at least 16 characters long")]
    WeakClientToken,
}

/// Validated runtime configuration.
///
/// The `Debug` implementation redacts every secret so the struct can be logged
/// safely during startup diagnostics.
pub struct Config {
    pub bind_addr: SocketAddr,
    pub turso_database_url: String,
    pub turso_auth_token: Option<Zeroizing<String>>,
    pub master_key: Zeroizing<[u8; 32]>,
    pub session_secret: Zeroizing<[u8; 32]>,
    pub client_api_token: Zeroizing<String>,
    pub admin_password_hash: Zeroizing<String>,
    pub cookie_secure: bool,
    pub session_ttl: Duration,
    pub poll_interval: Duration,
    pub refresh_throttle: Duration,
    pub http_connect_timeout: Duration,
    pub http_request_timeout: Duration,
    pub max_history_points: i64,
    pub snapshot_retention_days: i64,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("bind_addr", &self.bind_addr)
            .field("turso_database_url", &self.turso_database_url)
            .field(
                "turso_auth_token",
                &self.turso_auth_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("master_key", &"[REDACTED]")
            .field("session_secret", &"[REDACTED]")
            .field("client_api_token", &"[REDACTED]")
            .field("admin_password_hash", &"[REDACTED]")
            .field("cookie_secure", &self.cookie_secure)
            .field("session_ttl", &self.session_ttl)
            .field("poll_interval", &self.poll_interval)
            .field("refresh_throttle", &self.refresh_throttle)
            .field("http_connect_timeout", &self.http_connect_timeout)
            .field("http_request_timeout", &self.http_request_timeout)
            .field("max_history_points", &self.max_history_points)
            .field("snapshot_retention_days", &self.snapshot_retention_days)
            .finish()
    }
}

impl Config {
    /// Reads and validates configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        // Loopback by default: native deployments sit behind a reverse proxy.
        // Docker Compose explicitly overrides this to 0.0.0.0 inside the
        // private container network.
        let bind_addr_raw = optional("BIND_ADDR").unwrap_or_else(|| "127.0.0.1:8080".to_string());
        let bind_addr = SocketAddr::from_str(&bind_addr_raw).map_err(|e| ConfigError::Invalid {
            key: "BIND_ADDR",
            message: e.to_string(),
        })?;

        let turso_database_url = required("TURSO_DATABASE_URL")?;
        let turso_auth_token = optional("TURSO_AUTH_TOKEN").map(Zeroizing::new);

        let master_key_raw = required("MASTER_KEY")?;
        let master_key = Zeroizing::new(parse_master_key(&master_key_raw)?);

        let session_secret = match optional("SESSION_SECRET") {
            Some(raw) => Zeroizing::new(parse_master_key(&raw)?),
            None => Zeroizing::new(derive_session_secret(&master_key)),
        };

        let client_api_token = Zeroizing::new(required("CLIENT_API_TOKEN")?);
        if client_api_token.chars().count() < 16 {
            return Err(ConfigError::WeakClientToken);
        }

        let admin_password_hash = Zeroizing::new(required("ADMIN_PASSWORD_HASH")?);
        validate_password_hash(&admin_password_hash)?;

        let cookie_secure = optional("COOKIE_SECURE")
            .map(|raw| parse_bool(&raw))
            .transpose()?
            .unwrap_or(true);

        let poll_interval = Duration::from_secs(parse_u64("POLL_INTERVAL_SECS", 300, 10)?);
        let refresh_throttle = Duration::from_secs(parse_u64("REFRESH_THROTTLE_SECS", 15, 1)?);
        let http_connect_timeout =
            Duration::from_secs(parse_u64("HTTP_CONNECT_TIMEOUT_SECS", 5, 1)?);
        let http_request_timeout =
            Duration::from_secs(parse_u64("HTTP_REQUEST_TIMEOUT_SECS", 15, 1)?);
        // INVARIANT: compile-time constant (7 days in seconds); cannot overflow.
        let session_ttl = Duration::from_secs(parse_u64("SESSION_TTL_SECS", 7 * 24 * 60 * 60, 60)?);
        let max_history_points = parse_u64("MAX_HISTORY_POINTS", 5000, 1)?.min(50_000);
        let max_history_points =
            i64::try_from(max_history_points).map_err(|_| ConfigError::Invalid {
                key: "MAX_HISTORY_POINTS",
                message: "value does not fit in i64".to_string(),
            })?;

        let snapshot_retention_days = parse_u64("SNAPSHOT_RETENTION_DAYS", 90, 1)?.min(3650);
        let snapshot_retention_days =
            i64::try_from(snapshot_retention_days).map_err(|_| ConfigError::Invalid {
                key: "SNAPSHOT_RETENTION_DAYS",
                message: "value does not fit in i64".to_string(),
            })?;

        Ok(Self {
            bind_addr,
            turso_database_url,
            turso_auth_token,
            master_key,
            session_secret,
            client_api_token,
            admin_password_hash,
            cookie_secure,
            session_ttl,
            poll_interval,
            refresh_throttle,
            http_connect_timeout,
            http_request_timeout,
            max_history_points,
            snapshot_retention_days,
        })
    }

    /// True when `TURSO_DATABASE_URL` points at a local file rather than a
    /// remote libSQL/Turso endpoint.
    pub fn uses_local_database(&self) -> bool {
        !(self.turso_database_url.starts_with("libsql://")
            || self.turso_database_url.starts_with("https://")
            || self.turso_database_url.starts_with("http://"))
    }
}

/// Parses a 32-byte key supplied either as 64 hex characters or as base64
/// (standard or URL-safe, padding optional).
pub fn parse_master_key(raw: &str) -> Result<[u8; 32], ConfigError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ConfigError::InvalidMasterKey);
    }

    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut out = [0u8; 32];
        for (index, pair) in trimmed.as_bytes().chunks_exact(2).enumerate() {
            let pair = std::str::from_utf8(pair).map_err(|_| ConfigError::InvalidMasterKey)?;
            let byte = u8::from_str_radix(pair, 16).map_err(|_| ConfigError::InvalidMasterKey)?;
            match out.get_mut(index) {
                Some(slot) => *slot = byte,
                None => return Err(ConfigError::InvalidMasterKey),
            }
        }
        return Ok(out);
    }

    let decoded = BASE64_STANDARD
        .decode(trimmed)
        .or_else(|_| BASE64_STANDARD_NO_PAD.decode(trimmed))
        .or_else(|_| BASE64_URL_SAFE.decode(trimmed))
        .or_else(|_| BASE64_URL_SAFE_NO_PAD.decode(trimmed))
        .map_err(|_| ConfigError::InvalidMasterKey)?;
    decoded
        .as_slice()
        .try_into()
        .map_err(|_| ConfigError::InvalidMasterKey)
}

fn derive_session_secret(master_key: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"llm-stats-session-v1");
    hasher.update(master_key);
    hasher.finalize().into()
}

fn validate_password_hash(hash: &str) -> Result<(), ConfigError> {
    let parsed =
        PasswordHash::new(hash).map_err(|e| ConfigError::InvalidPasswordHash(e.to_string()))?;
    if parsed.algorithm.as_str() != "argon2id" {
        return Err(ConfigError::PasswordHashNotArgon2id);
    }
    Ok(())
}

fn required(key: &'static str) -> Result<String, ConfigError> {
    match std::env::var(key) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        Ok(_) => Err(ConfigError::Missing(key)),
        Err(std::env::VarError::NotPresent) => Err(ConfigError::Missing(key)),
        Err(std::env::VarError::NotUnicode(_)) => Err(ConfigError::Invalid {
            key,
            message: "value is not valid UTF-8".to_string(),
        }),
    }
}

fn optional(key: &str) -> Option<String> {
    match std::env::var(key) {
        Ok(value) if !value.trim().is_empty() => Some(value),
        _ => None,
    }
}

fn parse_bool(raw: &str) -> Result<bool, ConfigError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        other => Err(ConfigError::Invalid {
            key: "COOKIE_SECURE",
            message: format!("expected a boolean, got {other:?}"),
        }),
    }
}

fn parse_u64(key: &'static str, default: u64, minimum: u64) -> Result<u64, ConfigError> {
    let value = match optional(key) {
        Some(raw) => raw.parse::<u64>().map_err(|e| ConfigError::Invalid {
            key,
            message: e.to_string(),
        })?,
        None => default,
    };
    if value < minimum {
        return Err(ConfigError::Invalid {
            key,
            message: format!("must be >= {minimum}"),
        });
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD as B64;

    #[test]
    fn parses_hex_master_key() {
        let raw = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
        let key = parse_master_key(raw).expect("hex key should parse");
        assert_eq!(key.first(), Some(&0u8));
        assert_eq!(key.last(), Some(&0x1fu8));
    }

    #[test]
    fn parses_base64_master_key() {
        let raw = B64.encode([7u8; 32]);
        let key = parse_master_key(&raw).expect("base64 key should parse");
        assert_eq!(key, [7u8; 32]);
    }

    #[test]
    fn parses_generated_unpadded_url_safe_keys() {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        for _ in 0..32 {
            let raw = URL_SAFE_NO_PAD.encode(crate::crypto::random_key());
            assert!(parse_master_key(&raw).is_ok(), "failed for {raw}");
        }
    }

    #[test]
    fn rejects_wrong_length_key() {
        let raw = B64.encode([7u8; 16]);
        assert!(matches!(
            parse_master_key(&raw),
            Err(ConfigError::InvalidMasterKey)
        ));
    }

    #[test]
    fn derived_session_secret_is_deterministic_and_distinct() {
        let master = [1u8; 32];
        let other = [2u8; 32];
        let first = derive_session_secret(&master);
        let second = derive_session_secret(&master);
        let third = derive_session_secret(&other);
        assert_eq!(first, second);
        assert_ne!(first, third);
        assert_ne!(first, master);
    }

    #[test]
    fn rejects_non_argon2id_hash() {
        use argon2::password_hash::{rand_core::OsRng, PasswordHasher, SaltString};
        use argon2::{Algorithm, Argon2, Params, Version};

        let salt = SaltString::generate(&mut OsRng);
        let hasher = Argon2::new(Algorithm::Argon2i, Version::V0x13, Params::default());
        let hash = hasher
            .hash_password(b"password", &salt)
            .expect("argon2i hashing should succeed")
            .to_string();

        assert!(matches!(
            validate_password_hash(&hash),
            Err(ConfigError::PasswordHashNotArgon2id)
        ));
    }
}
