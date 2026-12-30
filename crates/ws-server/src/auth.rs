//! Password hashing (Argon2id; `pbkdf2$...` verification) and auth state.

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use base64::Engine as _;
use dashmap::DashMap;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use ws_core::{Result, WsError};

type HmacSha256 = Hmac<Sha256>;

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// Hash a new password with Argon2id (PHC string format).
pub fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| WsError::Crypto(format!("password hash failed: {e}")))
}

/// PBKDF2-HMAC-SHA256 (RFC 8018) for verifying `web_users` hashes.
pub fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32, dk_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(dk_len);
    let mut block_index: u32 = 1;
    while out.len() < dk_len {
        let mut mac = HmacSha256::new_from_slice(password).expect("hmac accepts any key length");
        mac.update(salt);
        mac.update(&block_index.to_be_bytes());
        let mut u = mac.finalize().into_bytes();
        let mut t = u;
        for _ in 1..iterations {
            let mut mac = HmacSha256::new_from_slice(password).expect("hmac key");
            mac.update(&u);
            u = mac.finalize().into_bytes();
            for (a, b) in t.iter_mut().zip(u.iter()) {
                *a ^= b;
            }
        }
        out.extend_from_slice(&t);
        block_index += 1;
    }
    out.truncate(dk_len);
    out
}

/// Verify a password against an Argon2 PHC string or a `pbkdf2$iter$salt_b64$hash_b64` hash.
pub fn verify_password(password: &str, stored_hash: &str) -> bool {
    if stored_hash.starts_with("$argon2") {
        return PasswordHash::new(stored_hash)
            .map(|parsed| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &parsed)
                    .is_ok()
            })
            .unwrap_or(false);
    }
    if let Some(rest) = stored_hash.strip_prefix("pbkdf2$") {
        let mut parts = rest.split('$');
        let (Some(iter_s), Some(salt_b64), Some(hash_b64)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        let Ok(iterations) = iter_s.trim().parse::<u32>() else {
            return false;
        };
        let (Ok(salt), Ok(expected)) = (b64().decode(salt_b64), b64().decode(hash_b64)) else {
            return false;
        };
        if iterations == 0 || expected.is_empty() {
            return false;
        }
        let got = pbkdf2_hmac_sha256(password.as_bytes(), &salt, iterations, expected.len());
        // constant-time compare
        if got.len() != expected.len() {
            return false;
        }
        got.iter()
            .zip(expected.iter())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
    } else {
        false
    }
}

#[derive(Debug, Clone)]
pub struct TokenInfo {
    pub username: String,
    pub role: String,
}

/// In-memory bearer token store for logged-in web users.
#[derive(Default)]
pub struct AuthState {
    tokens: DashMap<String, TokenInfo>,
    /// When true, `/api/*` requires a valid token (session or static `api_token`).
    pub require_auth: bool,
    /// Optional static bearer token (e.g. for automation).
    pub api_token: Option<String>,
}

impl AuthState {
    pub fn new(require_auth: bool, api_token: Option<String>) -> Self {
        Self {
            tokens: DashMap::new(),
            require_auth,
            api_token,
        }
    }

    pub fn issue_token(&self, username: &str, role: &str) -> String {
        let token = uuid::Uuid::new_v4().to_string();
        self.tokens.insert(
            token.clone(),
            TokenInfo {
                username: username.to_string(),
                role: role.to_string(),
            },
        );
        token
    }

    pub fn revoke_token(&self, token: &str) -> bool {
        self.tokens.remove(token).is_some()
    }

    pub fn lookup(&self, token: &str) -> Option<TokenInfo> {
        if let Some(api) = &self.api_token {
            if !api.is_empty() && constant_time_eq(api.as_bytes(), token.as_bytes()) {
                return Some(TokenInfo {
                    username: "api".to_string(),
                    role: "admin".to_string(),
                });
            }
        }
        self.tokens.get(token).map(|e| e.value().clone())
    }

    pub fn token_count(&self) -> usize {
        self.tokens.len()
    }
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter()
        .zip(b.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

pub fn extract_bearer(headers: &axum::http::HeaderMap) -> Option<String> {
    if let Some(v) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        let v = v.trim();
        if let Some(t) = v
            .strip_prefix("Bearer ")
            .or_else(|| v.strip_prefix("bearer "))
            .or_else(|| v.strip_prefix("BEARER "))
        {
            let t = t.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    if let Some(v) = headers.get("x-api-token").and_then(|v| v.to_str().ok()) {
        let t = v.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argon2_hash_and_verify() {
        let h = hash_password("s3cret").unwrap();
        assert!(h.starts_with("$argon2"));
        assert!(verify_password("s3cret", &h));
        assert!(!verify_password("wrong", &h));
    }

    #[test]
    fn pbkdf2_verify_known_vector_and_format() {
        // RFC 6070-style vector with SHA-256 (iterations=1, salt="salt", pw="password").
        let dk = pbkdf2_hmac_sha256(b"password", b"salt", 1, 32);
        assert_eq!(dk.len(), 32);
        // Well-known PBKDF2-HMAC-SHA256 test vector.
        assert_eq!(
            hex::encode(&dk),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        let stored = format!("pbkdf2$1${}${}", b64().encode("salt"), b64().encode(&dk));
        assert!(verify_password("password", &stored));
        assert!(!verify_password("password2", &stored));
    }

    #[test]
    fn token_store_roundtrip() {
        let st = AuthState::new(true, Some("static-token".into()));
        let t = st.issue_token("alice", "operator");
        assert_eq!(st.lookup(&t).unwrap().username, "alice");
        assert_eq!(st.lookup("static-token").unwrap().role, "admin");
        assert!(st.lookup("nope").is_none());
        assert!(st.revoke_token(&t));
        assert!(st.lookup(&t).is_none());
    }

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
