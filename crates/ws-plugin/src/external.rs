//! External plugin host with hot reload.
//!
//! Third-party plugins live under a plugins directory as `<plugin-id>/plugin.toml`:
//!
//! ```toml
//! id = "acme.tools"
//! name = "Acme Tools"
//! version = "0.1.0"
//! api_version = 1
//! families = ["java", "csharp", "net_core"]
//!
//! [entry]
//! kind = "sidecar"                    # or "native"
//! command = ["python", "plugin.py"]   # sidecar process, cwd = plugin directory
//! # path = "plugin.dll"               # native cdylib, relative to plugin directory
//!
//! [[tools]]
//! id = "acme.hello"
//! name = "Hello"
//! category = "custom"
//! description = "Example tool"
//! families = ["java"]                 # optional per-tool override
//! access = "read_only"
//! schema = { type = "object", properties = {} }
//! order = 200
//! ```
//!
//! The host scans the directory, builds an immutable [`HostSnapshot`], and swaps it
//! atomically; a polling watcher reloads on manifest/entry changes. Old generations
//! stay alive through their `Arc`s until in-flight calls finish, so a library or
//! sidecar is never torn down mid-call.
//!
//! Sidecar protocol (one JSON object per line over stdin/stdout):
//! - request:  `{"id":1,"method":"call_tool","params":{"tool":"<id>","args":{...},"context":{...}}}`
//! - response: `{"id":1,"result":{...}}` or `{"id":1,"error":"..."}`
//! - while handling a call the sidecar may emit host-capability requests on stdout, e.g.
//!   `{"id":"h1","method":"host.shell","params":{"shell_id":"s1","op":{"file_list":{"path":"/opt"}}}}`;
//!   the host runs the operation on the target shell session (`HostShellExecutor`) and
//!   writes `{"id":"h1","result":<OperationResult>}` (or `{"id":"h1","error":"..."}`) back
//!   on the sidecar's stdin before reading the final response.
//!
//! Native cdylib ABI (`kind = "native"`):
//! - `extern "C" fn ws_plugin_api_version() -> u32` (must equal [`PLUGIN_API_VERSION`])
//! - `extern "C" fn ws_plugin_call(tool: *const c_char, params_json: *const c_char) -> *mut c_char`
//!   where `params_json` is `{"args":{...},"context":{...}}` and the return value is a
//!   NUL-terminated JSON string (`{"ok":...}` is returned as-is).
//! - optional `extern "C" fn ws_plugin_call_v2(tool, params_json, *const WsHostApi) -> *mut c_char`:
//!   preferred when exported; receives [`WsHostApi`] with `shell_exec` / `host_free`
//!   callbacks so the plugin can run shell operations on the target session.
//! - `extern "C" fn ws_plugin_free(ptr: *mut c_char)`
//! - See `examples/plugins/oa-config-decrypt/` for a complete hot-loadable Rust native
//!   plugin using `host.shell` to scan/read/decrypt target config files.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CStr, CString};
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use std::os::raw::{c_char, c_void};

use ws_core::{Result, WsError};
use ws_family::FamilyId;
use ws_shell::{Operation, OperationResult};

use crate::registry::AccessMode;

pub const PLUGIN_API_VERSION: u32 = 1;
const MANIFEST_FILE: &str = "plugin.toml";
const STATE_FILE_NAME: &str = "plugins.state.json";

// ---------------------------------------------------------------------------
// Manifest
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RawManifest {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default = "default_api_version")]
    api_version: u32,
    #[serde(default)]
    families: Vec<String>,
    #[serde(default)]
    entry: Option<RawEntry>,
    #[serde(default)]
    tools: Vec<RawTool>,
}

fn default_api_version() -> u32 {
    PLUGIN_API_VERSION
}

#[derive(Debug, Deserialize)]
struct RawEntry {
    kind: String,
    #[serde(default)]
    command: Option<Vec<String>>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTool {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default = "default_category")]
    category: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    families: Vec<String>,
    #[serde(default = "default_access")]
    access: String,
    #[serde(default)]
    schema: Option<toml::Value>,
    #[serde(default = "default_tool_order")]
    order: u16,
}

fn default_category() -> String {
    "external".to_string()
}

fn default_access() -> String {
    "read_only".to_string()
}

fn default_tool_order() -> u16 {
    500
}

/// One externally provided tool/plugin entry.
#[derive(Debug, Clone, Serialize)]
pub struct ExternalTool {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    /// Empty = inherits the plugin manifest families (which may itself be empty = all).
    pub families: Vec<String>,
    pub access_mode: AccessMode,
    pub schema: Value,
    pub order: u16,
}

/// A loaded external plugin (manifest + backend).
pub struct LoadedPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: u32,
    pub families: Vec<String>,
    pub source_dir: PathBuf,
    pub kind: &'static str,
    pub tools: Vec<ExternalTool>,
    pub enabled: bool,
    backend: Arc<dyn ExternalBackend>,
}

impl std::fmt::Debug for LoadedPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedPlugin")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("tools", &self.tools.len())
            .finish()
    }
}

impl LoadedPlugin {
    pub fn call_tool(
        &self,
        tool: &str,
        args: &Value,
        context: &Value,
        host: &HostCallCtx,
    ) -> Result<Value> {
        self.backend.call_tool(tool, args, context, host)
    }

