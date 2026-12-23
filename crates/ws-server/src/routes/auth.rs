use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use ws_storage::WebUserRecord;

use crate::auth::{extract_bearer, hash_password, verify_password};
use crate::state::{req_str, ApiError};

use super::{audit_digest, Shared};

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
        .route("/api/auth/register", post(register))
        .route("/api/auth/password", put(change_password))
        .route("/api/auth/users", get(list_users))
}

async fn login(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let username = req_str(&body, "username")?;
    let password = req_str(&body, "password")?;
    let user = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.get_web_user(&username)?
    };
    let Some(user) = user else {
        st.audit(
            &username,
            None,
            "auth.login",
            Some(&audit_digest("u", &json!(username))),
            "error",
            Some("unknown user"),
        );
        return Err(ApiError::unauthorized("invalid username or password"));
    };
    if !user.enabled || !verify_password(&password, &user.password_hash) {
        st.audit(
            &username,
            None,
            "auth.login",
            None,
            "error",
            Some("bad credentials"),
        );
        return Err(ApiError::unauthorized("invalid username or password"));
    }
    let token = st.auth.issue_token(&user.username, &user.role);
    st.audit(&username, None, "auth.login", None, "ok", None);
    let _ = headers;
    Ok(Json(json!({
        "token": token,
        "username": user.username,
        "role": user.role,
    })))
}

async fn logout(State(st): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize(&headers)?;
    if let Some(token) = extract_bearer(&headers) {
        st.auth.revoke_token(&token);
    }
    st.audit(&actor.name, None, "auth.logout", None, "ok", None);
    Ok(Json(json!({ "ok": true })))
}

async fn me(State(st): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize(&headers)?;
    Ok(Json(json!({ "username": actor.name, "role": actor.role })))
}

async fn register(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let username = req_str(&body, "username")?;
    let password = req_str(&body, "password")?;
    if username.trim().len() < 2 || password.len() < 6 {
        return Err(ApiError::bad_request(
            "username must be >=2 chars and password >=6 chars",
        ));
    }
    let users = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.list_web_users()?
    };
    let role = if users.is_empty() {
        "admin".to_string()
    } else {
        let actor = st.authorize_admin(&headers)?;
        let _ = actor;
        body.get("role")
            .and_then(|v| v.as_str())
            .unwrap_or("operator")
            .to_string()
    };
    if !matches!(role.as_str(), "admin" | "operator" | "viewer") {
        return Err(ApiError::bad_request("invalid role"));
    }
    let hash = hash_password(&password)?;
    {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.upsert_web_user(&username, &hash, &role, true)?;
    }
    st.audit(&username, None, "auth.register", None, "ok", Some(&role));
    Ok(Json(json!({ "username": username, "role": role })))
}

async fn change_password(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize(&headers)?;
    let new_password = req_str(&body, "new_password")?;
    if new_password.len() < 6 {
        return Err(ApiError::bad_request("password must be >=6 chars"));
    }
    let target = body
        .get("username")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| actor.name.clone());
    if target != actor.name && !actor.is_admin() {
        return Err(ApiError::forbidden("cannot change another user's password"));
    }
    if target == actor.name {
        if let Some(old) = body.get("old_password").and_then(|v| v.as_str()) {
            let user = {
                let s = st
                    .storage
                    .lock()
                    .map_err(|_| ApiError::internal("storage lock poisoned"))?;
                s.get_web_user(&target)?
            };
            let Some(user) = user else {
                return Err(ApiError::not_found("user not found"));
            };
            if !verify_password(old, &user.password_hash) {
                return Err(ApiError::unauthorized("old password mismatch"));
            }
        } else if st.auth.require_auth {
            return Err(ApiError::bad_request("old_password is required"));
        }
    }
    let hash = hash_password(&new_password)?;
    let updated = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.update_web_user_password(&target, &hash)?
    };
    if !updated {
        return Err(ApiError::not_found("user not found"));
    }
    st.audit(
        &actor.name,
        None,
        "auth.change_password",
        None,
        "ok",
        Some(&target),
    );
    Ok(Json(json!({ "ok": true })))
}

async fn list_users(State(st): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_admin(&headers)?;
    let _ = actor;
    let users = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.list_web_users()?
    };
    let out: Vec<Value> = users
        .into_iter()
        .map(
            |WebUserRecord {
                 username,
                 role,
                 enabled,
                 ..
             }| { json!({ "username": username, "role": role, "enabled": enabled }) },
        )
        .collect();
    Ok(Json(json!({ "users": out })))
}
