use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use ws_core::model::ShellProfile;

use crate::state::{public_profile, ApiError};

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route("/api/shells", get(list_shells).post(create_shell))
        .route(
            "/api/shells/{id}",
            get(get_shell).put(update_shell).delete(delete_shell),
        )
        .route("/api/shells/{id}/test", post(test_shell))
        .route("/api/shells/{id}/close", post(close_shell))
        .route("/api/shells/{id}/note", get(get_note).put(put_note))
}

fn list_shells_from(st: &Shared, headers: &HeaderMap) -> Result<Json<Value>, ApiError> {
    st.authorize(headers)?;
    let shells = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.list_shells(&st.vault)?
    };
    let out: Vec<Value> = shells.iter().map(public_profile).collect();
    Ok(Json(json!({ "shells": out, "count": out.len() })))
}

async fn list_shells(
    State(st): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    list_shells_from(&st, &headers)
}

async fn create_shell(
    State(st): State<Shared>,
    headers: HeaderMap,
    Json(mut profile): Json<ShellProfile>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let actor = st.authorize_write(&headers)?;
    if profile.id.trim().is_empty() {
        profile.id = uuid::Uuid::new_v4().to_string();
    }
    profile.validate()?;
    {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.save_shell(&profile, &st.vault)?;
    }
    st.audit(
        &actor.name,
        Some(&profile.id),
        "shell.create",
        None,
        "ok",
        None,
    );
    st.emit("shells", Some(&profile.id), json!({ "action": "created" }));
    Ok((StatusCode::CREATED, Json(public_profile(&profile))))
}

async fn get_shell(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let profile = st.get_profile(&id)?;
    Ok(Json(public_profile(&profile)))
}

async fn update_shell(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(mut profile): Json<ShellProfile>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    profile.id = id.clone();
    profile.validate()?;
    {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        // Preserve existing secrets when the caller leaves them empty.
        if profile.auth.password.is_empty() && profile.auth.secret_key.is_empty() {
            if let Some(existing) = s.get_shell(&id, &st.vault)? {
                profile.auth = existing.auth;
            }
        }
        s.save_shell(&profile, &st.vault)?;
    }
    st.sessions.remove(&id);
    st.audit(&actor.name, Some(&id), "shell.update", None, "ok", None);
    st.emit("shells", Some(&id), json!({ "action": "updated" }));
    Ok(Json(public_profile(&profile)))
}

async fn delete_shell(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let removed = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.delete_shell(&id)?
    };
    st.sessions.remove(&id);
    st.audit(
        &actor.name,
        Some(&id),
        "shell.delete",
        None,
        if removed { "ok" } else { "not_found" },
        None,
    );
    st.emit("shells", Some(&id), json!({ "action": "deleted" }));
    if !removed {
        return Err(ApiError::not_found(format!("shell not found: {id}")));
    }
    Ok(Json(json!({ "ok": true })))
}

async fn test_shell(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize(&headers)?;
    let session = st.session(&id)?;
    match session.ensure().await {
        Ok(info) => {
            st.audit(&actor.name, Some(&id), "shell.test", None, "ok", None);
            st.emit(
                "shells",
                Some(&id),
                json!({ "action": "tested", "ok": true }),
            );
            Ok(Json(json!({
                "shell_id": id,
                "connected": true,
                "info": info,
            })))
        }
        Err(e) => {
            st.audit(
                &actor.name,
                Some(&id),
                "shell.test",
                None,
                "error",
                Some(&e.to_string()),
            );
            Err(ApiError::from(e))
        }
    }
}

async fn close_shell(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let removed = st.sessions.remove(&id);
    st.audit(&actor.name, Some(&id), "shell.close", None, "ok", None);
    Ok(Json(json!({ "ok": true, "was_open": removed })))
}

async fn get_note(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let p = st.get_profile(&id)?;
    Ok(Json(json!({ "note": p.note })))
}

async fn put_note(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let note = body
        .get("note")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut p = st.get_profile(&id)?;
    p.note = note.clone();
    {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.save_shell(&p, &st.vault)?;
    }
    st.audit(&actor.name, Some(&id), "shell.note", None, "ok", None);
    Ok(Json(json!({ "note": note })))
}
