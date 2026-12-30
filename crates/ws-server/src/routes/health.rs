use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use super::Shared;

pub(super) fn router() -> Router<Shared> {
    Router::new().route("/api/health", get(health))
}

async fn health(State(st): State<Shared>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": st.version,
        "uptime_secs": st.uptime_secs(),
        "shells": st.sessions.len(),
    }))
}
