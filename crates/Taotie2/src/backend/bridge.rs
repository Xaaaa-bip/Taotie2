//! Async Tokio <-> GUI bridge (`BackendHandle`, `PendingResult<T>`, and command queue).

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dashmap::DashMap;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use ws_core::crypto::{collect_machine_code, SecretBox};
use ws_core::model::ShellProfile;
use ws_generator::GeneratorService;
use ws_plugin::{PluginRegistry, TaskManager};
use ws_shell::{build_session, SessionManager, ShellSession};
use ws_storage::Storage;
use ws_traffic::C2Profile;

use cpui::Waker;

use crate::backend::auth::{self, AuthManager};
use crate::backend::ops::{RepeaterManager, TerminalManager};
use crate::backend::tunnels::TunnelManager;
use crate::backend::types::*;
use crate::backend::{files, generator, mcp, plugins, profiles, shells, system, tunnels};

const MAX_EVENT_QUEUE: usize = 512;

/// Non-blocking handle to an in-flight backend operation.
pub struct PendingResult<T> {
    rx: oneshot::Receiver<BackendResult<T>>,
}

impl<T> PendingResult<T> {
    /// Non-blocking poll for UI render frames.
    pub fn try_recv(&mut self) -> Option<BackendResult<T>> {
        match self.rx.try_recv() {
            Ok(res) => Some(res),
            Err(oneshot::error::TryRecvError::Empty) => None,
            Err(oneshot::error::TryRecvError::Closed) => {
                Some(Err(BackendError::Internal("backend task dropped".into())))
            }
        }
    }

    /// Helper for `Option<PendingResult<T>>` slots in UI state: polls and clears slot when ready.
    pub fn poll_slot(slot: &mut Option<Self>) -> Option<BackendResult<T>> {
        let res = slot.as_mut()?.try_recv()?;
        *slot = None;
        Some(res)
    }

    /// Blocking wait for tests or non-UI callers. Never call inside `eframe::App::update`.
    pub fn wait_blocking(self) -> BackendResult<T> {
        self.rx
            .blocking_recv()
            .unwrap_or_else(|_| Err(BackendError::Internal("backend task dropped".into())))
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Default data location: portable layout in the current working directory
/// (`./data.db`, `./plugins/`, `./mcp-config.json`), so the app keeps its data next to the exe.
pub fn default_data_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Internal runtime state shared across Tokio worker tasks.
pub(crate) struct BackendCore {
    pub(crate) data_dir: PathBuf,
    pub(crate) db_path: PathBuf,
    pub(crate) machine_code: String,
    pub(crate) storage: Mutex<Storage>,
    pub(crate) vault: SecretBox,
    pub(crate) sessions: Arc<SessionManager>,
    pub(crate) plugins: PluginRegistry,
    pub(crate) tasks: TaskManager,
    pub(crate) generator: Mutex<GeneratorService>,
    pub(crate) started: Instant,
    pub(crate) version: &'static str,
    pub(crate) repaint_waker: Mutex<Option<Waker>>,
    pub(crate) events: Mutex<VecDeque<BackendEvent>>,
    pub(crate) transfers: DashMap<String, FileTransferRecord>,
    pub(crate) transfer_cancels: DashMap<String, Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) auth: AuthManager,
    pub(crate) terminals: TerminalManager,
    pub(crate) repeater: RepeaterManager,
    pub(crate) tunnels: TunnelManager,
    pub(crate) mcp: Mutex<mcp::McpState>,
    pub(crate) plugin_host: Arc<ws_plugin::PluginHost>,
}

impl BackendCore {
    pub(crate) fn request_repaint(&self) {
        if let Ok(guard) = self.repaint_waker.lock() {
            if let Some(waker) = guard.as_ref() {
                waker.wake();
            }
        }
    }

    pub(crate) fn emit(&self, ev: BackendEvent) {
        if let Ok(mut q) = self.events.lock() {
            if q.len() >= MAX_EVENT_QUEUE {
                q.pop_front();
            }
            q.push_back(ev);
        }
        self.request_repaint();
    }

    pub(crate) fn audit(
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

    /// Resolve a stored or built-in C2 profile by name.
    pub(crate) fn c2_profile_by_name(&self, name: &str) -> BackendResult<Arc<C2Profile>> {
        let name = name.trim();
        if name.is_empty() {
            return Err(BackendError::Validation("c2 profile name is empty".into()));
        }
        let st = self
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        let body = st.get_c2_profile(name).ok().flatten().or_else(|| {
            crate::backend::profiles::sample_profiles()
                .into_iter()
                .find(|p| p.name == name)
                .map(|p| p.body)
        });
        match body {
            Some(body) => C2Profile::parse(name, &body)
                .map(Arc::new)
                .map_err(|e| BackendError::Validation(format!("c2 profile {name}: {e}"))),
            None => Err(BackendError::NotFound(format!(
                "c2 profile not found: {name}"
            ))),
        }
    }

    /// Load the stored shell profile (plaintext auth) and its bound C2 profile, if any.
    pub(crate) fn shell_profile_and_c2(
        &self,
        id: &str,
    ) -> BackendResult<(ws_core::model::ShellProfile, Option<Arc<C2Profile>>)> {
        let st = self
            .storage
            .lock()
            .map_err(|_| BackendError::Internal("storage lock poisoned".into()))?;
        let profile = st
            .get_shell(id, &self.vault)?
            .ok_or_else(|| BackendError::NotFound(format!("shell not found: {id}")))?;
        drop(st);
        let c2 = if !profile.c2_profile.trim().is_empty() {
            Some(self.c2_profile_by_name(profile.c2_profile.trim())?)
        } else {
            // 兼容旧记录：未绑定流量配置时退回旧版 cryption codec 直连路径。
            None
        };
        Ok((profile, c2))
    }

    #[allow(dead_code)]
    pub(crate) fn session(&self, id: &str) -> BackendResult<Arc<ShellSession>> {
        if let Some(s) = self.sessions.get(id) {
            return Ok(s);
        }
        let (profile, c2) = self.shell_profile_and_c2(id)?;
        let session = Arc::new(build_session(profile, c2)?);
        self.sessions.insert(session.clone());
        Ok(session)
    }
}

enum BackendCommand {
    AuthStatus(oneshot::Sender<BackendResult<LocalAuthStatus>>),
    Login {
        username: String,
        password: String,
        tx: oneshot::Sender<BackendResult<AuthLoginResponse>>,
    },
    Logout(oneshot::Sender<BackendResult<()>>),
    CurrentUser(oneshot::Sender<BackendResult<AuthUser>>),
    ListUsers(oneshot::Sender<BackendResult<Vec<AuthUser>>>),
    RegisterUser {
        username: String,
        password: String,
        role: String,
        tx: oneshot::Sender<BackendResult<AuthUser>>,
    },
    SetUserEnabled {
        username: String,
        role: String,
        enabled: bool,
        tx: oneshot::Sender<BackendResult<AuthUser>>,
    },
    ChangePassword {
        username: String,
        new_password: String,
        old_password: Option<String>,
        tx: oneshot::Sender<BackendResult<()>>,
    },

