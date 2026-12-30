use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use ws_plugin::AccessMode;

use crate::state::ApiError;

use super::{audit_digest, Shared};

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route(
            "/api/shells/{id}/plugins/{plugin}/execute",
            post(plugin_execute),
        )
        .route("/api/plugins", get(list_plugins))
}

async fn list_plugins(
    State(st): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    Ok(Json(json!({ "plugins": st.plugins.list() })))
}

async fn plugin_execute(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path((id, plugin)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let meta = st
        .plugins
        .get(&plugin)
        .ok_or_else(|| ApiError::not_found(format!("plugin not found: {plugin}")))?
        .meta();
    let actor = if meta.access_mode == AccessMode::Mutating {
        st.authorize_write(&headers)?
    } else {
        st.authorize(&headers)?
    };
    let params = body.get("params").cloned().unwrap_or(body);
    let session = st.session(&id)?;
    match st.plugins.invoke(session, &plugin, params, &st.tasks).await {
        Ok(result) => {
            st.audit(
                &actor.name,
                Some(&id),
                "plugin.invoke",
                Some(&audit_digest(&plugin, &json!({}))),
                "ok",
                Some(&plugin),
            );
            st.emit(
                "shells",
                Some(&id),
                json!({ "action": "plugin", "plugin": plugin }),
            );
            Ok(Json(json!({ "plugin": plugin, "result": result })))
        }
        Err(e) => {
            st.audit(
                &actor.name,
                Some(&id),
                "plugin.invoke",
                None,
                "error",
                Some(&e.to_string()),
            );
            Err(ApiError::from(e))
        }
    }
}
