//! Local SQLite `web_users` authentication, RBAC enforcement, and Argon2id/PBKDF2 verification.

use std::sync::Mutex;

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use ws_storage::WebUserRecord;

use crate::backend::bridge::BackendCore;
use crate::backend::types::{
    AuthLoginResponse, AuthUser, BackendError, BackendEvent, BackendResult, LocalAuthStatus,
};

type HmacSha256 = Hmac<Sha256>;

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// Hash a password with Argon2id (PHC format).
pub fn hash_password(password: &str) -> BackendResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| BackendError::Crypto(format!("password hash failed: {e}")))
}

/// Constant-time PBKDF2-HMAC-SHA256 verification for `pbkdf2$iter$salt$hash` hashes.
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

/// Verify a plaintext password against an Argon2 PHC string or `pbkdf2$iter$salt_b64$hash_b64`.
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
pub(crate) struct SessionActor {
    pub username: String,
    pub role: String,
    pub authenticated: bool,
    pub session_id: String,
}

pub(crate) struct AuthManager {
    state: Mutex<SessionActor>,
}

impl AuthManager {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(SessionActor {
                username: "local".to_string(),
                role: "admin".to_string(),
                authenticated: true,
                session_id: uuid::Uuid::new_v4().to_string(),
            }),
        }
    }

    pub(crate) fn actor(&self) -> BackendResult<SessionActor> {
        self.state
            .lock()
            .map(|g| g.clone())
            .map_err(|_| BackendError::Internal("auth state lock poisoned".into()))
    }

    pub(crate) fn set_authenticated(
        &self,
        username: String,
        role: String,
    ) -> BackendResult<String> {
        let session_id = uuid::Uuid::new_v4().to_string();
        let mut g = self
            .state
            .lock()
            .map_err(|_| BackendError::Internal("auth state lock poisoned".into()))?;
        g.username = username;
        g.role = role;
        g.authenticated = true;
        g.session_id = session_id.clone();
        Ok(session_id)
    }

    pub(crate) fn clear(&self) -> BackendResult<()> {
        let mut g = self
            .state
            .lock()
            .map_err(|_| BackendError::Internal("auth state lock poisoned".into()))?;
        g.username.clear();
        g.role.clear();
        g.authenticated = false;
        g.session_id.clear();
        Ok(())
    }
}

/// Seed default `admin/admin123` ONLY when the `web_users` table has zero rows.
/// Never overwrites existing accounts in `%APPDATA%\ws-next\data.db`.
pub(crate) fn ensure_default_admin_if_empty(storage: &ws_storage::Storage) -> BackendResult<()> {
    if storage.list_web_users()?.is_empty() {
        let hash = hash_password("admin123")?;
        storage.upsert_web_user("admin", &hash, "admin", true)?;
    }
    Ok(())
}

pub(crate) fn require_auth(core: &BackendCore) -> BackendResult<SessionActor> {
    let actor = core.auth.actor()?;
    if !actor.authenticated {
        return Err(BackendError::Unauthorized(
            "authentication required; please log in first".into(),
        ));
    }
    Ok(actor)
}

pub(crate) fn require_write(core: &BackendCore) -> BackendResult<SessionActor> {
    let actor = require_auth(core)?;
    if actor.role == "viewer" {
        return Err(BackendError::Forbidden("viewer role is read-only".into()));
    }
    Ok(actor)
}

pub(crate) fn require_admin(core: &BackendCore) -> BackendResult<SessionActor> {
    let actor = require_auth(core)?;
    if actor.role != "admin" {
        return Err(BackendError::Forbidden("admin role required".into()));
    }
    Ok(actor)
}

fn to_auth_user(u: WebUserRecord) -> AuthUser {
    AuthUser {
        username: u.username,
        role: u.role,
        enabled: u.enabled,
    }
}

pub(crate) fn auth_status(core: &BackendCore) -> BackendResult<LocalAuthStatus> {
    let actor = core.auth.actor()?;
    let has_users = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        !st.list_web_users()?.is_empty()
    };
    Ok(LocalAuthStatus {
        authenticated: actor.authenticated,
        require_auth: false,
        machine_code: core.machine_code.clone(),
        username: actor.username,
        role: actor.role,
        has_users,
    })
}

pub(crate) fn login(
    core: &BackendCore,
    username: &str,
    password: &str,
) -> BackendResult<AuthLoginResponse> {
    let uname = username.trim();
    if uname.is_empty() || password.is_empty() {
        return Err(BackendError::Validation(
            "username and password are required".into(),
        ));
    }
    let user = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        ensure_default_admin_if_empty(&st)?;
        st.get_web_user(uname)?
    };
    let Some(user) = user else {
        core.audit(
            uname,
            None,
            "auth.login",
            None,
            "error",
            Some("unknown user"),
        );
        return Err(BackendError::Unauthorized(
            "invalid username or password".into(),
        ));
    };
    if !user.enabled || !verify_password(password, &user.password_hash) {
        core.audit(
            uname,
            None,
            "auth.login",
            None,
            "error",
            Some("bad credentials or disabled"),
        );
        return Err(BackendError::Unauthorized(
            "invalid username or password".into(),
        ));
    }

    let session_id = core
        .auth
        .set_authenticated(user.username.clone(), user.role.clone())?;
    core.audit(&user.username, None, "auth.login", None, "ok", None);
    if let Ok(st) = auth_status(core) {
        core.emit(BackendEvent::AuthChanged(st));
    }
    Ok(AuthLoginResponse {
        username: user.username,
        role: user.role,
        session_id,
    })
}