    ListShells(oneshot::Sender<BackendResult<Vec<PublicShellProfile>>>),
    GetShell {
        id: String,
        tx: oneshot::Sender<BackendResult<PublicShellProfile>>,
    },
    GetShellFull {
        id: String,
        tx: oneshot::Sender<BackendResult<ShellProfile>>,
    },
    UpdateShellEncoding {
        shell_id: String,
        encoding: ws_core::model::TextEncoding,
        tx: oneshot::Sender<BackendResult<PublicShellProfile>>,
    },
    ShareShellLink {
        id: String,
        tx: oneshot::Sender<BackendResult<String>>,
    },
    ImportShellLink {
        link: String,
        tx: oneshot::Sender<BackendResult<ShellProfile>>,
    },
    SaveShell {
        profile: Box<ShellProfile>,
        tx: oneshot::Sender<BackendResult<PublicShellProfile>>,
    },
    DeleteShell {
        id: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    TestShell {
        id: String,
        tx: oneshot::Sender<BackendResult<ShellTestResult>>,
    },
    TestShellProfile {
        profile: Box<ShellProfile>,
        tx: oneshot::Sender<BackendResult<ShellTestResult>>,
    },
    CloseShell {
        id: String,
        tx: oneshot::Sender<BackendResult<bool>>,
    },
    GetNote {
        id: String,
        tx: oneshot::Sender<BackendResult<String>>,
    },
    SaveNote {
        id: String,
        note: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },

    ExecCmd {
        id: String,
        command: String,
        tx: oneshot::Sender<BackendResult<CmdExecResult>>,
    },
    ShellInfo {
        id: String,
        tx: oneshot::Sender<BackendResult<BasicInfo>>,
    },
    ShellNetstat {
        id: String,
        tx: oneshot::Sender<BackendResult<String>>,
    },
    InvokeModule {
        id: String,
        module: String,
        params: Value,
        tx: oneshot::Sender<BackendResult<Value>>,
    },
    MemshellInjectProfile {
        id: String,
        url_pattern: String,
        filter_name: String,
        c2_profile: String,
        tx: oneshot::Sender<BackendResult<Value>>,
    },
    MemshellCreateTarget {
        shell_id: String,
        url_pattern: String,
        filter_name: String,
        c2_profile: String,
        tx: oneshot::Sender<BackendResult<PublicShellProfile>>,
    },
    TerminalCreate {
        shell_id: String,
        program: Option<String>,
        workdir: Option<String>,
        cols: u16,
        rows: u16,
        tx: oneshot::Sender<BackendResult<TerminalSessionInfo>>,
    },
    TerminalInput {
        terminal_id: String,
        data: String,
        tx: oneshot::Sender<BackendResult<TerminalPollResult>>,
    },
    TerminalInterrupt {
        terminal_id: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    TerminalResize {
        terminal_id: String,
        cols: u16,
        rows: u16,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    TerminalPoll {
        terminal_id: String,
        tx: oneshot::Sender<BackendResult<TerminalPollResult>>,
    },
    TerminalClose {
        terminal_id: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    TerminalList {
        shell_id: Option<String>,
        tx: oneshot::Sender<BackendResult<Vec<TerminalSessionInfo>>>,
    },
    TerminalHistory {
        terminal_id: String,
        tx: oneshot::Sender<BackendResult<Vec<String>>>,
    },
    RepeaterSend {
        req: RepeaterRequest,
        tx: oneshot::Sender<BackendResult<RepeaterResponse>>,
    },
    RepeaterHistory {
        shell_id: Option<String>,
        tx: oneshot::Sender<BackendResult<Vec<RepeaterHistoryEntry>>>,
    },
    RepeaterClearHistory {
        shell_id: Option<String>,
        tx: oneshot::Sender<BackendResult<()>>,
    },

    ListFiles {
        id: String,
        path: String,
        tx: oneshot::Sender<BackendResult<Vec<FileEntry>>>,
    },
    ReadFile {
        id: String,
        path: String,
        tx: oneshot::Sender<BackendResult<FileReadResult>>,
    },
    WriteFile {
        id: String,
        path: String,
        data: Vec<u8>,
        tx: oneshot::Sender<BackendResult<usize>>,
    },
    UploadFile {
        input: UploadInput,
        tx: oneshot::Sender<BackendResult<FileTransferRecord>>,
    },
    DownloadFile {
        id: String,
        remote_path: String,
        save_to: Option<PathBuf>,
        tx: oneshot::Sender<BackendResult<FileDownloadResult>>,
    },
    Mkdir {
        id: String,
        path: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    DeleteFile {
        id: String,
        path: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    SetFileAttr {
        id: String,
        path: String,
        attr_type: String,
        attr: String,
        tx: oneshot::Sender<BackendResult<Value>>,
    },
    ListTransfers(oneshot::Sender<BackendResult<Vec<FileTransferRecord>>>),
    CancelTransfer {
        transfer_id: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    ZipList {
        shell_id: String,
        archive_path: String,
        tx: oneshot::Sender<BackendResult<Value>>,
    },
    ZipCompress {
        shell_id: String,
        source_path: String,
        archive_path: String,
        compression_level: u8,
        tx: oneshot::Sender<BackendResult<Value>>,
    },
    ZipExtract {
        shell_id: String,
        archive_path: String,
        dest_path: String,
        tx: oneshot::Sender<BackendResult<Value>>,
    },

    ListPlugins(oneshot::Sender<BackendResult<Vec<PluginMeta>>>),
    ExecutePlugin {
        shell_id: String,
        plugin_id: String,
        params: Value,
        tx: oneshot::Sender<BackendResult<PluginExecuteResponse>>,
    },
    ListTasks(oneshot::Sender<BackendResult<Vec<TaskStatus>>>),
    GetTaskStatus {
        task_id: String,
        tx: oneshot::Sender<BackendResult<TaskStatus>>,
    },
    GetTaskPage {
        task_id: String,
        page: usize,
        tx: oneshot::Sender<BackendResult<TaskPage>>,
    },
    CancelTask {
        task_id: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    EvictTasks(oneshot::Sender<BackendResult<usize>>),

    GeneratorCatalog(oneshot::Sender<BackendResult<GeneratorCatalog>>),
    GetTemplateSource {
        name: String,
        tx: oneshot::Sender<BackendResult<Vec<u8>>>,
    },
    ListProcessors {
        extension: Option<String>,
        tx: oneshot::Sender<BackendResult<Vec<String>>>,
    },
    RegisterTemplate {
        name: String,
        data: Vec<u8>,
        tx: oneshot::Sender<BackendResult<RegisterTemplateResult>>,
    },
    GeneratePayload {
        req: GeneratePayloadRequest,
        tx: oneshot::Sender<BackendResult<GeneratePayloadResponse>>,
    },
    SaveGeneratedFile {
        path: PathBuf,
        data: Vec<u8>,
        tx: oneshot::Sender<BackendResult<usize>>,
    },

    ListC2Profiles(oneshot::Sender<BackendResult<Vec<String>>>),
    ListAvailableC2Profiles(oneshot::Sender<BackendResult<Vec<String>>>),
    GetC2Profile {
        name: String,
        tx: oneshot::Sender<BackendResult<C2ProfileDoc>>,
    },
    ValidateC2Profile {
        name: String,
        body: String,
        tx: oneshot::Sender<BackendResult<C2ProfileSummary>>,
    },
    SaveC2Profile {
        name: String,
        body: String,
        tx: oneshot::Sender<BackendResult<C2ProfileSummary>>,
    },
    DeleteC2Profile {
        name: String,
        tx: oneshot::Sender<BackendResult<bool>>,
    },

    ListTunnels {
        shell_id: Option<String>,
        tx: oneshot::Sender<BackendResult<Vec<TunnelRecord>>>,
    },
    CreateTunnel {
        req: Box<CreateTunnelInput>,
        tx: oneshot::Sender<BackendResult<TunnelRecord>>,
    },
    StartTunnel {
        tunnel_id: String,
        tx: oneshot::Sender<BackendResult<TunnelRecord>>,
    },
    StopTunnel {
        tunnel_id: String,
        tx: oneshot::Sender<BackendResult<TunnelRecord>>,
    },
    DeleteTunnel {
        tunnel_id: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    ListTunnelLogs {
        tunnel_id: Option<String>,
        tx: oneshot::Sender<BackendResult<Vec<TunnelLogEntry>>>,
    },

    Health(oneshot::Sender<BackendResult<HealthResponse>>),
    GetSetting {
        key: String,
        tx: oneshot::Sender<BackendResult<Option<String>>>,
    },
    SetSetting {
        key: String,
        value: String,
        tx: oneshot::Sender<BackendResult<()>>,
    },
    GetSettingsMany {
        keys: Vec<String>,
        tx: oneshot::Sender<BackendResult<BTreeMap<String, String>>>,
    },
    ListAudit {
        limit: usize,
        tx: oneshot::Sender<BackendResult<Vec<AuditEntry>>>,
    },
    ListAuditForShell {
        shell_id: String,
        limit: usize,
        tx: oneshot::Sender<BackendResult<Vec<AuditEntry>>>,
    },
    McpMetadata(oneshot::Sender<BackendResult<McpMetadataSnapshot>>),
    McpStart {
        bind: String,
        port: u16,
        read_only: bool,
        tx: oneshot::Sender<BackendResult<McpMetadataSnapshot>>,
    },
    McpStop {
        tx: oneshot::Sender<BackendResult<McpMetadataSnapshot>>,
    },
    McpSetReadOnly {
        read_only: bool,
        tx: oneshot::Sender<BackendResult<McpMetadataSnapshot>>,
    },
    McpRegenerateToken {
        tx: oneshot::Sender<BackendResult<McpMetadataSnapshot>>,
    },
    McpGenerateConfig {
        bind: String,
        port: u16,
        read_only: bool,
        tx: oneshot::Sender<BackendResult<McpMetadataSnapshot>>,
    },
    McpSetToolEnabled {
        tool: String,
        enabled: bool,
        tx: oneshot::Sender<BackendResult<McpMetadataSnapshot>>,
    },
    McpGenerateClaudeConfig {
        bind: String,
        port: u16,
        read_only: bool,
        tx: oneshot::Sender<BackendResult<McpClientConfigResult>>,
    },
    McpGenerateCodexConfig {
        bind: String,
        port: u16,
        read_only: bool,
        tx: oneshot::Sender<BackendResult<McpClientConfigResult>>,
    },
    ExternalPluginsList(oneshot::Sender<BackendResult<ExternalPluginsSnapshot>>),
    ExternalPluginsReload(oneshot::Sender<BackendResult<ExternalPluginsSnapshot>>),
    ExternalPluginSetEnabled {
        plugin_id: String,
        enabled: bool,
        tx: oneshot::Sender<BackendResult<ExternalPluginsSnapshot>>,
    },
    ExternalToolInvoke {
        tool_id: String,
        args: Value,
        context: Value,
        tx: oneshot::Sender<BackendResult<Value>>,
    },
    ExternalPluginsOpenDir(oneshot::Sender<BackendResult<String>>),
}

/// Thread-safe handle exposed to the egui frontend. Never blocks the UI thread.
/// Host shell executor bridging external plugins (`host.shell` / `WsHostApi::shell_exec`)
/// onto the backend's target `ShellSession`s.
struct CoreShellExecutor {
    core: std::sync::Weak<BackendCore>,
}

impl ws_plugin::HostShellExecutor for CoreShellExecutor {
    fn execute(
        &self,
        shell_id: &str,
        op: ws_shell::Operation,
    ) -> ws_core::Result<ws_shell::OperationResult> {
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| ws_core::WsError::Session("backend core dropped".into()))?;
        let session = core
            .session(shell_id)
            .map_err(|e| ws_core::WsError::Session(e.to_string()))?;
        let fut = async move { session.execute(op).await };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(|| handle.block_on(fut))
            }
            _ => std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| ws_core::WsError::Session(format!("tokio runtime: {e}")))?;
                rt.block_on(fut)
            })
            .join()
            .map_err(|_| {
                ws_core::WsError::Session("plugin shell executor thread panicked".into())
            })?,
        }
    }
}

/// Create the external plugin host (hot-reload watcher started in the background).
fn init_plugin_host(data_dir: &Path) -> Arc<ws_plugin::PluginHost> {
    let dir = if data_dir == Path::new(":memory:") {
        std::env::temp_dir().join("ws-next-desktop-memory-plugins")
    } else {
        data_dir.join("plugins")
    };
    let host = ws_plugin::PluginHost::new(dir);
    host.start_watcher(Duration::from_millis(700));
    host
}

#[derive(Clone)]
pub struct BackendHandle {
    core: Arc<BackendCore>,
    cmd_tx: mpsc::UnboundedSender<BackendCommand>,
    _runtime: Arc<tokio::runtime::Runtime>,
}

impl BackendHandle {
    /// Open the portable data directory in the current working directory (`./data.db`).
    pub fn new_default() -> BackendResult<Self> {
        Self::new_with_dir(default_data_dir())
    }

    /// Open a persistent SQLite database under `data_dir/data.db` (isolated for tests or profiles).
    pub fn new_with_dir(data_dir: PathBuf) -> BackendResult<Self> {
        std::fs::create_dir_all(&data_dir).map_err(|e| {
            BackendError::Storage(format!(
                "failed to create data dir {}: {e}",
                data_dir.display()
            ))
        })?;
        let db_path = data_dir.join("data.db");
        let storage = Storage::open(&db_path)?;
        Self::from_storage(data_dir, db_path, storage)
    }

    /// Open an isolated in-memory SQLite backend for unit tests.
    pub fn new_in_memory() -> BackendResult<Self> {
        let storage = Storage::open_in_memory()?;
        Self::from_storage(
            PathBuf::from(":memory:"),
            PathBuf::from(":memory:"),
            storage,
        )
    }

    fn from_storage(data_dir: PathBuf, db_path: PathBuf, storage: Storage) -> BackendResult<Self> {
        auth::ensure_default_admin_if_empty(&storage)?;
        let machine_code = collect_machine_code().unwrap_or_else(|| "ws-next-desktop".to_string());
        let vault = SecretBox::from_machine_code(&machine_code)?;
        let generator =
            GeneratorService::load_workspace_assets().unwrap_or_else(|_| GeneratorService::new());

        let plugin_host = init_plugin_host(&data_dir);
        let core = Arc::new(BackendCore {
            data_dir,
            db_path,
            machine_code,
            storage: Mutex::new(storage),
            vault,
            sessions: Arc::new(SessionManager::new(Duration::from_secs(30 * 60))),
            plugins: PluginRegistry::with_builtins(),
            tasks: TaskManager::new(Duration::from_secs(10 * 60), 12_000),
            generator: Mutex::new(generator),
            started: Instant::now(),
            version: env!("CARGO_PKG_VERSION"),
            repaint_waker: Mutex::new(None),
            events: Mutex::new(VecDeque::new()),
            transfers: DashMap::new(),
            transfer_cancels: DashMap::new(),
            auth: AuthManager::new(),
            terminals: TerminalManager::new(),
            repeater: RepeaterManager::new(),
            tunnels: TunnelManager::new(),
            mcp: Mutex::new(mcp::McpState::default()),
            plugin_host,
        });
        core.plugin_host
            .set_shell_executor(Arc::new(CoreShellExecutor {
                core: Arc::downgrade(&core),
            }));

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("ws-desktop-backend")
            .build()
            .map_err(|e| BackendError::Internal(format!("failed to start tokio runtime: {e}")))?;

        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<BackendCommand>();
        let worker_core = core.clone();
        runtime.spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                let c = worker_core.clone();
                tokio::spawn(async move {
                    handle_command(c, cmd).await;
                });
            }
        });

        // Restore an enabled embedded MCP service from the previous session before
        // exposing the handle, so the first metadata refresh reports accurate state.
        runtime.block_on(async { mcp::auto_start(&core).await });

        Ok(Self {
            core,
            cmd_tx,
            _runtime: Arc::new(runtime),
        })
    }

