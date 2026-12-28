//! ws-mcp: MCP (Model Context Protocol) gateway over Streamable HTTP (`/mcp`)
//! and legacy SSE (`/sse` + `/message`).

pub mod tools;

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::{Arc, RwLock};

use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use dashmap::DashMap;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::StreamExt;

use ws_server::{ApiError, AppState};

pub const PROTOCOL_VERSION: &str = "2025-03-26";

#[derive(Debug, Clone)]
pub struct McpConfig {
    pub bind: String,
    pub port: u16,
    /// Static bearer token required for MCP endpoints when set.
    pub token: Option<String>,
    pub read_only: bool,
    pub allowed_hosts: Vec<String>,
    pub allowed_origins: Vec<String>,
    pub max_body_bytes: usize,
    pub page_size: usize,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1".to_string(),
            port: 9123,
            token: None,
            read_only: false,
            allowed_hosts: Vec::new(),
            allowed_origins: Vec::new(),
            max_body_bytes: 1024 * 1024,
            page_size: 12_000,
        }
    }
}

pub struct McpContext {
    pub state: Arc<AppState>,
    pub config: McpConfig,
    sse_sessions: DashMap<String, mpsc::Sender<Event>>,
    /// Tool names hidden from `tools/list` and rejected by `tools/call`.
    disabled_tools: RwLock<HashSet<String>>,
    /// Hot-reloadable external plugin host (tools exposed as `ext.<tool-id>`).
    external_host: RwLock<Option<Arc<ws_plugin::PluginHost>>>,
}

impl McpContext {
    pub fn new(state: Arc<AppState>, config: McpConfig) -> Arc<Self> {
        Arc::new(Self {
            state,
            config,
            sse_sessions: DashMap::new(),
            disabled_tools: RwLock::new(HashSet::new()),
            external_host: RwLock::new(None),
        })
    }

    /// Attach the external plugin host so its enabled tools are exposed as `ext.<id>`.
    pub fn set_external_host(&self, host: Arc<ws_plugin::PluginHost>) {
        *self
            .external_host
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some(host);
    }

    pub fn external_host(&self) -> Option<Arc<ws_plugin::PluginHost>> {
        self.external_host
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Replace the disabled tool-name filter. Empty set means all tools are enabled.
    pub fn set_disabled_tools(&self, names: impl IntoIterator<Item = String>) {
        let set: HashSet<String> = names.into_iter().collect();
        *self
            .disabled_tools
            .write()
            .unwrap_or_else(|e| e.into_inner()) = set;
    }

    /// Whether `name` is currently exposed to MCP clients.
    pub fn is_tool_enabled(&self, name: &str) -> bool {
        !self
            .disabled_tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(name)
    }

    /// Host/Origin allow-lists, static bearer token (or ws-server auth) check.
    pub fn authorize(&self, headers: &HeaderMap) -> Result<String, ApiError> {
        if !self.config.allowed_hosts.is_empty() {
            let host = headers
                .get("host")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if !self
                .config
                .allowed_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(host))
            {
                return Err(ApiError::forbidden("host not allowed"));
            }
        }
        if !self.config.allowed_origins.is_empty() {
            if let Some(origin) = headers.get("origin").and_then(|v| v.to_str().ok()) {
                if !self
                    .config
                    .allowed_origins
                    .iter()
                    .any(|o| o.eq_ignore_ascii_case(origin))
                {
                    return Err(ApiError::forbidden("origin not allowed"));
                }
            }
        }
        if let Some(token) = &self.config.token {
            if !token.is_empty() {
                let got = ws_server::auth::extract_bearer(headers)
                    .ok_or_else(|| ApiError::unauthorized("missing bearer token"))?;
                if !ws_server::auth::constant_time_eq(token.as_bytes(), got.as_bytes()) {
                    return Err(ApiError::unauthorized("invalid bearer token"));
                }
                return Ok("mcp".to_string());
            }
        }
        let actor = self.state.authorize(headers)?;
        Ok(actor.name)
    }

    fn page_size(&self) -> usize {
        if self.config.page_size > 0 {
            self.config.page_size
        } else {
            self.state.tasks.page_size()
        }
    }

    fn page_text(&self, text: &str) -> String {
        let limit = self.page_size();
        let chars: Vec<char> = text.chars().collect();
        if chars.len() <= limit {
            return text.to_string();
        }
        let total = chars.len();
        let preview: String = chars[..limit].iter().collect();
        serde_json::to_string(&json!({
            "untrusted": true,
            "truncated": true,
            "total_chars": total,
            "pages": total.div_ceil(limit),
            "page": 0,
            "content": preview,
        }))
        .unwrap_or_default()
    }