    /// Whether this plugin provides tools to the given family (`java`, `csharp`,
    /// `net_core`). A plugin with no `families` applies to every family; a tool with
    /// explicit `families` overrides the plugin-level list.
    pub fn serves_family(&self, tool: &ExternalTool, family: &str) -> bool {
        let list = if tool.families.is_empty() {
            &self.families
        } else {
            &tool.families
        };
        if list.is_empty() {
            return true;
        }
        let want = FamilyId::parse(family);
        list.iter().any(|f| match want {
            Some(want) => FamilyId::parse(f) == Some(want),
            None => f.eq_ignore_ascii_case(family),
        })
    }
}

/// Serializable plugin status for UI / MCP.
#[derive(Debug, Clone, Serialize)]
pub struct PluginInfo {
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

/// A plugin directory that failed to load.
#[derive(Debug, Clone, Serialize)]
pub struct PluginLoadError {
    pub source_dir: String,
    pub error: String,
}

impl PluginLoadError {
    pub fn plugin_id(&self) -> &str {
        Path::new(&self.source_dir)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&self.source_dir)
    }
}

/// A full registry snapshot. Immutable once published; reloads atomically replace it.
#[derive(Clone, Debug, Default)]
pub struct HostSnapshot {
    pub generation: u64,
    pub plugins: Vec<Arc<LoadedPlugin>>,
    pub errors: Vec<PluginLoadError>,
}

// ---------------------------------------------------------------------------
// Host capabilities exposed to external plugins
// ---------------------------------------------------------------------------

/// Host-side capability handed to external plugins: execute a shell operation on a
/// target session (the equivalent of Godzilla jar plugins calling into the shell).
/// Implemented by the desktop backend on top of `ShellSession`.
pub trait HostShellExecutor: Send + Sync {
    fn execute(&self, shell_id: &str, op: Operation) -> Result<OperationResult>;
}

/// Per-call host bridge given to plugin backends.
pub struct HostCallCtx {
    executor: Option<Arc<dyn HostShellExecutor>>,
    default_shell_id: Option<String>,
}

impl HostCallCtx {
    fn from_context(executor: Option<Arc<dyn HostShellExecutor>>, context: &Value) -> Self {
        let default_shell_id = context
            .get("shell_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Self {
            executor,
            default_shell_id,
        }
    }

    fn run_shell(
        &self,
        shell_id: Option<&str>,
        op_val: &Value,
    ) -> std::result::Result<OperationResult, String> {
        let sid = shell_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| self.default_shell_id.clone())
            .ok_or_else(|| {
                "host.shell requires shell_id (in params or tool context)".to_string()
            })?;
        let exec = self
            .executor
            .as_ref()
            .ok_or_else(|| "host shell executor is not available".to_string())?;
        let op: Operation = serde_json::from_value(op_val.clone())
            .map_err(|e| format!("invalid shell operation: {e}"))?;
        exec.execute(&sid, op).map_err(|e| e.to_string())
    }

    /// Handle a sidecar `host.shell` request params:
    /// `{"shell_id": "s1", "op": <Operation json>}` (or `operation` / bare Operation).
    fn handle_host_shell(&self, params: &Value) -> std::result::Result<OperationResult, String> {
        let shell_id = params.get("shell_id").and_then(Value::as_str);
        if let Some(op) = params.get("op").or_else(|| params.get("operation")) {
            self.run_shell(shell_id, op)
        } else {
            self.run_shell(shell_id, params)
        }
    }
}

/// C ABI host table passed to native plugins exporting `ws_plugin_call_v2`.
#[repr(C)]
pub struct WsHostApi {
    pub abi_version: u32,
    pub host_ctx: *mut c_void,
    /// Execute on the target session. `op_json` is an `Operation` JSON value (or an
    /// object with `shell_id`/`op`). Returns a host-allocated JSON string:
    /// `{"result": <OperationResult>}` or `{"error": "..."}`; release with `host_free`.
    pub shell_exec:
        Option<unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> *mut c_char>,
    pub host_free: Option<unsafe extern "C" fn(*mut c_char)>,
}

