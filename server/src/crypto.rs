//! AES-256-GCM envelope encryption for provider secrets stored in Turso.
//!
//! Stored format: `base64(nonce || ciphertext || tag)`, where the nonce is 12
//! random bytes generated per encryption. The associated data is empty, which
//! is acceptable because the ciphertext is bound to exactly one database
//! column and tampering is detected by the GCM tag.

use std::fmt;

use aes_gcm::aead::rand_core::RngCore;
use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use thiserror::Error;

/// AES-GCM nonce length in bytes.
pub const NONCE_LEN: usize = 12;
/// AES-GCM authentication tag length in bytes.
pub const TAG_LEN: usize = 16;

/// Cryptographic failures that are safe to log (no plaintext or key material).
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("invalid encryption key length")]
    InvalidKey,
    #[error("failed to encrypt secret")]
    Encrypt,
    #[error("failed to decrypt secret (wrong MASTER_KEY or corrupted data)")]
    Decrypt,
    #[error("stored secret is not valid base64")]
    Malformed,
    #[error("decrypted secret is not valid UTF-8")]
    NotUtf8,
}

/// Authenticated cipher used for provider API keys.
#[derive(Clone)]
pub struct SecretCipher {
    cipher: Aes256Gcm,
}

impl fmt::Debug for SecretCipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretCipher([REDACTED])")
    }
}

impl SecretCipher {
    pub fn new(key: &[u8; 32]) -> Result<Self, CryptoError> {
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| CryptoError::InvalidKey)?;
        Ok(Self { cipher })
    }

    /// Encrypts a provider secret into the database string representation.
    pub fn encrypt(&self, plaintext: &str) -> Result<String, CryptoError> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher
            .encrypt(&nonce, plaintext.as_bytes())
            .map_err(|_| CryptoError::Encrypt)?;

        let mut payload = Vec::with_capacity(NONCE_LEN.saturating_add(ciphertext.len()));
        payload.extend_from_slice(nonce.as_slice());
        payload.extend_from_slice(ciphertext.as_slice());
        Ok(STANDARD_NO_PAD.encode(payload))
    }

    /// Decrypts a database string produced by [`SecretCipher::encrypt`].
    pub fn decrypt(&self, encoded: &str) -> Result<String, CryptoError> {
        let payload = STANDARD_NO_PAD
            .decode(encoded.trim())
            .map_err(|_| CryptoError::Malformed)?;

        if payload.len() < NONCE_LEN.saturating_add(TAG_LEN) {
            return Err(CryptoError::Malformed);
        }

        let Some((nonce_bytes, ciphertext)) = payload.split_at_checked(NONCE_LEN) else {
            return Err(CryptoError::Malformed);
        };
        let nonce_array: [u8; NONCE_LEN] =
            nonce_bytes.try_into().map_err(|_| CryptoError::Malformed)?;
        let nonce = Nonce::from(nonce_array);

        let plaintext = self
            .cipher
            .decrypt(&nonce, ciphertext)
            .map_err(|_| CryptoError::Decrypt)?;
        String::from_utf8(plaintext).map_err(|_| CryptoError::NotUtf8)
    }
}

/// Generates a fresh 32-byte key suitable for `MASTER_KEY` / `SESSION_SECRET`.
pub fn random_key() -> [u8; 32] {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    key
}

/// Generates a URL-safe random token suitable for `CLIENT_API_TOKEN`.
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cipher() -> SecretCipher {
        SecretCipher::new(&[42u8; 32]).expect("test key is valid")
    }

    #[test]
    fn round_trips_secret() {
        let cipher = cipher();
        let secret = "sk-test-0123456789";
        let encrypted = cipher.encrypt(secret).expect("encryption must succeed");
        assert_ne!(encrypted, secret);
        let decrypted = cipher.decrypt(&encrypted).expect("decryption must succeed");
        assert_eq!(decrypted, secret);
    }

    #[test]
    fn uses_unique_nonces() {
        let cipher = cipher();
        let first = cipher.encrypt("same-secret").expect("encrypt");
        let second = cipher.encrypt("same-secret").expect("encrypt");
        assert_ne!(first, second);
    }

    #[test]
    fn rejects_tampered_ciphertext() {
        let cipher = cipher();
        let encrypted = cipher.encrypt("secret").expect("encrypt");
        let mut payload = STANDARD_NO_PAD
            .decode(&encrypted)
            .expect("valid base64 payload");
        if let Some(last) = payload.last_mut() {
            *last ^= 0x01;
        }
        let tampered = STANDARD_NO_PAD.encode(payload);
        assert_eq!(cipher.decrypt(&tampered), Err(CryptoError::Decrypt));
    }

    #[test]
    fn rejects_wrong_key() {
        let encrypted = cipher().encrypt("secret").expect("encrypt");
        let other = SecretCipher::new(&[7u8; 32]).expect("valid key");
        assert_eq!(other.decrypt(&encrypted), Err(CryptoError::Decrypt));
    }

    #[test]
    fn rejects_malformed_payloads() {
        let cipher = cipher();
        assert_eq!(cipher.decrypt("not base64!"), Err(CryptoError::Malformed));
        assert_eq!(cipher.decrypt("AAAA"), Err(CryptoError::Malformed));
    }

    #[test]
    fn random_values_are_unique() {
        assert_ne!(random_token(), random_token());
        assert_ne!(random_key(), random_key());
    }
}