pub(crate) fn logout(core: &BackendCore) -> BackendResult<()> {
    let prev = core.auth.actor()?;
    core.auth.clear()?;
    if prev.authenticated {
        core.audit(&prev.username, None, "auth.logout", None, "ok", None);
    }
    if let Ok(st) = auth_status(core) {
        core.emit(BackendEvent::AuthChanged(st));
    }
    Ok(())
}

pub(crate) fn current_user(core: &BackendCore) -> BackendResult<AuthUser> {
    let actor = require_auth(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    if let Some(u) = st.get_web_user(&actor.username)? {
        Ok(to_auth_user(u))
    } else {
        Ok(AuthUser {
            username: actor.username,
            role: actor.role,
            enabled: true,
        })
    }
}

pub(crate) fn list_users(core: &BackendCore) -> BackendResult<Vec<AuthUser>> {
    let _ = require_admin(core)?;
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    Ok(st.list_web_users()?.into_iter().map(to_auth_user).collect())
}

pub(crate) fn register_user(
    core: &BackendCore,
    username: &str,
    password: &str,
    role: &str,
) -> BackendResult<AuthUser> {
    let actor = require_admin(core)?;
    let uname = username.trim();
    if uname.len() < 2 || password.len() < 6 {
        return Err(BackendError::Validation(
            "username must be >= 2 chars and password >= 6 chars".into(),
        ));
    }
    let role_norm = if role.trim().is_empty() {
        "operator"
    } else {
        role.trim()
    };
    if !matches!(role_norm, "admin" | "operator" | "viewer") {
        return Err(BackendError::Validation(
            "invalid role (expected admin, operator, or viewer)".into(),
        ));
    }
    let hash = hash_password(password)?;
    {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        if st.get_web_user(uname)?.is_some() {
            return Err(BackendError::Validation(format!(
                "user already exists: {uname}"
            )));
        }
        st.upsert_web_user(uname, &hash, role_norm, true)?;
    }
    core.audit(
        &actor.username,
        None,
        "auth.register",
        None,
        "ok",
        Some(uname),
    );
    Ok(AuthUser {
        username: uname.to_string(),
        role: role_norm.to_string(),
        enabled: true,
    })
}

pub(crate) fn set_user_enabled(
    core: &BackendCore,
    username: &str,
    role: &str,
    enabled: bool,
) -> BackendResult<AuthUser> {
    let actor = require_admin(core)?;
    let uname = username.trim();
    if uname.is_empty() {
        return Err(BackendError::Validation("username is empty".into()));
    }
    if uname == actor.username && !enabled {
        return Err(BackendError::Validation(
            "cannot disable the currently logged-in admin".into(),
        ));
    }
    let role_norm = role.trim();
    if !matches!(role_norm, "admin" | "operator" | "viewer") {
        return Err(BackendError::Validation(
            "invalid role (expected admin, operator, or viewer)".into(),
        ));
    }
    let st = core
        .storage
        .lock()
        .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
    let existing = st
        .get_web_user(uname)?
        .ok_or_else(|| BackendError::NotFound(format!("user not found: {uname}")))?;
    st.upsert_web_user(uname, &existing.password_hash, role_norm, enabled)?;
    drop(st);
    core.audit(
        &actor.username,
        None,
        "auth.user_update",
        None,
        "ok",
        Some(uname),
    );
    Ok(AuthUser {
        username: uname.to_string(),
        role: role_norm.to_string(),
        enabled,
    })
}

pub(crate) fn change_password(
    core: &BackendCore,
    username: &str,
    new_password: &str,
    old_password: Option<&str>,
) -> BackendResult<()> {
    let actor = require_auth(core)?;
    if new_password.len() < 6 {
        return Err(BackendError::Validation(
            "new password must be >= 6 chars".into(),
        ));
    }
    let target = if username.trim().is_empty() {
        actor.username.as_str()
    } else {
        username.trim()
    };
    if target != actor.username && actor.role != "admin" {
        return Err(BackendError::Forbidden(
            "cannot change another user's password".into(),
        ));
    }
    if target == actor.username {
        let old = old_password.ok_or_else(|| {
            BackendError::Validation("old_password is required when changing own password".into())
        })?;
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        let user = st
            .get_web_user(target)?
            .ok_or_else(|| BackendError::NotFound(format!("user not found: {target}")))?;
        if !verify_password(old, &user.password_hash) {
            return Err(BackendError::Unauthorized("old password mismatch".into()));
        }
    }
    let new_hash = hash_password(new_password)?;
    let updated = {
        let st = core
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        st.update_web_user_password(target, &new_hash)?
    };
    if !updated {
        return Err(BackendError::NotFound(format!("user not found: {target}")));
    }
    core.audit(
        &actor.username,
        None,
        "auth.change_password",
        None,
        "ok",
        Some(target),
    );
    Ok(())
}
