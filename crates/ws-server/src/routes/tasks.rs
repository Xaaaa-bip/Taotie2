use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::state::ApiError;

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new()
        .route("/api/tasks", get(list_tasks))
        .route("/api/tasks/evict", post(evict_tasks))
        .route("/api/tasks/{id}", get(task_status))
        .route("/api/tasks/{id}/page/{page}", get(task_page))
        .route("/api/tasks/{id}/cancel", post(task_cancel))
}

async fn list_tasks(State(st): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    Ok(Json(json!({ "tasks": st.tasks.list() })))
}

async fn task_status(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    st.tasks
        .status(&id)
        .map(|s| Json(json!(s)))
        .ok_or_else(|| ApiError::not_found(format!("task not found: {id}")))
}

async fn task_page(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path((id, page)): Path<(String, usize)>,
) -> Result<Json<Value>, ApiError> {
    st.authorize(&headers)?;
    let p = st.tasks.page(&id, page)?;
    Ok(Json(json!(p)))
}

async fn task_cancel(
    State(st): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let ok = st.tasks.cancel(&id);
    st.audit(
        &actor.name,
        None,
        "task.cancel",
        None,
        if ok { "ok" } else { "not_found" },
        Some(&id),
    );
    if ok {
        Ok(Json(json!({ "ok": true })))
    } else {
        Err(ApiError::not_found(format!("task not found: {id}")))
    }
}

async fn evict_tasks(
    State(st): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let actor = st.authorize_write(&headers)?;
    let n = st.tasks.evict_expired();
    st.audit(&actor.name, None, "task.evict", None, "ok", None);
    Ok(Json(json!({ "evicted": n })))
}