unsafe extern "C" fn host_shell_exec_cb(
    ctx: *mut c_void,
    shell_id: *const c_char,
    op_json: *const c_char,
) -> *mut c_char {
    let reply = if ctx.is_null() {
        json!({ "error": "host context is null" })
    } else {
        let host = &*(ctx as *const HostCallCtx);
        let sid = if shell_id.is_null() {
            None
        } else {
            CStr::from_ptr(shell_id).to_str().ok()
        };
        let text = if op_json.is_null() {
            "{}"
        } else {
            CStr::from_ptr(op_json).to_str().unwrap_or("{}")
        };
        match serde_json::from_str::<Value>(text) {
            Ok(value) => {
                let result = if value.get("op").is_some() || value.get("operation").is_some() {
                    host.handle_host_shell(&value)
                } else {
                    let sid = value.get("shell_id").and_then(Value::as_str).or(sid);
                    let op_val = value.get("op").unwrap_or(&value);
                    host.run_shell(sid, op_val)
                };
                match result {
                    Ok(res) => json!({ "result": res }),
                    Err(err) => json!({ "error": err }),
                }
            }
            Err(e) => json!({ "error": format!("invalid op json: {e}") }),
        }
    };
    let text = reply.to_string();
    CString::new(text)
        .map(|c| c.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

unsafe extern "C" fn host_free_cb(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

// ---------------------------------------------------------------------------
// Backends
// ---------------------------------------------------------------------------

trait ExternalBackend: Send + Sync {
    fn call_tool(
        &self,
        tool: &str,
        args: &Value,
        context: &Value,
        host: &HostCallCtx,
    ) -> Result<Value>;
    /// Stop any long-lived helper process when this generation is replaced.
    fn shutdown(&self) {}
}

struct SidecarProc {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<ChildStdout>,
}

struct SidecarBackend {
    dir: PathBuf,
    program: String,
    args: Vec<String>,
    proc: Mutex<Option<SidecarProc>>,
    next_id: AtomicU64,
}

impl SidecarBackend {
    fn spawn(&self) -> Result<SidecarProc> {
        let mut child = Command::new(&self.program)
            .args(&self.args)
            .current_dir(&self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                WsError::Session(format!(
                    "failed to start plugin sidecar '{}' in {}: {e}",
                    self.program,
                    self.dir.display()
                ))
            })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| WsError::Session("sidecar stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| WsError::Session("sidecar stdout unavailable".into()))?;
        Ok(SidecarProc {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    fn request(proc: &mut SidecarProc, line: &str, host: &HostCallCtx) -> Result<Value> {
        let write_line = |proc: &mut SidecarProc, body: &str| -> Result<()> {
            proc.stdin
                .write_all(body.as_bytes())
                .and_then(|_| proc.stdin.write_all(b"\n"))
                .and_then(|_| proc.stdin.flush())
                .map_err(|e| WsError::Session(format!("sidecar write failed: {e}")))
        };
        write_line(proc, line)?;
        // Read until the final response arrives; intermediate lines with a `method`
        // are host-capability requests (e.g. `host.shell` to run operations on the target).
        loop {
            let mut response = String::new();
            let n = proc
                .stdout
                .read_line(&mut response)
                .map_err(|e| WsError::Session(format!("sidecar read failed: {e}")))?;
            if n == 0 {
                return Err(WsError::Session("sidecar closed stdout".into()));
            }
            let value: Value = serde_json::from_str(&response)
                .map_err(|e| WsError::Session(format!("invalid sidecar response: {e}")))?;
            let Some(method) = value.get("method").and_then(Value::as_str) else {
                return Ok(value);
            };
            let req_id = value.get("id").cloned().unwrap_or(Value::Null);
            let params = value.get("params").cloned().unwrap_or(Value::Null);
            let reply = match method {
                "host.shell" => match host.handle_host_shell(&params) {
                    Ok(res) => json!({ "id": req_id, "result": res }),
                    Err(err) => json!({ "id": req_id, "error": err }),
                },
                "host.ping" => json!({ "id": req_id, "result": { "pong": true } }),
                other => json!({ "id": req_id, "error": format!("unknown host method: {other}") }),
            };
            write_line(proc, &reply.to_string())?;
        }
    }
}

impl ExternalBackend for SidecarBackend {
    fn call_tool(
        &self,
        tool: &str,
        args: &Value,
        context: &Value,
        host: &HostCallCtx,
    ) -> Result<Value> {
        let mut guard = self.proc.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(self.spawn()?);
        }
        let mut last_err = None;
        for attempt in 0..2 {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
            let request = json!({
                "id": id,
                "method": "call_tool",
                "params": { "tool": tool, "args": args, "context": context },
            });
            let proc = guard.as_mut().expect("sidecar process present");
            match Self::request(proc, &request.to_string(), host) {
                Ok(resp) => {
                    if let Some(err) = resp.get("error") {
                        return Err(WsError::Session(format!("plugin error: {err}")));
                    }
                    return Ok(resp.get("result").cloned().unwrap_or(Value::Null));
                }
                Err(e) => {
                    last_err = Some(e);
                    // Drop the broken process; the next attempt re-spawns it cleanly.
                    if let Some(mut dead) = guard.take() {
                        let _ = dead.child.kill();
                        let _ = dead.child.wait();
                    }
                    if attempt == 1 {
                        break;
                    }
                    *guard = Some(self.spawn()?);
                }
            }
        }
        Err(last_err
            .unwrap_or_else(|| WsError::Session("sidecar call failed without error detail".into())))
    }

    fn shutdown(&self) {
        if let Ok(mut guard) = self.proc.lock() {
            if let Some(mut proc) = guard.take() {
                let _ = proc.child.kill();
                let _ = proc.child.wait();
            }
        }
    }
}

impl Drop for SidecarBackend {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.proc.lock() {
            if let Some(mut proc) = guard.take() {
                let _ = proc.child.kill();
                let _ = proc.child.wait();
            }
        }
    }
}

type NativeCall = unsafe extern "C" fn(
    *const std::os::raw::c_char,
    *const std::os::raw::c_char,
) -> *mut std::os::raw::c_char;
type NativeCallV2 = unsafe extern "C" fn(
    *const std::os::raw::c_char,
    *const std::os::raw::c_char,
    *const WsHostApi,
) -> *mut std::os::raw::c_char;
type NativeFree = unsafe extern "C" fn(*mut std::os::raw::c_char);
type NativeApiVersion = unsafe extern "C" fn() -> u32;

struct NativeBackend {
    // Field order matters for Drop: call/free must be used before the library unloads.
    lib: libloading::Library,
    call: Option<NativeCall>,
    call_v2: Option<NativeCallV2>,
    free: NativeFree,
}

// The function pointers are plain C ABI calls; libloading::Library is Send + Sync.
unsafe impl Send for NativeBackend {}
unsafe impl Sync for NativeBackend {}

impl NativeBackend {
    fn load(path: &Path) -> Result<Self> {
        let lib = unsafe { libloading::Library::new(path) }.map_err(|e| {
            WsError::Validation(format!(
                "failed to load native plugin {}: {e}",
                path.display()
            ))
        })?;
        unsafe {
            let api_version: libloading::Symbol<NativeApiVersion> =
                lib.get(b"ws_plugin_api_version\0").map_err(|e| {
                    WsError::Validation(format!("native plugin missing ws_plugin_api_version: {e}"))
                })?;
            let version = api_version();
            if version != PLUGIN_API_VERSION {
                return Err(WsError::Validation(format!(
                    "native plugin api_version {version} is incompatible with host api_version {PLUGIN_API_VERSION}"
                )));
            }
            let call = lib.get::<NativeCall>(b"ws_plugin_call\0").ok().map(|s| *s);
            let call_v2 = lib
                .get::<NativeCallV2>(b"ws_plugin_call_v2\0")
                .ok()
                .map(|s| *s);
            if call.is_none() && call_v2.is_none() {
                return Err(WsError::Validation(
                    "native plugin missing ws_plugin_call / ws_plugin_call_v2".into(),
                ));
            }
            let free_ptr = lib
                .get::<NativeFree>(b"ws_plugin_free\0")
                .map_err(|e| {
                    WsError::Validation(format!("native plugin missing ws_plugin_free: {e}"))
                })?
                .into_raw();
            Ok(Self {
                lib,
                call,
                call_v2,
                free: *free_ptr,
            })
        }
    }
}

impl ExternalBackend for NativeBackend {
    fn call_tool(
        &self,
        tool: &str,
        args: &Value,
        context: &Value,
        host: &HostCallCtx,
    ) -> Result<Value> {
        let tool_c = CString::new(tool)
            .map_err(|_| WsError::Validation("tool id must not contain NUL".into()))?;
        let payload = json!({ "args": args, "context": context }).to_string();
        let payload_c = CString::new(payload)
            .map_err(|_| WsError::Validation("args must not contain NUL".into()))?;
        let raw = if let Some(call_v2) = self.call_v2 {
            let api = WsHostApi {
                abi_version: PLUGIN_API_VERSION,
                host_ctx: host as *const HostCallCtx as *mut c_void,
                shell_exec: Some(host_shell_exec_cb),
                host_free: Some(host_free_cb),
            };
            unsafe { call_v2(tool_c.as_ptr(), payload_c.as_ptr(), &api) }
        } else if let Some(call) = self.call {
            unsafe { call(tool_c.as_ptr(), payload_c.as_ptr()) }
        } else {
            return Err(WsError::Session("native backend has no call entry".into()));
        };
        if raw.is_null() {
            return Err(WsError::Session(format!(
                "native plugin returned null for {tool}"
            )));
        }
        let text = unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned();
        unsafe { (self.free)(raw) };
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| WsError::Session(format!("invalid native plugin response: {e}")))?;
        if let Some(err) = value.get("error").and_then(|v| v.as_str()) {
            return Err(WsError::Session(format!("plugin error: {err}")));
        }
        Ok(value.get("result").cloned().unwrap_or(value))
    }
}

impl Drop for NativeBackend {
    fn drop(&mut self) {
        // Keep the library mapped until the last backend reference is dropped; Rust
        // unloads the cdylib after this Drop returns.
        let _ = &self.lib;
    }
}

// ---------------------------------------------------------------------------
// Host
// ---------------------------------------------------------------------------

/// Scans a plugins directory, loads manifests/backends, and hot-reloads on change.
pub struct PluginHost {
    dir: PathBuf,
    state_path: PathBuf,
    current: RwLock<Arc<HostSnapshot>>,
    disabled: Mutex<BTreeSet<String>>,
    generation: AtomicU64,
    fingerprint: Mutex<Option<u64>>,
    stop: Arc<AtomicBool>,
    watcher: Mutex<Option<JoinHandle<()>>>,
    shell_executor: RwLock<Option<Arc<dyn HostShellExecutor>>>,
}

/// Default plugins directory (`%APPDATA%\ws-next\plugins` on Windows,
/// `~/.config/ws-next/plugins` elsewhere; overridable with `WSNEXT_PLUGIN_DIR`).
pub fn default_plugins_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("WSNEXT_PLUGIN_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata).join("ws-next").join("plugins");
            }
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home)
                .join(".config")
                .join("ws-next")
                .join("plugins");
        }
    }
    PathBuf::from("plugins")
}