    /// Process one JSON-RPC message. Returns `None` for notifications.
    pub async fn handle_rpc(&self, req: Value) -> Option<Value> {
        let id = req.get("id").cloned();
        let method = req
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let params = req.get("params").cloned().unwrap_or(Value::Null);
        id.as_ref()?; // notification (e.g. notifications/initialized) has no response
        let result: Result<Value, (i64, String)> = match method.as_str() {
            "initialize" => Ok(json!({
                "protocolVersion": params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .unwrap_or(PROTOCOL_VERSION),
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "ws-next", "version": self.state.version },
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools::list_tools(self) })),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match tools::call_tool(self, &name, args).await {
                    Ok(value) => {
                        let envelope = json!({
                            "untrusted": true,
                            "source": "ws-next",
                            "tool": name,
                            "result": value,
                        });
                        let text = self.page_text(&envelope.to_string());
                        Ok(json!({
                            "content": [ { "type": "text", "text": text } ],
                            "isError": false,
                        }))
                    }
                    Err(e) => {
                        let envelope = json!({
                            "untrusted": true,
                            "source": "ws-next",
                            "tool": name,
                            "error": e.message,
                        });
                        Ok(json!({
                            "content": [ { "type": "text", "text": envelope.to_string() } ],
                            "isError": true,
                        }))
                    }
                }
            }
            other => Err((-32601, format!("method not found: {other}"))),
        };
        let id = id?;
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
            Err((code, msg)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": code, "message": msg },
            }),
        })
    }
}

async fn mcp_post(
    State(ctx): State<Arc<McpContext>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    ctx.authorize(&headers)?;
    if let Some(arr) = body.as_array() {
        let mut out = Vec::new();
        for item in arr {
            if let Some(r) = ctx.handle_rpc(item.clone()).await {
                out.push(r);
            }
        }
        return Ok(Json(Value::Array(out)).into_response());
    }
    match ctx.handle_rpc(body).await {
        Some(resp) => Ok(Json(resp).into_response()),
        None => Ok(StatusCode::ACCEPTED.into_response()),
    }
}

async fn mcp_get(
    State(ctx): State<Arc<McpContext>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    ctx.authorize(&headers)?;
    Ok((
        StatusCode::METHOD_NOT_ALLOWED,
        Json(json!({ "error": "use POST /mcp (Streamable HTTP)" })),
    )
        .into_response())
}

async fn health(State(ctx): State<Arc<McpContext>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "name": "ws-next-mcp",
        "version": ctx.state.version,
        "read_only": ctx.config.read_only,
        "protocol": PROTOCOL_VERSION,
    }))
}

async fn get_config(
    State(ctx): State<Arc<McpContext>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    ctx.authorize(&headers)?;
    Ok(Json(json!({
        "read_only": ctx.config.read_only,
        "allowed_hosts": ctx.config.allowed_hosts,
        "allowed_origins": ctx.config.allowed_origins,
        "max_body_bytes": ctx.config.max_body_bytes,
        "protocol": PROTOCOL_VERSION,
    })))
}

async fn sse_handler(
    State(ctx): State<Arc<McpContext>>,
    headers: HeaderMap,
) -> Result<Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>>, ApiError> {
    ctx.authorize(&headers)?;
    let session_id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = mpsc::channel::<Event>(32);
    ctx.sse_sessions.insert(session_id.clone(), tx.clone());
    let endpoint = format!("/message?sessionId={session_id}");
    let _ = tx
        .send(Event::default().event("endpoint").data(endpoint))
        .await;
    let stream = ReceiverStream::new(rx).map(Ok::<Event, Infallible>);
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

async fn message_post(
    State(ctx): State<Arc<McpContext>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    ctx.authorize(&headers)?;
    let sid = q
        .get("sessionId")
        .cloned()
        .ok_or_else(|| ApiError::bad_request("missing sessionId"))?;
    let tx = ctx
        .sse_sessions
        .get(&sid)
        .map(|e| e.value().clone())
        .ok_or_else(|| ApiError::not_found("unknown session"))?;
    if let Some(resp) = ctx.handle_rpc(body).await {
        let _ = tx
            .send(Event::default().event("message").data(resp.to_string()))
            .await;
    }
    Ok(Json(json!({ "ok": true })).into_response())
}

pub fn build_router(ctx: Arc<McpContext>) -> Router {
    let max_body = ctx.config.max_body_bytes;
    Router::new()
        .route("/mcp", get(mcp_get).post(mcp_post))
        .route("/sse", get(sse_handler))
        .route("/message", post(message_post))
        .route("/health", get(health))
        .route("/config", get(get_config))
        .layer(DefaultBodyLimit::max(max_body.max(1024)))
        .with_state(ctx)
}

/// Bind the MCP listener up front so callers can surface bind errors synchronously.
pub async fn bind_listener(bind: &str, port: u16) -> std::io::Result<tokio::net::TcpListener> {
    tokio::net::TcpListener::bind((bind, port)).await
}

/// Serve the MCP router on an already-bound listener.
pub async fn serve_on(
    ctx: Arc<McpContext>,
    listener: tokio::net::TcpListener,
) -> std::io::Result<()> {
    axum::serve(listener, build_router(ctx)).await
}

/// Serve the MCP router on `{bind}:{port}` (port 0 = ephemeral).
pub async fn serve(ctx: Arc<McpContext>, bind: &str, port: u16) -> std::io::Result<()> {
    let listener = bind_listener(bind, port).await?;
    serve_on(ctx, listener).await
}
