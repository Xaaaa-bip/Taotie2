//! Shared DTOs, re-exports, events, and error types for the in-process desktop backend.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

// Re-exported core domain types (no HTTP/WS/Tauri wrappers).
pub use ws_core::model::{
    ChunkConfig, ProxyConfig, RuntimeKind, ServerMode, ShellAuth, ShellProfile, TextEncoding,
    Timeouts,
};
pub use ws_core::WsError;
pub use ws_generator::{CSharpObfuscateOptions, CSharpUnicodeCase};
pub use ws_plugin::{AccessMode, McpToolMeta, PluginMeta, TaskPage, TaskState, TaskStatus};
pub use ws_runtime::{BasicInfo, FileEntry, Operation, OperationResult};
pub use ws_storage::store::AuditEntry;

pub type BackendResult<T> = std::result::Result<T, BackendError>;

#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize)]
pub enum BackendError {
    #[error("validation error: {0}")]
    Validation(String),
    #[error("unauthorized: {0}")]
    Unauthorized(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("crypto error: {0}")]
    Crypto(String),
    #[error("cancelled: {0}")]
    Cancelled(String),
    #[error("internal error: {0}")]
    Internal(String),
}

impl From<WsError> for BackendError {
    fn from(err: WsError) -> Self {
        match err {
            WsError::Validation(m)
            | WsError::Codec(m)
            | WsError::Generator(m)
            | WsError::Encoding(m) => BackendError::Validation(m),
            WsError::NotFound(m) => BackendError::NotFound(m),
            WsError::Storage(m) => BackendError::Storage(m),
            WsError::Crypto(m) => BackendError::Crypto(m),
            WsError::Transport(m) | WsError::Session(m) => BackendError::Network(m),
            WsError::Json(e) => BackendError::Validation(e.to_string()),
            WsError::Io(e) => BackendError::Internal(e.to_string()),
        }
    }
}

// ---------------------------------------------------------------------------
// Real-time event stream consumed by the egui UI
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BackendEvent {
    AuthChanged(LocalAuthStatus),
    ShellsChanged {
        shell_id: Option<String>,
        action: String,
    },
    FileTransferProgress(FileTransferRecord),
    TaskUpdated(TaskStatus),
    TunnelChanged(TunnelRecord),
    TunnelLog(TunnelLogEntry),
    TerminalOutput {
        terminal_id: String,
        shell_id: String,
        output: String,
        prompt: String,
        running: bool,
        exit_code: Option<i64>,
    },
    AuditAppended(AuditEntry),
    Log {
        level: String,
        message: String,
        ts_ms: u64,
    },
}

