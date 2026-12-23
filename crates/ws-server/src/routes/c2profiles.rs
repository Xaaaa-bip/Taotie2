use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use ws_traffic::C2Profile;

use crate::state::ApiError;

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new().route("/api/c2profiles", get(list_c2)).route(
        "/api/c2profiles/{name}",
        get(get_c2).put(put_c2).delete(delete_c2),
    )
}

async fn list_c2(State(st): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let names = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.list_c2_profiles()?
    };
    Ok(Json(json!({ "profiles": names })))
}

async fn get_c2(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let body = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.get_c2_profile(&name)?
    }
    .ok_or_else(|| ApiError::not_found(format!("c2 profile not found: {name}")))?;
    Ok(Json(json!({ "name": name, "body": body })))
}

async fn put_c2(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let yaml = body
        .get("body")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::bad_request("missing string field: body"))?
        .to_string();
    C2Profile::parse(&name, &yaml)?;
    {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.save_c2_profile(&name, &yaml)?;
    }
    st.audit(&actor.name, None, "c2profile.save", None, "ok", Some(&name));
    Ok(Json(json!({ "ok": true })))
}

async fn delete_c2(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let removed = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.delete_c2_profile(&name)?
    };
    st.audit(
        &actor.name,
        None,
        "c2profile.delete",
        None,
        "ok",
        Some(&name),
    );
    Ok(Json(json!({ "ok": true, "removed": removed })))
}