impl PluginHost {
    /// Create a host for `dir` and perform the initial scan.
    pub fn new(dir: impl Into<PathBuf>) -> Arc<Self> {
        let dir = dir.into();
        let state_path = dir
            .parent()
            .map(|p| p.join(STATE_FILE_NAME))
            .unwrap_or_else(|| dir.join(STATE_FILE_NAME));
        let host = Arc::new(Self {
            dir,
            state_path,
            current: RwLock::new(Arc::new(HostSnapshot::default())),
            disabled: Mutex::new(BTreeSet::new()),
            generation: AtomicU64::new(0),
            fingerprint: Mutex::new(None),
            stop: Arc::new(AtomicBool::new(false)),
            watcher: Mutex::new(None),
            shell_executor: RwLock::new(None),
        });
        host.load_disabled_state();
        host.refresh();
        host
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Attach the host shell executor used by plugin `host.shell` requests.
    pub fn set_shell_executor(&self, executor: Arc<dyn HostShellExecutor>) {
        *self
            .shell_executor
            .write()
            .unwrap_or_else(|e| e.into_inner()) = Some(executor);
    }

    pub fn snapshot(&self) -> Arc<HostSnapshot> {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn load_disabled_state(&self) {
        let Ok(text) = fs::read_to_string(&self.state_path) else {
            return;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        if let Some(list) = value.get("disabled").and_then(|v| v.as_array()) {
            let mut disabled = self.disabled.lock().unwrap_or_else(|e| e.into_inner());
            for id in list.iter().filter_map(|v| v.as_str()) {
                disabled.insert(id.to_string());
            }
        }
    }

    fn save_disabled_state(&self) {
        let disabled: Vec<String> = self
            .disabled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect();
        let body = json!({ "disabled": disabled }).to_string();
        if let Some(parent) = self.state_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&self.state_path, body);
    }

    /// Re-scan the plugins directory and atomically publish a new snapshot.
    pub fn refresh(&self) -> Arc<HostSnapshot> {
        let fingerprint = self.compute_fingerprint();
        let disabled = self
            .disabled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut plugins: Vec<Arc<LoadedPlugin>> = Vec::new();
        let mut errors: Vec<PluginLoadError> = Vec::new();

        if let Ok(entries) = fs::read_dir(&self.dir) {
            let mut dirs: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_dir())
                .collect();
            dirs.sort();
            for plugin_dir in dirs {
                let manifest_path = plugin_dir.join(MANIFEST_FILE);
                if !manifest_path.is_file() {
                    continue;
                }
                match load_plugin(&plugin_dir, &manifest_path, &disabled) {
                    Ok(plugin) => plugins.push(Arc::new(plugin)),
                    Err(e) => errors.push(PluginLoadError {
                        source_dir: plugin_dir.display().to_string(),
                        error: e.to_string(),
                    }),
                }
            }
        }

        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let snapshot = Arc::new(HostSnapshot {
            generation,
            plugins,
            errors,
        });
        let old = self
            .current
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = snapshot.clone();
        // Retire replaced generations: stop their sidecar processes immediately so
        // plugin directories can be deleted/replaced on Windows. Native libraries are
        // unloaded when the last Arc to the old generation drops.
        for old_plugin in &old.plugins {
            let retained = snapshot.plugins.iter().any(|p| Arc::ptr_eq(p, old_plugin));
            if !retained {
                old_plugin.backend.shutdown();
            }
        }
        *self.fingerprint.lock().unwrap_or_else(|e| e.into_inner()) = Some(fingerprint);
        snapshot
    }

    /// Reload only when the directory fingerprint changed. Returns `true` if reloaded.
    pub fn poll_if_changed(&self) -> bool {
        let fingerprint = self.compute_fingerprint();
        let unchanged = self
            .fingerprint
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(|f| f == fingerprint)
            .unwrap_or(false);
        if unchanged {
            return false;
        }
        self.refresh();
        true
    }

    /// Start the background polling watcher (no-op if already running).
    pub fn start_watcher(self: &Arc<Self>, interval: Duration) {
        let mut guard = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_some() {
            return;
        }
        let host = Arc::downgrade(self);
        let stop = self.stop.clone();
        let handle = std::thread::Builder::new()
            .name("ws-plugin-watcher".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(interval);
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Some(host) = host.upgrade() {
                        host.poll_if_changed();
                    } else {
                        break;
                    }
                }
            })
            .ok();
        *guard = handle;
    }

    pub fn stop_watcher(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self
            .watcher
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }

    /// Enable or disable a plugin (persisted to the state file, effective after refresh).
    pub fn set_enabled(&self, plugin_id: &str, enabled: bool) -> Result<()> {
        let exists = self.snapshot().plugins.iter().any(|p| p.id == plugin_id)
            || self
                .snapshot()
                .errors
                .iter()
                .any(|e| e.plugin_id() == plugin_id);
        if !exists {
            return Err(WsError::NotFound(format!(
                "external plugin not found: {plugin_id}"
            )));
        }
        {
            let mut disabled = self.disabled.lock().unwrap_or_else(|e| e.into_inner());
            if enabled {
                disabled.remove(plugin_id);
            } else {
                disabled.insert(plugin_id.to_string());
            }
        }
        self.save_disabled_state();
        self.refresh();
        Ok(())
    }

    /// List all loaded plugins and load errors.
    pub fn list_plugins(&self) -> (Vec<PluginInfo>, Vec<PluginLoadError>) {
        let snapshot = self.snapshot();
        let mut list: Vec<PluginInfo> = snapshot
            .plugins
            .iter()
            .map(|p| PluginInfo {
                id: p.id.clone(),
                name: p.name.clone(),
                version: p.version.clone(),
                api_version: p.api_version,
                kind: p.kind.to_string(),
                families: p.families.clone(),
                source_dir: p.source_dir.display().to_string(),
                enabled: p.enabled,
                status: if p.enabled { "loaded" } else { "disabled" }.to_string(),
                error: None,
                tool_count: p.tools.len(),
                generation: snapshot.generation,
            })
            .collect();
        for err in &snapshot.errors {
            list.push(PluginInfo {
                id: err.plugin_id().to_string(),
                name: err.plugin_id().to_string(),
                version: String::new(),
                api_version: 0,
                kind: String::new(),
                families: Vec::new(),
                source_dir: err.source_dir.clone(),
                enabled: true,
                status: "error".to_string(),
                error: Some(err.error.clone()),
                tool_count: 0,
                generation: snapshot.generation,
            });
        }
        list.sort_by(|a, b| a.id.cmp(&b.id));
        (list, snapshot.errors.clone())
    }

    /// Tools contributed by enabled external plugins for a runtime family.
    pub fn tools_for_family(&self, family: &str) -> Vec<(Arc<LoadedPlugin>, ExternalTool)> {
        let snapshot = self.snapshot();
        let mut out = Vec::new();
        for plugin in &snapshot.plugins {
            if !plugin.enabled {
                continue;
            }
            for tool in &plugin.tools {
                if plugin.serves_family(tool, family) {
                    out.push((plugin.clone(), tool.clone()));
                }
            }
        }
        out.sort_by(|a, b| a.1.order.cmp(&b.1.order).then_with(|| a.1.id.cmp(&b.1.id)));
        out
    }

    /// All tools from enabled external plugins across families.
    pub fn all_tools(&self) -> Vec<(Arc<LoadedPlugin>, ExternalTool)> {
        let snapshot = self.snapshot();
        let mut out = Vec::new();
        for plugin in &snapshot.plugins {
            if !plugin.enabled {
                continue;
            }
            for tool in &plugin.tools {
                out.push((plugin.clone(), tool.clone()));
            }
        }
        out.sort_by(|a, b| a.1.order.cmp(&b.1.order).then_with(|| a.1.id.cmp(&b.1.id)));
        out
    }

    pub fn find_tool(&self, tool_id: &str) -> Option<(Arc<LoadedPlugin>, ExternalTool)> {
        let snapshot = self.snapshot();
        for plugin in &snapshot.plugins {
            if !plugin.enabled {
                continue;
            }
            if let Some(tool) = plugin.tools.iter().find(|t| t.id == tool_id) {
                return Some((plugin.clone(), tool.clone()));
            }
        }
        None
    }

    /// Invoke an external tool by id with JSON arguments and an optional context blob
    /// (e.g. shell id / runtime family).
    pub fn invoke_tool(&self, tool_id: &str, args: Value, context: Value) -> Result<Value> {
        let (plugin, _tool) = self
            .find_tool(tool_id)
            .ok_or_else(|| WsError::NotFound(format!("external tool not found: {tool_id}")))?;
        let args = if args.is_null() { json!({}) } else { args };
        let context = if context.is_null() {
            json!({})
        } else {
            context
        };
        let executor = self
            .shell_executor
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let host = HostCallCtx::from_context(executor, &context);
        plugin.call_tool(tool_id, &args, &context, &host)
    }

    fn compute_fingerprint(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        if let Ok(entries) = fs::read_dir(&self.dir) {
            let mut dirs: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_dir())
                .collect();
            dirs.sort();
            for dir in dirs {
                dir.hash(&mut hasher);
                let manifest = dir.join(MANIFEST_FILE);
                match fs::read(&manifest) {
                    Ok(bytes) => {
                        bytes.hash(&mut hasher);
                    }
                    Err(_) => {
                        "missing".hash(&mut hasher);
                    }
                }
                // Include entry file metadata so replacing a DLL/binary triggers reload.
                if let Ok(entries) = fs::read_dir(&dir) {
                    let mut files: Vec<PathBuf> = entries
                        .filter_map(|e| e.ok().map(|e| e.path()))
                        .filter(|p| p.is_file() && p.file_name() != Some(MANIFEST_FILE.as_ref()))
                        .collect();
                    files.sort();
                    for file in files {
                        file.hash(&mut hasher);
                        if let Ok(meta) = fs::metadata(&file) {
                            meta.len().hash(&mut hasher);
                            if let Ok(modified) = meta.modified() {
                                if let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH) {
                                    dur.as_nanos().hash(&mut hasher);
                                }
                            }
                        }
                    }
                }
            }
        }
        hasher.finish()
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self
            .watcher
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = handle.join();
        }
    }
}

