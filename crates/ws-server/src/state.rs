//! Shared application state for REST / WebSocket servers.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use ws_core::crypto::SecretBox;
use ws_core::model::ShellProfile;
use ws_core::WsError;
use ws_generator::GeneratorService;
use ws_plugin::{PluginRegistry, TaskManager};
use ws_shell::{build_session, SessionManager, ShellSession};
use ws_storage::Storage;
use ws_traffic::C2Profile;

use crate::auth::{extract_bearer, AuthState};
use crate::tunnels::TunnelManager;

/// Simple API error mapped to JSON `{ "error": "..." }`.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, msg)
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, msg)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, msg)
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, msg)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for ApiError {}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

impl From<WsError> for ApiError {
    fn from(e: WsError) -> Self {
        let status = match &e {
            WsError::NotFound(_) => StatusCode::NOT_FOUND,
            WsError::Validation(_) | WsError::Codec(_) | WsError::Generator(_) => {
                StatusCode::BAD_REQUEST
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        ApiError::new(status, e.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct Actor {
    pub name: String,
    pub role: String,
}

impl Actor {
    pub fn can_write(&self) -> bool {
        self.role != "viewer"
    }
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
}

#[derive(Debug, Clone)]
pub struct EventMessage {
    pub event: String,
    pub shell_id: Option<String>,
    pub data: Value,
    pub ts_ms: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub struct AppState {
    pub storage: Mutex<Storage>,
    pub vault: SecretBox,
    pub sessions: Arc<SessionManager>,
    pub plugins: PluginRegistry,
    pub tasks: TaskManager,
    pub tunnels: TunnelManager,
    pub generator: Mutex<GeneratorService>,
    pub auth: AuthState,
    pub events: broadcast::Sender<EventMessage>,
    pub started: Instant,
    pub version: &'static str,
}

impl AppState {
    pub fn new(
        storage: Storage,
        vault: SecretBox,
        auth: AuthState,
        session_ttl: Duration,
        task_ttl: Duration,
        page_size: usize,
    ) -> Arc<Self> {
        let (events, _) = broadcast::channel(512);
        let generator =
            GeneratorService::load_workspace_assets().unwrap_or_else(|_| GeneratorService::new());
        Arc::new(Self {
            storage: Mutex::new(storage),
            vault,
            sessions: Arc::new(SessionManager::new(session_ttl)),
            plugins: PluginRegistry::with_builtins(),
            tasks: TaskManager::new(task_ttl, page_size),
            tunnels: TunnelManager::new(),
            generator: Mutex::new(generator),
            auth,
            events,
            started: Instant::now(),
            version: env!("CARGO_PKG_VERSION"),
        })
    }

    pub fn emit(&self, event: &str, shell_id: Option<&str>, data: Value) {
        let _ = self.events.send(EventMessage {
            event: event.to_string(),
            shell_id: shell_id.map(|s| s.to_string()),
            data,
            ts_ms: now_ms(),
        });
    }

    pub fn audit(
        &self,
        actor: &str,
        shell_id: Option<&str>,
        action: &str,
        params_digest: Option<&str>,
        status: &str,
        detail: Option<&str>,
    ) {
        if let Ok(st) = self.storage.lock() {
            let _ = st.write_audit(actor, shell_id, action, params_digest, status, detail);
        }
    }

    /// Authenticate a request. When auth is disabled every caller is `local/admin`.
    pub fn authorize(&self, headers: &HeaderMap) -> Result<Actor, ApiError> {
        if !self.auth.require_auth {
            return Ok(Actor {
                name: "local".into(),
                role: "admin".into(),
            });
        }
        let token =
            extract_bearer(headers).ok_or_else(|| ApiError::unauthorized("missing token"))?;
        let info = self
            .auth
            .lookup(&token)
            .ok_or_else(|| ApiError::unauthorized("invalid token"))?;
        Ok(Actor {
            name: info.username,
            role: info.role,
        })
    }

    pub fn authorize_write(&self, headers: &HeaderMap) -> Result<Actor, ApiError> {
        let actor = self.authorize(headers)?;
        if !actor.can_write() {
            return Err(ApiError::forbidden("viewer role is read-only"));
        }
        Ok(actor)
    }

    pub fn authorize_admin(&self, headers: &HeaderMap) -> Result<Actor, ApiError> {
        let actor = self.authorize(headers)?;
        if !actor.is_admin() {
            return Err(ApiError::forbidden("admin role required"));
        }
        Ok(actor)
    }

    /// Load or build the live session for a shell id.
    pub fn session(&self, id: &str) -> Result<Arc<ShellSession>, ApiError> {
        if let Some(s) = self.sessions.get(id) {
            return Ok(s);
        }
        let (profile, c2) = {
            let st = self
                .storage
                .lock()
                .map_err(|_| ApiError::internal("storage lock poisoned"))?;
            let profile = st
                .get_shell(id, &self.vault)?
                .ok_or_else(|| ApiError::not_found(format!("shell not found: {id}")))?;
            let c2 = if !profile.c2_profile.trim().is_empty() {
                st.get_c2_profile(profile.c2_profile.trim())
                    .ok()
                    .flatten()
                    .and_then(|body| {
                        C2Profile::parse(profile.c2_profile.trim(), &body)
                            .ok()
                            .map(Arc::new)
                    })
            } else {
                None
            };
            (profile, c2)
        };
        let session = Arc::new(build_session(profile, c2)?);
        self.sessions.insert(session.clone());
        Ok(session)
    }

    pub fn get_profile(&self, id: &str) -> Result<ShellProfile, ApiError> {
        let st = self
            .storage
            .lock()
            .map_err(|_| ApiError::internal("storage lock poisoned"))?;
        st.get_shell(id, &self.vault)?
            .ok_or_else(|| ApiError::not_found(format!("shell not found: {id}")))
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }
}

/// Public representation of a shell profile (secrets masked).
pub fn public_profile(p: &ShellProfile) -> Value {
    json!({
        "id": p.id,
        "url": p.url,
        "runtime": p.runtime,
        "server_mode": p.server_mode,
        "payload": p.payload,
        "cryption": p.cryption,
        "encoding": p.encoding,
        "auth": {
            "has_password": !p.auth.password.is_empty(),
            "has_secret_key": !p.auth.secret_key.is_empty(),
            "has_runtime_key": !p.auth.runtime_key.is_empty(),
        },
        "headers": p.headers,
        "req_left": p.req_left,
        "req_right": p.req_right,
        "c2_profile": p.c2_profile,
        "proxy": {
            "kind": p.proxy.kind,
            "host": p.proxy.host,
            "port": p.proxy.port,
            "has_credentials": !p.proxy.username.is_empty() || !p.proxy.password.is_empty(),
        },
        "timeouts": { "connect_ms": p.timeouts.connect_ms, "read_ms": p.timeouts.read_ms },
        "chunk": { "upload_bytes": p.chunk.upload_bytes, "download_bytes": p.chunk.download_bytes },
        "remark": p.remark,
        "note": p.note,
        "env": p.env,
    })
}

/// Extract a JSON string field or error 400.
pub fn req_str(body: &Value, key: &str) -> Result<String, ApiError> {
    body.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| ApiError::bad_request(format!("missing string field: {key}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_state_preloads_workspace_templates() {
        let storage = Storage::open_in_memory().unwrap();
        let vault = SecretBox::from_machine_code("state-test").unwrap();
        let state = AppState::new(
            storage,
            vault,
            AuthState::new(false, None),
            Duration::from_secs(60),
            Duration::from_secs(60),
            1000,
        );
        let generator = state.generator.lock().unwrap();
        let names = generator.template_names();
        assert_eq!(names, vec!["wsnext/java/payload.tpl"]);
    }
}