    /// Attach the repaint `Waker` so background completions wake the UI event loop.
    pub fn attach_waker(&self, waker: Waker) {
        if let Ok(mut guard) = self.core.repaint_waker.lock() {
            *guard = Some(waker);
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.core.data_dir
    }

    pub fn db_path(&self) -> &Path {
        &self.core.db_path
    }

    pub fn machine_code(&self) -> &str {
        &self.core.machine_code
    }

    /// Non-blocking drain of pending backend events (transfers, tunnel logs, terminal output, etc.).
    pub fn poll_events(&self) -> Vec<BackendEvent> {
        match self.core.events.lock() {
            Ok(mut q) => q.drain(..).collect(),
            Err(_) => Vec::new(),
        }
    }

    fn dispatch<T, F>(&self, build: F) -> PendingResult<T>
    where
        T: Send + 'static,
        F: FnOnce(oneshot::Sender<BackendResult<T>>) -> BackendCommand,
    {
        let (tx, rx) = oneshot::channel();
        if self.cmd_tx.send(build(tx)).is_err() {
            let (err_tx, err_rx) = oneshot::channel();
            let _ = err_tx.send(Err(BackendError::Internal(
                "backend runtime closed".to_string(),
            )));
            return PendingResult { rx: err_rx };
        }
        PendingResult { rx }
    }

    // -----------------------------------------------------------------------
    // Auth & Users
    // -----------------------------------------------------------------------

    pub fn auth_status(&self) -> PendingResult<LocalAuthStatus> {
        self.dispatch(BackendCommand::AuthStatus)
    }

    pub fn login(
        &self,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> PendingResult<AuthLoginResponse> {
        let username = username.into();
        let password = password.into();
        self.dispatch(|tx| BackendCommand::Login {
            username,
            password,
            tx,
        })
    }

    pub fn logout(&self) -> PendingResult<()> {
        self.dispatch(BackendCommand::Logout)
    }

    pub fn current_user(&self) -> PendingResult<AuthUser> {
        self.dispatch(BackendCommand::CurrentUser)
    }

    pub fn list_users(&self) -> PendingResult<Vec<AuthUser>> {
        self.dispatch(BackendCommand::ListUsers)
    }

    pub fn register_user(
        &self,
        username: impl Into<String>,
        password: impl Into<String>,
        role: impl Into<String>,
    ) -> PendingResult<AuthUser> {
        let username = username.into();
        let password = password.into();
        let role = role.into();
        self.dispatch(|tx| BackendCommand::RegisterUser {
            username,
            password,
            role,
            tx,
        })
    }

    pub fn set_user_enabled(
        &self,
        username: impl Into<String>,
        role: impl Into<String>,
        enabled: bool,
    ) -> PendingResult<AuthUser> {
        let username = username.into();
        let role = role.into();
        self.dispatch(|tx| BackendCommand::SetUserEnabled {
            username,
            role,
            enabled,
            tx,
        })
    }

    pub fn change_password(
        &self,
        username: impl Into<String>,
        new_password: impl Into<String>,
        old_password: Option<String>,
    ) -> PendingResult<()> {
        let username = username.into();
        let new_password = new_password.into();
        self.dispatch(|tx| BackendCommand::ChangePassword {
            username,
            new_password,
            old_password,
            tx,
        })
    }

    // -----------------------------------------------------------------------
    // Shells CRUD / Lifecycle
    // -----------------------------------------------------------------------

    pub fn list_shells(&self) -> PendingResult<Vec<PublicShellProfile>> {
        self.dispatch(BackendCommand::ListShells)
    }

    pub fn get_shell(&self, id: impl Into<String>) -> PendingResult<PublicShellProfile> {
        let id = id.into();
        self.dispatch(|tx| BackendCommand::GetShell { id, tx })
    }

    /// Full decrypted shell profile for the edit / clone dialog (shows real secrets).
    pub fn get_shell_full(&self, id: impl Into<String>) -> PendingResult<ShellProfile> {
        self.dispatch(|tx| BackendCommand::GetShellFull { id: id.into(), tx })
    }

    /// Persist only the shell text encoding (cmd workbench quick encoding switch).
    pub fn update_shell_encoding(
        &self,
        id: impl Into<String>,
        encoding: ws_core::model::TextEncoding,
    ) -> PendingResult<PublicShellProfile> {
        self.dispatch(|tx| BackendCommand::UpdateShellEncoding {
            shell_id: id.into(),
            encoding,
            tx,
        })
    }

    /// Generate a shareable `wsnext://shell/...` link for a target.
    pub fn share_shell_link(&self, id: impl Into<String>) -> PendingResult<String> {
        self.dispatch(|tx| BackendCommand::ShareShellLink { id: id.into(), tx })
    }

    /// Decode a share link into a full profile (for the import dialog).
    pub fn import_shell_link(&self, link: impl Into<String>) -> PendingResult<ShellProfile> {
        self.dispatch(|tx| BackendCommand::ImportShellLink {
            link: link.into(),
            tx,
        })
    }

    pub fn save_shell(&self, profile: ShellProfile) -> PendingResult<PublicShellProfile> {
        let profile = Box::new(profile);
        self.dispatch(|tx| BackendCommand::SaveShell { profile, tx })
    }

    pub fn delete_shell(&self, id: impl Into<String>) -> PendingResult<()> {
        let id = id.into();
        self.dispatch(|tx| BackendCommand::DeleteShell { id, tx })
    }

    pub fn test_shell(&self, id: impl Into<String>) -> PendingResult<ShellTestResult> {
        let id = id.into();
        self.dispatch(|tx| BackendCommand::TestShell { id, tx })
    }

    /// Test connectivity for a draft `ShellProfile` without persisting it to SQLite.
    pub fn test_shell_profile(&self, profile: ShellProfile) -> PendingResult<ShellTestResult> {
        let profile = Box::new(profile);
        self.dispatch(|tx| BackendCommand::TestShellProfile { profile, tx })
    }

    pub fn close_shell(&self, id: impl Into<String>) -> PendingResult<bool> {
        let id = id.into();
        self.dispatch(|tx| BackendCommand::CloseShell { id, tx })
    }

    pub fn get_note(&self, id: impl Into<String>) -> PendingResult<String> {
        let id = id.into();
        self.dispatch(|tx| BackendCommand::GetNote { id, tx })
    }

    pub fn save_note(&self, id: impl Into<String>, note: impl Into<String>) -> PendingResult<()> {
        let id = id.into();
        let note = note.into();
        self.dispatch(|tx| BackendCommand::SaveNote { id, note, tx })
    }

    // -----------------------------------------------------------------------
    // Target Operations, Terminal, Repeater
    // -----------------------------------------------------------------------

    pub fn exec_cmd(
        &self,
        id: impl Into<String>,
        command: impl Into<String>,
    ) -> PendingResult<CmdExecResult> {
        let id = id.into();
        let command = command.into();
        self.dispatch(|tx| BackendCommand::ExecCmd { id, command, tx })
    }

    pub fn shell_info(&self, id: impl Into<String>) -> PendingResult<BasicInfo> {
        let id = id.into();
        self.dispatch(|tx| BackendCommand::ShellInfo { id, tx })
    }

    pub fn shell_netstat(&self, id: impl Into<String>) -> PendingResult<String> {
        let id = id.into();
        self.dispatch(|tx| BackendCommand::ShellNetstat { id, tx })
    }

    pub fn invoke_module(
        &self,
        id: impl Into<String>,
        module: impl Into<String>,
        params: Value,
    ) -> PendingResult<Value> {
        let id = id.into();
        let module = module.into();
        self.dispatch(|tx| BackendCommand::InvokeModule {
            id,
            module,
            params,
            tx,
        })
    }

    /// Inject a memory shell that speaks the selected (or shell-bound) C2 traffic profile.
    pub fn memshell_inject_profile(
        &self,
        id: impl Into<String>,
        url_pattern: impl Into<String>,
        filter_name: impl Into<String>,
        c2_profile: impl Into<String>,
    ) -> PendingResult<Value> {
        self.dispatch(|tx| BackendCommand::MemshellInjectProfile {
            id: id.into(),
            url_pattern: url_pattern.into(),
            filter_name: filter_name.into(),
            c2_profile: c2_profile.into(),
            tx,
        })
    }

    /// Create a saved target connecting to an injected profile memory shell, reusing the
    /// source target's credentials/runtime and the injected C2 profile.
    pub fn memshell_create_target(
        &self,
        shell_id: impl Into<String>,
        url_pattern: impl Into<String>,
        filter_name: impl Into<String>,
        c2_profile: impl Into<String>,
    ) -> PendingResult<PublicShellProfile> {
        self.dispatch(|tx| BackendCommand::MemshellCreateTarget {
            shell_id: shell_id.into(),
            url_pattern: url_pattern.into(),
            filter_name: filter_name.into(),
            c2_profile: c2_profile.into(),
            tx,
        })
    }

    pub fn terminal_create(
        &self,
        shell_id: impl Into<String>,
        program: Option<String>,
        workdir: Option<String>,
        cols: u16,
        rows: u16,
    ) -> PendingResult<TerminalSessionInfo> {
        let shell_id = shell_id.into();
        self.dispatch(|tx| BackendCommand::TerminalCreate {
            shell_id,
            program,
            workdir,
            cols,
            rows,
            tx,
        })
    }

    pub fn terminal_input(
        &self,
        terminal_id: impl Into<String>,
        data: impl Into<String>,
    ) -> PendingResult<TerminalPollResult> {
        let terminal_id = terminal_id.into();
        let data = data.into();
        self.dispatch(|tx| BackendCommand::TerminalInput {
            terminal_id,
            data,
            tx,
        })
    }

    pub fn terminal_interrupt(&self, terminal_id: impl Into<String>) -> PendingResult<()> {
        let terminal_id = terminal_id.into();
        self.dispatch(|tx| BackendCommand::TerminalInterrupt { terminal_id, tx })
    }

    pub fn terminal_resize(
        &self,
        terminal_id: impl Into<String>,
        cols: u16,
        rows: u16,
    ) -> PendingResult<()> {
        let terminal_id = terminal_id.into();
        self.dispatch(|tx| BackendCommand::TerminalResize {
            terminal_id,
            cols,
            rows,
            tx,
        })
    }

    pub fn terminal_poll(
        &self,
        terminal_id: impl Into<String>,
    ) -> PendingResult<TerminalPollResult> {
        let terminal_id = terminal_id.into();
        self.dispatch(|tx| BackendCommand::TerminalPoll { terminal_id, tx })
    }

    pub fn terminal_close(&self, terminal_id: impl Into<String>) -> PendingResult<()> {
        let terminal_id = terminal_id.into();
        self.dispatch(|tx| BackendCommand::TerminalClose { terminal_id, tx })
    }

    pub fn terminal_list(
        &self,
        shell_id: Option<String>,
    ) -> PendingResult<Vec<TerminalSessionInfo>> {
        self.dispatch(|tx| BackendCommand::TerminalList { shell_id, tx })
    }

    pub fn terminal_history(&self, terminal_id: impl Into<String>) -> PendingResult<Vec<String>> {
        let terminal_id = terminal_id.into();
        self.dispatch(|tx| BackendCommand::TerminalHistory { terminal_id, tx })
    }

    pub fn repeater_send(&self, req: RepeaterRequest) -> PendingResult<RepeaterResponse> {
        self.dispatch(|tx| BackendCommand::RepeaterSend { req, tx })
    }

    pub fn repeater_history(
        &self,
        shell_id: Option<String>,
    ) -> PendingResult<Vec<RepeaterHistoryEntry>> {
        self.dispatch(|tx| BackendCommand::RepeaterHistory { shell_id, tx })
    }

    pub fn repeater_clear_history(&self, shell_id: Option<String>) -> PendingResult<()> {
        self.dispatch(|tx| BackendCommand::RepeaterClearHistory { shell_id, tx })
    }

    // -----------------------------------------------------------------------
    // Files & Transfers & Zip
    // -----------------------------------------------------------------------

    pub fn list_files(
        &self,
        id: impl Into<String>,
        path: impl Into<String>,
    ) -> PendingResult<Vec<FileEntry>> {
        let id = id.into();
        let path = path.into();
        self.dispatch(|tx| BackendCommand::ListFiles { id, path, tx })
    }

    pub fn read_file(
        &self,
        id: impl Into<String>,
        path: impl Into<String>,
    ) -> PendingResult<FileReadResult> {
        let id = id.into();
        let path = path.into();
        self.dispatch(|tx| BackendCommand::ReadFile { id, path, tx })
    }

    pub fn write_file(
        &self,
        id: impl Into<String>,
        path: impl Into<String>,
        data: Vec<u8>,
    ) -> PendingResult<usize> {
        let id = id.into();
        let path = path.into();
        self.dispatch(|tx| BackendCommand::WriteFile { id, path, data, tx })
    }

    pub fn upload_file(&self, input: UploadInput) -> PendingResult<FileTransferRecord> {
        self.dispatch(|tx| BackendCommand::UploadFile { input, tx })
    }

    pub fn download_file(
        &self,
        id: impl Into<String>,
        remote_path: impl Into<String>,
        save_to: Option<PathBuf>,
    ) -> PendingResult<FileDownloadResult> {
        let id = id.into();
        let remote_path = remote_path.into();
        self.dispatch(|tx| BackendCommand::DownloadFile {
            id,
            remote_path,
            save_to,
            tx,
        })
    }

    pub fn mkdir(&self, id: impl Into<String>, path: impl Into<String>) -> PendingResult<()> {
        let id = id.into();
        let path = path.into();
        self.dispatch(|tx| BackendCommand::Mkdir { id, path, tx })
    }

    pub fn delete_file(&self, id: impl Into<String>, path: impl Into<String>) -> PendingResult<()> {
        let id = id.into();
        let path = path.into();
        self.dispatch(|tx| BackendCommand::DeleteFile { id, path, tx })
    }

    pub fn set_file_attr(
        &self,
        id: impl Into<String>,
        path: impl Into<String>,
        attr_type: impl Into<String>,
        attr: impl Into<String>,
    ) -> PendingResult<Value> {
        let id = id.into();
        let path = path.into();
        let attr_type = attr_type.into();
        let attr = attr.into();
        self.dispatch(|tx| BackendCommand::SetFileAttr {
            id,
            path,
            attr_type,
            attr,
            tx,
        })
    }

    pub fn list_transfers(&self) -> PendingResult<Vec<FileTransferRecord>> {
        self.dispatch(BackendCommand::ListTransfers)
    }

    pub fn cancel_transfer(&self, transfer_id: impl Into<String>) -> PendingResult<()> {
        let transfer_id = transfer_id.into();
        self.dispatch(|tx| BackendCommand::CancelTransfer { transfer_id, tx })
    }

    pub fn zip_list(
        &self,
        shell_id: impl Into<String>,
        archive_path: impl Into<String>,
    ) -> PendingResult<Value> {
        let shell_id = shell_id.into();
        let archive_path = archive_path.into();
        self.dispatch(|tx| BackendCommand::ZipList {
            shell_id,
            archive_path,
            tx,
        })
    }

    pub fn zip_compress(
        &self,
        shell_id: impl Into<String>,
        source_path: impl Into<String>,
        archive_path: impl Into<String>,
        compression_level: u8,
    ) -> PendingResult<Value> {
        let shell_id = shell_id.into();
        let source_path = source_path.into();
        let archive_path = archive_path.into();
        self.dispatch(|tx| BackendCommand::ZipCompress {
            shell_id,
            source_path,
            archive_path,
            compression_level,
            tx,
        })
    }

    pub fn zip_extract(
        &self,
        shell_id: impl Into<String>,
        archive_path: impl Into<String>,
        dest_path: impl Into<String>,
    ) -> PendingResult<Value> {
        let shell_id = shell_id.into();
        let archive_path = archive_path.into();
        let dest_path = dest_path.into();
        self.dispatch(|tx| BackendCommand::ZipExtract {
            shell_id,
            archive_path,
            dest_path,
            tx,
        })
    }

    // -----------------------------------------------------------------------
    // Plugins & Tasks
    // -----------------------------------------------------------------------

    pub fn list_plugins(&self) -> PendingResult<Vec<PluginMeta>> {
        self.dispatch(BackendCommand::ListPlugins)
    }

    pub fn execute_plugin(
        &self,
        shell_id: impl Into<String>,
        plugin_id: impl Into<String>,
        params: Value,
    ) -> PendingResult<PluginExecuteResponse> {
        let shell_id = shell_id.into();
        let plugin_id = plugin_id.into();
        self.dispatch(|tx| BackendCommand::ExecutePlugin {
            shell_id,
            plugin_id,
            params,
            tx,
        })
    }

    pub fn list_tasks(&self) -> PendingResult<Vec<TaskStatus>> {
        self.dispatch(BackendCommand::ListTasks)
    }

    pub fn get_task_status(&self, task_id: impl Into<String>) -> PendingResult<TaskStatus> {
        let task_id = task_id.into();
        self.dispatch(|tx| BackendCommand::GetTaskStatus { task_id, tx })
    }

    pub fn get_task_page(
        &self,
        task_id: impl Into<String>,
        page: usize,
    ) -> PendingResult<TaskPage> {
        let task_id = task_id.into();
        self.dispatch(|tx| BackendCommand::GetTaskPage { task_id, page, tx })
    }

    pub fn cancel_task(&self, task_id: impl Into<String>) -> PendingResult<()> {
        let task_id = task_id.into();
        self.dispatch(|tx| BackendCommand::CancelTask { task_id, tx })
    }

    pub fn evict_tasks(&self) -> PendingResult<usize> {
        self.dispatch(BackendCommand::EvictTasks)
    }

    // -----------------------------------------------------------------------
    // Generator
    // -----------------------------------------------------------------------

    pub fn generator_catalog(&self) -> PendingResult<GeneratorCatalog> {
        self.dispatch(BackendCommand::GeneratorCatalog)
    }

    pub fn get_template_source(&self, name: impl Into<String>) -> PendingResult<Vec<u8>> {
        let name = name.into();
        self.dispatch(|tx| BackendCommand::GetTemplateSource { name, tx })
    }

    pub fn list_processors(&self, extension: Option<String>) -> PendingResult<Vec<String>> {
        self.dispatch(|tx| BackendCommand::ListProcessors { extension, tx })
    }

    pub fn register_template(
        &self,
        name: impl Into<String>,
        data: Vec<u8>,
    ) -> PendingResult<RegisterTemplateResult> {
        let name = name.into();
        self.dispatch(|tx| BackendCommand::RegisterTemplate { name, data, tx })
    }

    pub fn generate_payload(
        &self,
        req: GeneratePayloadRequest,
    ) -> PendingResult<GeneratePayloadResponse> {
        self.dispatch(|tx| BackendCommand::GeneratePayload { req, tx })
    }

    pub fn save_generated_file(&self, path: PathBuf, data: Vec<u8>) -> PendingResult<usize> {
        self.dispatch(|tx| BackendCommand::SaveGeneratedFile { path, data, tx })
    }

    // -----------------------------------------------------------------------
    // TrafficProfile / C2 Profiles
    // -----------------------------------------------------------------------

    pub fn list_c2_profiles(&self) -> PendingResult<Vec<String>> {
        self.dispatch(BackendCommand::ListC2Profiles)
    }

    /// Profile names usable for targets/generation: saved profiles plus built-in samples.
    pub fn list_available_c2_profiles(&self) -> PendingResult<Vec<String>> {
        self.dispatch(BackendCommand::ListAvailableC2Profiles)
    }

    pub fn get_c2_profile(&self, name: impl Into<String>) -> PendingResult<C2ProfileDoc> {
        let name = name.into();
        self.dispatch(|tx| BackendCommand::GetC2Profile { name, tx })
    }

    pub fn validate_c2_profile(
        &self,
        name: impl Into<String>,
        body: impl Into<String>,
    ) -> PendingResult<C2ProfileSummary> {
        let name = name.into();
        let body = body.into();
        self.dispatch(|tx| BackendCommand::ValidateC2Profile { name, body, tx })
    }

    pub fn save_c2_profile(
        &self,
        name: impl Into<String>,
        body: impl Into<String>,
    ) -> PendingResult<C2ProfileSummary> {
        let name = name.into();
        let body = body.into();
        self.dispatch(|tx| BackendCommand::SaveC2Profile { name, body, tx })
    }

    pub fn delete_c2_profile(&self, name: impl Into<String>) -> PendingResult<bool> {
        let name = name.into();
        self.dispatch(|tx| BackendCommand::DeleteC2Profile { name, tx })
    }

    pub fn sample_c2_profiles(&self) -> Vec<C2ProfileDoc> {
        crate::backend::profiles::sample_profiles()
    }

    // -----------------------------------------------------------------------
    // Tunnels
    // -----------------------------------------------------------------------

    pub fn list_tunnels(&self, shell_id: Option<String>) -> PendingResult<Vec<TunnelRecord>> {
        self.dispatch(|tx| BackendCommand::ListTunnels { shell_id, tx })
    }

    pub fn create_tunnel(&self, req: CreateTunnelInput) -> PendingResult<TunnelRecord> {
        let req = Box::new(req);
        self.dispatch(|tx| BackendCommand::CreateTunnel { req, tx })
    }

    pub fn start_tunnel(&self, tunnel_id: impl Into<String>) -> PendingResult<TunnelRecord> {
        let tunnel_id = tunnel_id.into();
        self.dispatch(|tx| BackendCommand::StartTunnel { tunnel_id, tx })
    }

    pub fn stop_tunnel(&self, tunnel_id: impl Into<String>) -> PendingResult<TunnelRecord> {
        let tunnel_id = tunnel_id.into();
        self.dispatch(|tx| BackendCommand::StopTunnel { tunnel_id, tx })
    }

    pub fn delete_tunnel(&self, tunnel_id: impl Into<String>) -> PendingResult<()> {
        let tunnel_id = tunnel_id.into();
        self.dispatch(|tx| BackendCommand::DeleteTunnel { tunnel_id, tx })
    }

    pub fn list_tunnel_logs(
        &self,
        tunnel_id: Option<String>,
    ) -> PendingResult<Vec<TunnelLogEntry>> {
        self.dispatch(|tx| BackendCommand::ListTunnelLogs { tunnel_id, tx })
    }

    // -----------------------------------------------------------------------
    // System / Settings / Audit / MCP
    // -----------------------------------------------------------------------

    pub fn health(&self) -> PendingResult<HealthResponse> {
        self.dispatch(BackendCommand::Health)
    }

    pub fn get_setting(&self, key: impl Into<String>) -> PendingResult<Option<String>> {
        let key = key.into();
        self.dispatch(|tx| BackendCommand::GetSetting { key, tx })
    }

    pub fn set_setting(
        &self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> PendingResult<()> {
        let key = key.into();
        let value = value.into();
        self.dispatch(|tx| BackendCommand::SetSetting { key, value, tx })
    }

    pub fn get_settings_many(&self, keys: Vec<String>) -> PendingResult<BTreeMap<String, String>> {
        self.dispatch(|tx| BackendCommand::GetSettingsMany { keys, tx })
    }

    pub fn list_audit(&self, limit: usize) -> PendingResult<Vec<AuditEntry>> {
        self.dispatch(|tx| BackendCommand::ListAudit { limit, tx })
    }

    pub fn list_audit_for_shell(
        &self,
        shell_id: impl Into<String>,
        limit: usize,
    ) -> PendingResult<Vec<AuditEntry>> {
        let shell_id = shell_id.into();
        self.dispatch(|tx| BackendCommand::ListAuditForShell {
            shell_id,
            limit,
            tx,
        })
    }

    pub fn mcp_metadata(&self) -> PendingResult<McpMetadataSnapshot> {
        self.dispatch(BackendCommand::McpMetadata)
    }

    /// Start the embedded local MCP server (Streamable HTTP + legacy SSE) from the client.
    pub fn mcp_start(
        &self,
        bind: impl Into<String>,
        port: u16,
        read_only: bool,
    ) -> PendingResult<McpMetadataSnapshot> {
        let bind = bind.into();
        self.dispatch(|tx| BackendCommand::McpStart {
            bind,
            port,
            read_only,
            tx,
        })
    }

    /// Stop the embedded MCP server and persist `mcp.enabled=false`.
    pub fn mcp_stop(&self) -> PendingResult<McpMetadataSnapshot> {
        self.dispatch(|tx| BackendCommand::McpStop { tx })
    }

    /// Persist the read-only policy and restart the MCP server when it is running.
    pub fn mcp_set_read_only(&self, read_only: bool) -> PendingResult<McpMetadataSnapshot> {
        self.dispatch(|tx| BackendCommand::McpSetReadOnly { read_only, tx })
    }

    /// Regenerate the MCP bearer token and restart the MCP server when it is running.
    pub fn mcp_regenerate_token(&self) -> PendingResult<McpMetadataSnapshot> {
        self.dispatch(|tx| BackendCommand::McpRegenerateToken { tx })
    }

    /// Generate a ready-to-use MCP client config file and return refreshed metadata.
    pub fn mcp_generate_config(
        &self,
        bind: impl Into<String>,
        port: u16,
        read_only: bool,
    ) -> PendingResult<McpMetadataSnapshot> {
        let bind = bind.into();
        self.dispatch(|tx| BackendCommand::McpGenerateConfig {
            bind,
            port,
            read_only,
            tx,
        })
    }

    /// Enable/disable one MCP tool for loads this session (persisted + live-applied).
    pub fn mcp_set_tool_enabled(
        &self,
        tool: impl Into<String>,
        enabled: bool,
    ) -> PendingResult<McpMetadataSnapshot> {
        let tool = tool.into();
        self.dispatch(|tx| BackendCommand::McpSetToolEnabled { tool, enabled, tx })
    }

    /// Write/merge the `genshin-impact` MCP server entry into Claude Code `~/.claude.json`.
    pub fn mcp_generate_claude_config(
        &self,
        bind: impl Into<String>,
        port: u16,
        read_only: bool,
    ) -> PendingResult<McpClientConfigResult> {
        let bind = bind.into();
        self.dispatch(|tx| BackendCommand::McpGenerateClaudeConfig {
            bind,
            port,
            read_only,
            tx,
        })
    }

    /// Write/merge the `genshin-impact` MCP server section into Codex `~/.codex/config.toml`.
    pub fn mcp_generate_codex_config(
        &self,
        bind: impl Into<String>,
        port: u16,
        read_only: bool,
    ) -> PendingResult<McpClientConfigResult> {
        let bind = bind.into();
        self.dispatch(|tx| BackendCommand::McpGenerateCodexConfig {
            bind,
            port,
            read_only,
            tx,
        })
    }

    /// List external plugins (hot-reloadable plugins directory) and their tools.
    pub fn external_plugins_list(&self) -> PendingResult<ExternalPluginsSnapshot> {
        self.dispatch(BackendCommand::ExternalPluginsList)
    }

    /// Force a rescan of the external plugins directory.
    pub fn external_plugins_reload(&self) -> PendingResult<ExternalPluginsSnapshot> {
        self.dispatch(BackendCommand::ExternalPluginsReload)
    }

    /// Enable or disable an external plugin.
    pub fn external_plugin_set_enabled(
        &self,
        plugin_id: impl Into<String>,
        enabled: bool,
    ) -> PendingResult<ExternalPluginsSnapshot> {
        let plugin_id = plugin_id.into();
        self.dispatch(|tx| BackendCommand::ExternalPluginSetEnabled {
            plugin_id,
            enabled,
            tx,
        })
    }

    /// Invoke a tool contributed by an external plugin.
    pub fn external_tool_invoke(
        &self,
        tool_id: impl Into<String>,
        args: Value,
        context: Value,
    ) -> PendingResult<Value> {
        let tool_id = tool_id.into();
        self.dispatch(|tx| BackendCommand::ExternalToolInvoke {
            tool_id,
            args,
            context,
            tx,
        })
    }

    /// Open the plugins directory in the system file manager.
    pub fn external_plugins_open_dir(&self) -> PendingResult<String> {
        self.dispatch(BackendCommand::ExternalPluginsOpenDir)
    }
}

fn send_reply<T>(core: &BackendCore, tx: oneshot::Sender<BackendResult<T>>, res: BackendResult<T>) {
    let _ = tx.send(res);
    core.request_repaint();
}

async fn handle_command(core: Arc<BackendCore>, cmd: BackendCommand) {
    match cmd {
        BackendCommand::ExternalPluginsList(tx) => {
            send_reply(&core, tx, plugins::external_snapshot(&core))
        }
        BackendCommand::ExternalPluginsReload(tx) => {
            send_reply(&core, tx, plugins::external_reload(&core))
        }
        BackendCommand::ExternalPluginSetEnabled {
            plugin_id,
            enabled,
            tx,
        } => send_reply(
            &core,
            tx,
            plugins::external_set_enabled(&core, &plugin_id, enabled),
        ),
        BackendCommand::ExternalToolInvoke {
            tool_id,
            args,
            context,
            tx,
        } => send_reply(
            &core,
            tx,
            plugins::external_invoke(&core, &tool_id, args, context),
        ),
        BackendCommand::ExternalPluginsOpenDir(tx) => {
            send_reply(&core, tx, plugins::external_open_dir(&core))
        }
        BackendCommand::AuthStatus(tx) => send_reply(&core, tx, auth::auth_status(&core)),
        BackendCommand::Login {
            username,
            password,
            tx,
        } => send_reply(&core, tx, auth::login(&core, &username, &password)),
        BackendCommand::Logout(tx) => send_reply(&core, tx, auth::logout(&core)),
        BackendCommand::CurrentUser(tx) => send_reply(&core, tx, auth::current_user(&core)),
        BackendCommand::ListUsers(tx) => send_reply(&core, tx, auth::list_users(&core)),
        BackendCommand::RegisterUser {
            username,
            password,
            role,
            tx,
        } => send_reply(
            &core,
            tx,
            auth::register_user(&core, &username, &password, &role),
        ),
        BackendCommand::SetUserEnabled {
            username,
            role,
            enabled,
            tx,
        } => send_reply(
            &core,
            tx,
            auth::set_user_enabled(&core, &username, &role, enabled),
        ),
        BackendCommand::ChangePassword {
            username,
            new_password,
            old_password,
            tx,
        } => send_reply(
            &core,
            tx,
            auth::change_password(&core, &username, &new_password, old_password.as_deref()),
        ),

        BackendCommand::ListShells(tx) => send_reply(&core, tx, shells::list_shells(&core)),
        BackendCommand::GetShell { id, tx } => send_reply(&core, tx, shells::get_shell(&core, &id)),
        BackendCommand::GetShellFull { id, tx } => {
            send_reply(&core, tx, shells::get_shell_full(&core, &id))
        }
        BackendCommand::UpdateShellEncoding {
            shell_id,
            encoding,
            tx,
        } => send_reply(
            &core,
            tx,
            shells::update_shell_encoding(&core, &shell_id, encoding),
        ),
        BackendCommand::ShareShellLink { id, tx } => {
            send_reply(&core, tx, shells::share_shell_link(&core, &id))
        }
        BackendCommand::ImportShellLink { link, tx } => {
            send_reply(&core, tx, shells::import_shell_link(&core, &link))
        }
        BackendCommand::SaveShell { profile, tx } => {
            send_reply(&core, tx, shells::save_shell(&core, *profile))
        }
        BackendCommand::DeleteShell { id, tx } => {
            send_reply(&core, tx, shells::delete_shell(&core, &id))
        }
        BackendCommand::TestShell { id, tx } => {
            let res = shells::test_shell(&core, &id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::TestShellProfile { profile, tx } => {
            let res = shells::test_shell_profile(&core, *profile).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::CloseShell { id, tx } => {
            send_reply(&core, tx, shells::close_shell(&core, &id))
        }
        BackendCommand::GetNote { id, tx } => send_reply(&core, tx, shells::get_note(&core, &id)),
        BackendCommand::SaveNote { id, note, tx } => {
            send_reply(&core, tx, shells::save_note(&core, &id, note))
        }

        BackendCommand::ExecCmd { id, command, tx } => {
            let res = crate::backend::ops::exec_cmd(&core, &id, &command).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::ShellInfo { id, tx } => {
            let res = crate::backend::ops::shell_info(&core, &id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::ShellNetstat { id, tx } => {
            let res = crate::backend::ops::shell_netstat(&core, &id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::InvokeModule {
            id,
            module,
            params,
            tx,
        } => {
            let res = crate::backend::ops::invoke_module(&core, &id, &module, params).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::MemshellInjectProfile {
            id,
            url_pattern,
            filter_name,
            c2_profile,
            tx,
        } => {
            let res = crate::backend::ops::memshell_inject_profile(
                &core,
                &id,
                &url_pattern,
                &filter_name,
                &c2_profile,
            )
            .await;
            send_reply(&core, tx, res);
        }
        BackendCommand::MemshellCreateTarget {
            shell_id,
            url_pattern,
            filter_name,
            c2_profile,
            tx,
        } => {
            let res = crate::backend::ops::memshell_create_target(
                &core,
                &shell_id,
                &url_pattern,
                &filter_name,
                &c2_profile,
            );
            send_reply(&core, tx, res);
        }
        BackendCommand::TerminalCreate {
            shell_id,
            program,
            workdir,
            cols,
            rows,
            tx,
        } => {
            let res = crate::backend::ops::terminal_create(
                &core, &shell_id, program, workdir, cols, rows,
            )
            .await;
            send_reply(&core, tx, res);
        }
        BackendCommand::TerminalInput {
            terminal_id,
            data,
            tx,
        } => {
            let res = crate::backend::ops::terminal_input(&core, &terminal_id, &data).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::TerminalInterrupt { terminal_id, tx } => {
            let res = crate::backend::ops::terminal_interrupt(&core, &terminal_id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::TerminalResize {
            terminal_id,
            cols,
            rows,
            tx,
        } => send_reply(
            &core,
            tx,
            crate::backend::ops::terminal_resize(&core, &terminal_id, cols, rows),
        ),
        BackendCommand::TerminalPoll { terminal_id, tx } => {
            let res = crate::backend::ops::terminal_poll(&core, &terminal_id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::TerminalClose { terminal_id, tx } => {
            let res = crate::backend::ops::terminal_close(&core, &terminal_id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::TerminalList { shell_id, tx } => send_reply(
            &core,
            tx,
            crate::backend::ops::terminal_list(&core, shell_id.as_deref()),
        ),
        BackendCommand::TerminalHistory { terminal_id, tx } => send_reply(
            &core,
            tx,
            crate::backend::ops::terminal_history(&core, &terminal_id),
        ),
        BackendCommand::RepeaterSend { req, tx } => {
            let res = crate::backend::ops::repeater_send(&core, req).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::RepeaterHistory { shell_id, tx } => send_reply(
            &core,
            tx,
            crate::backend::ops::repeater_history(&core, shell_id.as_deref()),
        ),
        BackendCommand::RepeaterClearHistory { shell_id, tx } => send_reply(
            &core,
            tx,
            crate::backend::ops::repeater_clear_history(&core, shell_id.as_deref()),
        ),

        BackendCommand::ListFiles { id, path, tx } => {
            let res = files::list_files(&core, &id, &path).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::ReadFile { id, path, tx } => {
            let res = files::read_file(&core, &id, &path).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::WriteFile { id, path, data, tx } => {
            let res = files::write_file(&core, &id, &path, data).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::UploadFile { input, tx } => {
            let res = files::upload_file(&core, input).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::DownloadFile {
            id,
            remote_path,
            save_to,
            tx,
        } => {
            let res = files::download_file(&core, &id, &remote_path, save_to).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::Mkdir { id, path, tx } => {
            let res = files::mkdir(&core, &id, &path).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::DeleteFile { id, path, tx } => {
            let res = files::delete_file(&core, &id, &path).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::SetFileAttr {
            id,
            path,
            attr_type,
            attr,
            tx,
        } => {
            let res = files::set_file_attr(&core, &id, &path, &attr_type, &attr).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::ListTransfers(tx) => send_reply(&core, tx, files::list_transfers(&core)),
        BackendCommand::CancelTransfer { transfer_id, tx } => {
            send_reply(&core, tx, files::cancel_transfer(&core, &transfer_id))
        }
        BackendCommand::ZipList {
            shell_id,
            archive_path,
            tx,
        } => {
            let res = files::zip_list(&core, &shell_id, &archive_path).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::ZipCompress {
            shell_id,
            source_path,
            archive_path,
            compression_level,
            tx,
        } => {
            let res = files::zip_compress(
                &core,
                &shell_id,
                &source_path,
                &archive_path,
                compression_level,
            )
            .await;
            send_reply(&core, tx, res);
        }
        BackendCommand::ZipExtract {
            shell_id,
            archive_path,
            dest_path,
            tx,
        } => {
            let res = files::zip_extract(&core, &shell_id, &archive_path, &dest_path).await;
            send_reply(&core, tx, res);
        }

        BackendCommand::ListPlugins(tx) => send_reply(&core, tx, plugins::list_plugins(&core)),
        BackendCommand::ExecutePlugin {
            shell_id,
            plugin_id,
            params,
            tx,
        } => {
            let res = plugins::execute_plugin(&core, &shell_id, &plugin_id, params).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::ListTasks(tx) => send_reply(&core, tx, plugins::list_tasks(&core)),
        BackendCommand::GetTaskStatus { task_id, tx } => {
            send_reply(&core, tx, plugins::get_task_status(&core, &task_id))
        }
        BackendCommand::GetTaskPage { task_id, page, tx } => {
            send_reply(&core, tx, plugins::get_task_page(&core, &task_id, page))
        }
        BackendCommand::CancelTask { task_id, tx } => {
            send_reply(&core, tx, plugins::cancel_task(&core, &task_id))
        }
        BackendCommand::EvictTasks(tx) => send_reply(&core, tx, plugins::evict_tasks(&core)),

        BackendCommand::GeneratorCatalog(tx) => {
            send_reply(&core, tx, generator::generator_catalog(&core))
        }
        BackendCommand::GetTemplateSource { name, tx } => {
            send_reply(&core, tx, generator::get_template_source(&core, &name))
        }
        BackendCommand::ListProcessors { extension, tx } => send_reply(
            &core,
            tx,
            generator::list_processors(&core, extension.as_deref()),
        ),
        BackendCommand::RegisterTemplate { name, data, tx } => {
            send_reply(&core, tx, generator::register_template(&core, &name, data))
        }
        BackendCommand::GeneratePayload { req, tx } => {
            send_reply(&core, tx, generator::generate_payload(&core, req))
        }
        BackendCommand::SaveGeneratedFile { path, data, tx } => {
            let res = generator::save_generated_file(&core, path, data).await;
            send_reply(&core, tx, res);
        }

        BackendCommand::ListC2Profiles(tx) => {
            send_reply(&core, tx, profiles::list_c2_profiles(&core))
        }
        BackendCommand::ListAvailableC2Profiles(tx) => {
            send_reply(&core, tx, profiles::list_profile_names_with_samples(&core))
        }
        BackendCommand::GetC2Profile { name, tx } => {
            send_reply(&core, tx, profiles::get_c2_profile(&core, &name))
        }
        BackendCommand::ValidateC2Profile { name, body, tx } => send_reply(
            &core,
            tx,
            profiles::validate_c2_profile(&core, &name, &body),
        ),
        BackendCommand::SaveC2Profile { name, body, tx } => {
            send_reply(&core, tx, profiles::save_c2_profile(&core, &name, &body))
        }
        BackendCommand::DeleteC2Profile { name, tx } => {
            send_reply(&core, tx, profiles::delete_c2_profile(&core, &name))
        }

        BackendCommand::ListTunnels { shell_id, tx } => {
            send_reply(&core, tx, tunnels::list_tunnels(&core, shell_id.as_deref()))
        }
        BackendCommand::CreateTunnel { req, tx } => {
            let res = tunnels::create_tunnel(&core, *req).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::StartTunnel { tunnel_id, tx } => {
            let res = tunnels::start_tunnel(&core, &tunnel_id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::StopTunnel { tunnel_id, tx } => {
            let res = tunnels::stop_tunnel(&core, &tunnel_id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::DeleteTunnel { tunnel_id, tx } => {
            let res = tunnels::delete_tunnel(&core, &tunnel_id).await;
            send_reply(&core, tx, res);
        }
        BackendCommand::ListTunnelLogs { tunnel_id, tx } => send_reply(
            &core,
            tx,
            tunnels::list_tunnel_logs(&core, tunnel_id.as_deref()),
        ),

        BackendCommand::Health(tx) => send_reply(&core, tx, system::health(&core)),
        BackendCommand::GetSetting { key, tx } => {
            send_reply(&core, tx, system::get_setting(&core, &key))
        }
        BackendCommand::SetSetting { key, value, tx } => {
            send_reply(&core, tx, system::set_setting(&core, &key, &value))
        }
        BackendCommand::GetSettingsMany { keys, tx } => {
            send_reply(&core, tx, system::get_settings_many(&core, keys))
        }
        BackendCommand::ListAudit { limit, tx } => {
            send_reply(&core, tx, system::list_audit(&core, limit))
        }
        BackendCommand::ListAuditForShell {
            shell_id,
            limit,
            tx,
        } => send_reply(
            &core,
            tx,
            system::list_audit_for_shell(&core, &shell_id, limit),
        ),
        BackendCommand::McpMetadata(tx) => send_reply(&core, tx, system::mcp_metadata(&core)),
        BackendCommand::McpStart {
            bind,
            port,
            read_only,
            tx,
        } => {
            let res = match mcp::start(&core, &bind, port, read_only).await {
                Ok(()) => system::mcp_metadata(&core),
                Err(e) => Err(e),
            };
            send_reply(&core, tx, res);
        }
        BackendCommand::McpStop { tx } => {
            let res = match mcp::stop(&core).await {
                Ok(()) => system::mcp_metadata(&core),
                Err(e) => Err(e),
            };
            send_reply(&core, tx, res);
        }
        BackendCommand::McpSetReadOnly { read_only, tx } => {
            let res = match mcp::set_read_only(&core, read_only).await {
                Ok(()) => system::mcp_metadata(&core),
                Err(e) => Err(e),
            };
            send_reply(&core, tx, res);
        }
        BackendCommand::McpRegenerateToken { tx } => {
            let res = match mcp::regenerate_token(&core).await {
                Ok(()) => system::mcp_metadata(&core),
                Err(e) => Err(e),
            };
            send_reply(&core, tx, res);
        }
        BackendCommand::McpGenerateConfig {
            bind,
            port,
            read_only,
            tx,
        } => {
            let res = mcp::generate_config(&core, &bind, port, read_only);
            send_reply(&core, tx, res);
        }
        BackendCommand::McpSetToolEnabled { tool, enabled, tx } => {
            let res = match mcp::set_tool_enabled(&core, &tool, enabled) {
                Ok(()) => system::mcp_metadata(&core),
                Err(e) => Err(e),
            };
            send_reply(&core, tx, res);
        }
        BackendCommand::McpGenerateClaudeConfig {
            bind,
            port,
            read_only,
            tx,
        } => {
            let res = mcp::generate_claude_config(&core, &bind, port, read_only);
            send_reply(&core, tx, res);
        }
        BackendCommand::McpGenerateCodexConfig {
            bind,
            port,
            read_only,
            tx,
        } => {
            let res = mcp::generate_codex_config(&core, &bind, port, read_only);
            send_reply(&core, tx, res);
        }
    }
}