// ---------------------------------------------------------------------------
// Auth / Users
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthUser {
    pub username: String,
    pub role: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthLoginResponse {
    pub username: String,
    pub role: String,
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalAuthStatus {
    pub authenticated: bool,
    pub require_auth: bool,
    pub machine_code: String,
    pub username: String,
    pub role: String,
    pub has_users: bool,
}

// ---------------------------------------------------------------------------
// Shell profiles (secrets masked in PublicShellProfile)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShellAuthMask {
    pub has_password: bool,
    pub has_secret_key: bool,
    pub has_runtime_key: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PublicProxyConfig {
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub has_credentials: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicShellProfile {
    pub id: String,
    pub url: String,
    pub runtime: RuntimeKind,
    pub server_mode: ServerMode,
    pub payload: String,
    pub cryption: String,
    pub encoding: TextEncoding,
    pub auth: ShellAuthMask,
    pub headers: Vec<(String, String)>,
    pub req_left: String,
    pub req_right: String,
    pub c2_profile: String,
    pub proxy: PublicProxyConfig,
    pub timeouts: Timeouts,
    pub chunk: ChunkConfig,
    #[serde(default)]
    pub err_retry_num: u32,
    pub remark: String,
    pub note: String,
    pub env: BTreeMap<String, String>,
    pub extras: Value,
}

impl PublicShellProfile {
    pub fn from_profile(p: &ShellProfile) -> Self {
        Self {
            id: p.id.clone(),
            url: p.url.clone(),
            runtime: p.runtime,
            server_mode: p.server_mode,
            payload: p.payload.clone(),
            cryption: p.cryption.clone(),
            encoding: p.encoding,
            auth: ShellAuthMask {
                has_password: !p.auth.password.is_empty(),
                has_secret_key: !p.auth.secret_key.is_empty(),
                has_runtime_key: !p.auth.runtime_key.is_empty(),
            },
            headers: p.headers.clone(),
            req_left: p.req_left.clone(),
            req_right: p.req_right.clone(),
            c2_profile: p.c2_profile.clone(),
            proxy: PublicProxyConfig {
                kind: p.proxy.kind.clone(),
                host: p.proxy.host.clone(),
                port: p.proxy.port,
                username: p.proxy.username.clone(),
                has_credentials: !p.proxy.username.is_empty() || !p.proxy.password.is_empty(),
            },
            timeouts: p.timeouts.clone(),
            chunk: p.chunk.clone(),
            err_retry_num: p.err_retry_num,
            remark: p.remark.clone(),
            note: p.note.clone(),
            env: p.env.clone(),
            extras: p.extras.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellTestResult {
    pub shell_id: String,
    pub connected: bool,
    pub info: BasicInfo,
    pub latency_ms: u64,
}

// ---------------------------------------------------------------------------
// Target Operations, Interactive Terminal, HTTP Repeater
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CmdExecResult {
    pub exit_code: i32,
    pub stdout: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalSessionInfo {
    pub terminal_id: String,
    pub shell_id: String,
    pub cwd: String,
    pub prompt: String,
    pub cols: u16,
    pub rows: u16,
    pub running: bool,
    pub initial_output: String,
    pub cursor: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalPollResult {
    pub terminal_id: String,
    pub output: String,
    pub cursor: i64,
    pub running: bool,
    pub exit_code: Option<i64>,
    pub prompt: String,
    pub closed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepeaterRequest {
    pub shell_id: Option<String>,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub follow_redirects: bool,
    pub use_shell_proxy: bool,
    pub timeout_ms: u64,
}

impl Default for RepeaterRequest {
    fn default() -> Self {
        Self {
            shell_id: None,
            method: "GET".to_string(),
            url: String::new(),
            headers: Vec::new(),
            body: String::new(),
            follow_redirects: true,
            use_shell_proxy: false,
            timeout_ms: 15_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepeaterResponse {
    pub status: u16,
    pub status_text: String,
    pub duration_ms: u64,
    pub headers: Vec<(String, String)>,
    pub body_text: String,
    pub body_size: usize,
    pub is_json: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepeaterHistoryEntry {
    pub id: u64,
    pub ts_ms: u64,
    pub shell_id: Option<String>,
    pub request: RepeaterRequest,
    pub status: Option<u16>,
    pub status_text: String,
    pub duration_ms: u64,
    pub error: Option<String>,
    pub response_preview: String,
}

// ---------------------------------------------------------------------------
// Files & Chunked Transfers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileReadResult {
    pub path: String,
    pub data: Vec<u8>,
    pub size: usize,
    pub text: Option<String>,
    /// Concrete encoding detected for `text` (used to re-encode on save).
    #[serde(default)]
    pub text_encoding: Option<TextEncoding>,
    /// True when only the first 5 MiB was read for preview (file is larger).
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTransferRecord {
    pub id: String,
    pub shell_id: String,
    pub direction: String,
    pub remote_path: String,
    pub local_name: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub status: String,
    pub error: Option<String>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileDownloadResult {
    pub transfer: FileTransferRecord,
    pub path: String,
    pub saved_to: Option<PathBuf>,
    pub data: Option<Vec<u8>>,
    pub size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadInput {
    pub shell_id: String,
    pub remote_path: String,
    pub local_path: Option<PathBuf>,
    pub data: Option<Vec<u8>>,
    pub local_name: Option<String>,
}

// ---------------------------------------------------------------------------
// Plugins
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginExecuteResponse {
    pub plugin: String,
    pub result: Value,
}

// ---------------------------------------------------------------------------
// Generator
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratorCatalog {
    pub templates: Vec<String>,
    pub codecs: Vec<String>,
    pub java_loader_codecs: Vec<String>,
    pub processors: Vec<String>,
    /// C2 profile names (stored + built-in samples) available for payload binding.
    pub c2_profiles: Vec<String>,
    /// Subset of `c2_profiles` compatible with the Node.js payload template.
    #[serde(default)]
    pub nodejs_c2_profiles: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeneratePayloadRequest {
    pub template: String,
    /// Optional codec preset / chain spec for the self-developed wsnext payload
    /// (or the decode snippet name for legacy compose templates).
    pub codec: Option<String>,
    /// Optional C2 profile name: when set on a wsnext template, the generated
    /// payload embeds the profile's chains, key material and HTTP envelope.
    pub c2_profile: Option<String>,
    pub obfuscate: bool,
    /// Optional Glutton-style C# obfuscation options (used for aspx/ashx/asmx/soap
    /// when `obfuscate` is true; defaults to strings + identifier Unicode).
    #[serde(default)]
    pub csharp_obfuscate: Option<CSharpObfuscateOptions>,
    pub processor: Option<String>,
    pub filename: Option<String>,
    pub vars: BTreeMap<String, String>,
    pub replacements: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateInfoEntry {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratePayloadResponse {
    pub filename: String,
    pub size: usize,
    pub warnings: Vec<String>,
    pub data: Vec<u8>,
    pub preview: Option<String>,
    /// Human-readable generation details (memshell path/name/header/runtime key, ...).
    #[serde(default)]
    pub generation_info: Vec<GenerateInfoEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterTemplateResult {
    pub name: String,
    pub size: usize,
}

// ---------------------------------------------------------------------------
// C2 / Traffic Profiles
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct C2ProfileDoc {
    pub name: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct C2ProfileSummary {
    pub name: String,
    pub valid: bool,
    pub method: String,
    pub support_payloads: Vec<String>,
    pub request_chain: String,
    pub response_chain: String,
    pub response_channel: String,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// Tunnels
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelRecord {
    pub id: String,
    pub shell_id: String,
    pub kind: String,
    pub listen_host: String,
    pub listen_port: u16,
    pub target_host: String,
    pub target_port: u16,
    pub status: String,
    pub created_at_ms: u64,
    pub bytes_tx: u64,
    pub bytes_rx: u64,
    pub active_connections: u64,
    pub total_connections: u64,
    pub remark: String,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelLogEntry {
    pub ts_ms: u64,
    pub tunnel_id: String,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateTunnelInput {
    pub shell_id: Option<String>,
    /// "socks5" | "local_forward" | "remote_forward" | "forward"
    pub kind: String,
    pub listen_host: String,
    pub listen_port: u16,
    pub target_host: String,
    pub target_port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    pub remark: String,
}

// ---------------------------------------------------------------------------
// System / Health / MCP Metadata
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaStatus {
    pub version: i64,
    pub db_path: String,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
    pub uptime_secs: u64,
    pub shells_count: usize,
    pub active_sessions: usize,
    pub running_tasks: usize,
    pub active_tunnels: usize,
    pub schema: SchemaStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    pub source: String,
    pub category: String,
    pub access_mode: String,
    pub long_running: bool,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpMetadataSnapshot {
    pub read_only: bool,
    pub protocol_version: String,
    pub desktop_port_disabled_note: String,
    pub running: bool,
    pub bind_host: String,
    pub bind_port: u16,
    pub token: String,
    pub endpoint_url: String,
    pub config_path: String,
    pub cli_command: String,
    pub config_example_yaml: String,
    pub config_example_json: String,
    pub stdio_config_json: String,
    pub disabled_tools: Vec<String>,
    pub claude_config_path: String,
    pub codex_config_path: String,
    pub last_error: Option<String>,
    pub tools: Vec<McpToolInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpClientConfigResult {
    /// `claude` or `codex`
    pub target: String,
    pub path: String,
    pub content: String,
}

/// Snapshot of externally loaded plugins (hot-reloadable plugins directory).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExternalPluginsSnapshot {
    pub dir: String,
    pub generation: u64,
    pub plugins: Vec<ExternalPluginEntry>,
    pub tools: Vec<ExternalToolEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalPluginEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: u32,
    pub kind: String,
    pub families: Vec<String>,
    pub source_dir: String,
    pub enabled: bool,
    pub status: String,
    pub error: Option<String>,
    pub tool_count: usize,
    pub generation: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalToolEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub families: Vec<String>,
    pub access_mode: String,
    pub schema: Value,
    pub order: u16,
    pub plugin_id: String,
}
