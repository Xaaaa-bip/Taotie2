use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::state::{req_str, ApiError};

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new().route("/api/settings/{key}", get(get_setting).put(put_setting))
}

async fn get_setting(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(key): Path<String>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let value = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.get_setting(&key)?
    };
    Ok(Json(json!({ "key": key, "value": value })))
}

async fn put_setting(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(key): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let value = req_str(&body, "value")?;
    {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.set_setting(&key, &value)?;
    }
    st.audit(&actor.name, None, "setting.set", None, "ok", Some(&key));
    Ok(Json(json!({ "ok": true })))
}
