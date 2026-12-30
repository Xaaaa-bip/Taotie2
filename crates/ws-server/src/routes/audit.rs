use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::state::{now_ms, ApiError};

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new().route("/api/audit", get(list_audit))
}

async fn list_audit(
    State(st): State<Shared>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 1000);
    let rows = {
        let s = st
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        s.list_audit(limit)?
    };
    let out: Vec<Value> = rows
        .into_iter()
        .map(|e| {
            json!({
                "id": e.id,
                "ts": e.ts,
                "actor": e.actor,
                "shell_id": e.shell_id,
                "action": e.action,
                "params_digest": e.params_digest,
                "result_status": e.result_status,
                "detail": e.detail,
            })
        })
        .collect();
    Ok(Json(json!({ "entries": out, "now_ms": now_ms() })))
}
