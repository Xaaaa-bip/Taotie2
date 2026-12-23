//! ws-server: axum REST API + WebSocket endpoints for ws-next.

pub mod auth;
pub mod routes;
pub mod state;
pub mod tunnels;
pub mod ws;

use std::sync::Arc;
use std::time::Duration;

use ws_core::crypto::SecretBox;
use ws_storage::Storage;

pub use routes::build_router;
pub use state::{ApiError, AppState};
pub use tunnels::TunnelManager;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind: String,
    pub port: u16,
    pub require_auth: bool,
    pub api_token: Option<String>,
    pub session_ttl_secs: u64,
    pub task_ttl_secs: u64,
    pub page_size: usize,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1".to_string(),
            port: 8088,
            require_auth: false,
            api_token: None,
            session_ttl_secs: 30 * 60,
            task_ttl_secs: 10 * 60,
            page_size: 12_000,
        }
    }
}

pub fn build_state(storage: Storage, vault: SecretBox, cfg: &ServerConfig) -> Arc<AppState> {
    AppState::new(
        storage,
        vault,
        auth::AuthState::new(cfg.require_auth, cfg.api_token.clone()),
        Duration::from_secs(cfg.session_ttl_secs.max(1)),
        Duration::from_secs(cfg.task_ttl_secs.max(1)),
        cfg.page_size.max(1),
    )
}

/// Serve the router on `{bind}:{port}` (use port 0 for an ephemeral port in tests).
pub async fn serve(state: Arc<AppState>, bind: &str, port: u16) -> std::io::Result<()> {
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind((bind, port)).await?;
    axum::serve(listener, app).await
}