fn normalize_family_list(raw: &[String]) -> Vec<String> {
    raw.iter()
        .map(|s| match FamilyId::parse(s) {
            Some(id) => id.as_str().to_string(),
            None => s.trim().to_ascii_lowercase(),
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn load_plugin(
    dir: &Path,
    manifest_path: &Path,
    disabled: &BTreeSet<String>,
) -> Result<LoadedPlugin> {
    let text = fs::read_to_string(manifest_path)
        .map_err(|e| WsError::Validation(format!("read {}: {e}", manifest_path.display())))?;
    let raw: RawManifest = toml::from_str(&text)
        .map_err(|e| WsError::Validation(format!("parse {}: {e}", manifest_path.display())))?;
    let id = raw.id.trim().to_string();
    if id.is_empty() {
        return Err(WsError::Validation("manifest id cannot be empty".into()));
    }
    if raw.api_version != PLUGIN_API_VERSION {
        return Err(WsError::Validation(format!(
            "plugin '{}' api_version {} is incompatible with host api_version {}",
            id, raw.api_version, PLUGIN_API_VERSION
        )));
    }
    let entry = raw
        .entry
        .as_ref()
        .ok_or_else(|| WsError::Validation(format!("plugin '{}' has no [entry]", id)))?;
    let (backend, kind): (Arc<dyn ExternalBackend>, &'static str) = match entry.kind.as_str() {
        "sidecar" => {
            let (program, args) = if let Some(cmd) = &entry.command {
                let mut iter = cmd.iter().filter(|s| !s.trim().is_empty());
                let program = iter.next().cloned().ok_or_else(|| {
                    WsError::Validation("sidecar entry.command cannot be empty".into())
                })?;
                (program, iter.cloned().collect::<Vec<_>>())
            } else if let Some(path) = &entry.path {
                (dir.join(path).display().to_string(), Vec::new())
            } else {
                return Err(WsError::Validation(
                    "sidecar entry requires command or path".into(),
                ));
            };
            // Resolve a relative path against the plugin dir so existence can be validated.
            // A bare command name (e.g. "python") is resolved via PATH at spawn time.
            let has_separator = program.contains('/') || program.contains('\\');
            let resolved = if has_separator {
                let p = Path::new(&program);
                if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    dir.join(p)
                }
            } else {
                PathBuf::from(&program)
            };
            if has_separator && !resolved.exists() {
                return Err(WsError::Validation(format!(
                    "sidecar program not found: {}",
                    resolved.display()
                )));
            }
            let program_final = if has_separator {
                resolved.display().to_string()
            } else {
                program
            };
            (
                Arc::new(SidecarBackend {
                    dir: dir.to_path_buf(),
                    program: program_final,
                    args,
                    proc: Mutex::new(None),
                    next_id: AtomicU64::new(0),
                }),
                "sidecar",
            )
        }
        "native" => {
            let rel = entry
                .path
                .as_deref()
                .ok_or_else(|| WsError::Validation("native entry requires path".into()))?;
            let lib_path = if Path::new(rel).is_absolute() {
                PathBuf::from(rel)
            } else {
                dir.join(rel)
            };
            if !lib_path.is_file() {
                return Err(WsError::Validation(format!(
                    "native plugin library not found: {}",
                    lib_path.display()
                )));
            }
            let backend = NativeBackend::load(&lib_path)?;
            (Arc::new(backend), "native")
        }
        other => {
            return Err(WsError::Validation(format!(
                "unsupported entry kind '{other}' (expected sidecar or native)"
            )));
        }
    };

    let mut tools = Vec::with_capacity(raw.tools.len());
    for t in raw.tools {
        let access_mode = match t.access.to_ascii_lowercase().as_str() {
            "read_only" | "readonly" | "read" => AccessMode::ReadOnly,
            "mutating" | "write" | "mutate" => AccessMode::Mutating,
            other => {
                return Err(WsError::Validation(format!(
                    "tool '{}' has invalid access mode '{other}'",
                    t.id
                )));
            }
        };
        let schema = match t.schema {
            Some(v) => serde_json::to_value(v)
                .map_err(|e| WsError::Validation(format!("tool '{}' invalid schema: {e}", t.id)))?,
            None => json!({ "type": "object", "properties": {} }),
        };
        tools.push(ExternalTool {
            id: t.id,
            name: if t.name.trim().is_empty() {
                String::new()
            } else {
                t.name
            },
            category: t.category,
            description: t.description,
            families: normalize_family_list(&t.families),
            access_mode,
            schema,
            order: t.order,
        });
    }
    for tool in &mut tools {
        if tool.name.is_empty() {
            tool.name = tool.id.clone();
        }
    }
    let mut seen = BTreeMap::new();
    for tool in &tools {
        if tool.id.trim().is_empty() {
            return Err(WsError::Validation(format!(
                "plugin '{}' has a tool with empty id",
                id
            )));
        }
        if seen.insert(tool.id.clone(), ()).is_some() {
            return Err(WsError::Validation(format!(
                "plugin '{}' has duplicate tool id '{}'",
                id, tool.id
            )));
        }
    }

    Ok(LoadedPlugin {
        id: id.clone(),
        name: if raw.name.trim().is_empty() {
            id.clone()
        } else {
            raw.name
        },
        version: if raw.version.trim().is_empty() {
            "0.0.0".into()
        } else {
            raw.version
        },
        api_version: raw.api_version,
        families: normalize_family_list(&raw.families),
        source_dir: dir.to_path_buf(),
        kind,
        tools,
        enabled: !disabled.contains(&id),
        backend,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("ws-plugin-ext-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_manifest_and_filters_by_family() {
        let root = temp_dir("fam");
        let plugins = root.join("plugins");
        let pdir = plugins.join("acme");
        fs::create_dir_all(&pdir).unwrap();
        fs::write(
            pdir.join("plugin.toml"),
            r#"
id = "acme.tools"
name = "Acme Tools"
version = "1.2.3"
api_version = 1
families = ["java", "net_core"]

[entry]
kind = "sidecar"
command = ["nonexistent-sidecar-binary"]

[[tools]]
id = "acme.netcore_only"
name = "NC only"
families = ["net_core"]
schema = { type = "object", properties = { who = { type = "string" } } }

[[tools]]
id = "acme.shared"
name = "Shared"
access = "mutating"
order = 10
"#,
        )
        .unwrap();
        let host = PluginHost::new(&plugins);
        let snap = host.snapshot();
        assert_eq!(snap.plugins.len(), 1, "errors: {:?}", snap.errors);
        let p = &snap.plugins[0];
        assert_eq!(p.id, "acme.tools");
        assert_eq!(p.version, "1.2.3");
        assert_eq!(p.kind, "sidecar");
        assert_eq!(p.tools.len(), 2);
        let nc = host.tools_for_family("net_core");
        assert_eq!(nc.len(), 2);
        let java = host.tools_for_family("java");
        assert_eq!(java.len(), 1);
        assert_eq!(java[0].1.id, "acme.shared");
        let csharp = host.tools_for_family("csharp");
        assert!(csharp.is_empty());
        // order sorts acme.shared before acme.netcore_only
        assert_eq!(nc[0].1.id, "acme.shared");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn invalid_manifests_become_errors_not_fatal() {
        let root = temp_dir("bad");
        let bad_dir = root.join("plugins").join("broken");
        let good_dir = root.join("plugins").join("good");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::create_dir_all(&good_dir).unwrap();
        fs::write(
            bad_dir.join("plugin.toml"),
            "id = \"x\"\napi_version = 99\n",
        )
        .unwrap();
        fs::write(
            good_dir.join("plugin.toml"),
            "id = \"good\"\nname = \"Good\"\napi_version = 1\n[entry]\nkind = \"sidecar\"\ncommand = [\"bin\"]\n[[tools]]\nid = \"good.t\"\n",
        )
        .unwrap();
        let host = PluginHost::new(root.join("plugins"));
        let (list, errors) = host.list_plugins();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].error.contains("api_version"));
        assert_eq!(list.len(), 2);
        assert!(list.iter().any(|p| p.id == "good" && p.status == "loaded"));
        assert!(list.iter().any(|p| p.status == "error"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hot_reload_adds_and_removes_plugins_and_persists_disable() {
        let root = temp_dir("hot");
        let plugins = root.join("plugins");
        let pdir = plugins.join("dyn");
        fs::create_dir_all(&pdir).unwrap();
        let manifest = |extra_tool: bool| {
            format!(
                "id = \"dyn\"\nname = \"Dynamic\"\napi_version = 1\n[entry]\nkind = \"sidecar\"\ncommand = [\"bin\"]\n[[tools]]\nid = \"dyn.a\"\n{}",
                if extra_tool {
                    "[[tools]]\nid = \"dyn.b\"\n"
                } else {
                    ""
                }
            )
        };
        fs::write(pdir.join("plugin.toml"), manifest(false)).unwrap();
        let host = PluginHost::new(&plugins);
        assert_eq!(host.snapshot().generation, 1);
        assert!(host.find_tool("dyn.b").is_none());
        // No change -> no reload.
        assert!(!host.poll_if_changed());
        // Add a tool -> watcher poll reloads atomically.
        fs::write(pdir.join("plugin.toml"), manifest(true)).unwrap();
        assert!(host.poll_if_changed());
        assert_eq!(host.snapshot().generation, 2);
        assert!(host.find_tool("dyn.b").is_some());
        // Disable persists across host instances.
        host.set_enabled("dyn", false).unwrap();
        assert!(host.find_tool("dyn.a").is_none());
        let host2 = PluginHost::new(&plugins);
        assert!(host2.find_tool("dyn.a").is_none());
        host2.set_enabled("dyn", true).unwrap();
        assert!(host2.find_tool("dyn.a").is_some());
        // Remove plugin dir -> reload drops it.
        fs::remove_dir_all(&pdir).unwrap();
        assert!(host2.poll_if_changed());
        assert!(host2.snapshot().plugins.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn native_entry_validation() {
        let root = temp_dir("native");
        let pdir = root.join("plugins").join("nat");
        fs::create_dir_all(&pdir).unwrap();
        fs::write(
            pdir.join("plugin.toml"),
            "id = \"nat\"\napi_version = 1\n[entry]\nkind = \"native\"\npath = \"missing.dll\"\n",
        )
        .unwrap();
        let host = PluginHost::new(root.join("plugins"));
        let (_list, errors) = host.list_plugins();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].error.contains("not found"));
        let _ = fs::remove_dir_all(&root);
    }
}
