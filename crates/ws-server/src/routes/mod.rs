//! REST API routes (axum), split by resource module.

pub mod audit;
pub mod auth;
pub mod c2profiles;
pub mod files;
pub mod generator;
pub mod health;
pub mod ops;
pub mod plugins;
pub mod settings;
pub mod shells;
pub mod tasks;
pub mod tunnels;
pub mod ui;

use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::get;
use axum::Router;
use serde_json::Value;

use crate::state::AppState;

pub(super) type Shared = Arc<AppState>;

/// Build the full REST + WebSocket router.
pub fn build_router(state: Shared) -> Router {
    Router::new()
        .merge(ui::router())
        .merge(health::router())
        .merge(auth::router())
        .merge(shells::router())
        .merge(ops::router())
        .merge(files::router())
        .merge(plugins::router())
        .merge(tasks::router())
        .merge(tunnels::router())
        .merge(generator::router())
        .merge(c2profiles::router())
        .merge(settings::router())
        .merge(audit::router())
        .route("/ws/events", get(crate::ws::events_ws))
        .route("/ws/terminal/{id}", get(crate::ws::terminal_ws))
        .layer(DefaultBodyLimit::max(32 * 1024 * 1024))
        .with_state(state)
}

pub(super) fn audit_digest(prefix: &str, value: &Value) -> String {
    let s = format!("{prefix}:{value}");
    hex::encode(&ws_core::crypto::sha256(s.as_bytes())[..8])
}
