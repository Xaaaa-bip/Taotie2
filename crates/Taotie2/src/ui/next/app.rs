//! cpui desktop application controller: window lifecycle, UI event pump, and
//! cross-window orchestration.
//!
//! Window model:
//! - `Window::MAIN`      — menu bar + command bar + global page tabs + status bar + log drawer
//! - `target-{shell_id}` — per-target shell workbench windows
//! - `shell_form`        — new / edit / clone target shell form
//!
//! Every global page (generator/profiles/mcp/plugins/audit/tasks/settings/about) lives
//! in a closable tab inside the main window; only interaction with a target shell opens
//! its own OS window.

use std::time::Instant;

use cpui::{App, AppControl, Appearance, Ui, Window};

use crate::backend::{BackendHandle, PendingResult, ShellTestResult};
use crate::ui::next::shell_form::ShellFormModal;
use crate::ui::next::state::{
    BatchTestProgress, DesktopAppState, LogLevel, ModalOwner, PageKind, TargetConnState, ToastItem,
    ToastLevel, ToolWindowKind, UiEvent, WorkspaceTabKind,
};
use crate::ui::next::theme::{self, palette};
use crate::ui::next::{pages, shell_form, statusbar, topbar, workbench};

/// Persisted-settings key for the active theme.
const SETTING_THEME_KEY: &str = "theme";

const EXPORT_DIALOG_KEY: &str = "desktop_export_shells";
const IMPORT_DIALOG_KEY: &str = "desktop_import_shells";
const DELETE_DIALOG_KEY: &str = "desktop_delete_shell";
const CLOSE_DIALOG_KEY: &str = "desktop_close_prompt";
const MAIN_TAB_BAR_H: f32 = 32.0;

/// CLI/env overrides parsed before launch.
#[derive(Debug, Default, Clone)]
pub struct CliLaunchArgs {
    pub page: Option<PageKind>,
    pub tool: Option<ToolWindowKind>,
    pub shell: Option<String>,
    pub tab: Option<String>,
    pub theme: Option<theme::ThemeMode>,
    pub drawer: bool,
    pub open_logs: bool,
    pub test_shell: Option<String>,
    pub open_new_shell: bool,
}

impl CliLaunchArgs {
    /// Reads `DESKTOP_LAUNCH_*` overrides (same contract as the egui build).
    pub fn parse_from_env() -> Self {
        let mut args = Self::default();
        for (key, value) in std::env::vars() {
            if value.is_empty() {
                continue;
            }
            match key.as_str() {
                "DESKTOP_LAUNCH_PAGE" => {
                    args.page = PageKind::from_str_lossy(&value);
                }
                "DESKTOP_LAUNCH_TOOL" => {
                    args.tool = ToolWindowKind::from_str_lossy(&value);
                }
                "DESKTOP_LAUNCH_SHELL" => args.shell = Some(value),
                "DESKTOP_LAUNCH_TAB" => args.tab = Some(value),
                "DESKTOP_LAUNCH_THEME" => {
                    args.theme = Some(theme::ThemeMode::from_str_lossy(&value));
                }
                "DESKTOP_LAUNCH_DRAWER" => args.drawer = true,
                "DESKTOP_LAUNCH_OPEN_LOGS" => args.open_logs = true,
                "DESKTOP_LAUNCH_TEST_SHELL" => args.test_shell = Some(value),
                "DESKTOP_LAUNCH_OPEN_NEW_SHELL" => args.open_new_shell = true,
                _ => {}
            }
        }
        args
    }
}

struct PendingInlineTest {
    shell_id: String,
    origin: ModalOwner,
    started: Instant,
    is_batch: bool,
    rx: PendingResult<ShellTestResult>,
}

/// Which flavor of shell form to open once a full profile loads.
enum ShellFormLoadKind {
    Edit,
    Clone,
}

struct ShellFormLoad {
    kind: ShellFormLoadKind,
    rx: PendingResult<ws_core::model::ShellProfile>,
}

/// Action chosen in the main-window close prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseAction {
    MinimizeToTaskbar,
    Quit,
}

/// Delete confirmation dialog state (destructive action guard).
struct DeleteConfirm {
    shell_id: String,
    label: String,
    url: String,
    deleting: bool,
    error: Option<String>,
}

pub struct DesktopApp {
    pub state: DesktopAppState,
    cli_theme_override: bool,
    backend_attached: bool,
    /// Clipboard texts queued from the event pump, flushed in the next ui pass.
    pending_clipboard: Vec<String>,
    pending_inline_tests: Vec<PendingInlineTest>,
    pending_imports: Vec<PendingResult<crate::backend::PublicShellProfile>>,
    pending_import_links: Vec<PendingResult<ws_core::model::ShellProfile>>,
    pending_share_link: Option<PendingResult<String>>,
    pending_close_shell: Option<(String, ModalOwner, PendingResult<bool>)>,
    pending_delete_shell: Option<(String, ModalOwner, PendingResult<()>)>,
    pending_theme_save: Option<PendingResult<()>>,
    delete_modal: Option<DeleteConfirm>,
    export_requested: bool,
    import_requested: bool,
    close_prompt_open: bool,
    pending_close_action: Option<CloseAction>,
    /// Open target shell form window (新建 / 编辑 / 克隆 / 数据库 Shell).
    shell_form: Option<ShellFormModal>,
    shell_form_focus_requested: bool,
    pending_shell_form_load: Option<ShellFormLoad>,
    pending_save_shell: Option<PendingResult<crate::backend::PublicShellProfile>>,
}

impl DesktopApp {
    pub fn new(backend: BackendHandle) -> Self {
        Self::with_launch(backend, CliLaunchArgs::default())
    }

    pub fn with_launch(backend: BackendHandle, launch: CliLaunchArgs) -> Self {
        let mut state = DesktopAppState::new(backend);

        // Initial theme: CLI override > persisted setting > dark.
        let mut cli_theme_override = false;
        if let Some(mode) = launch.theme {
            state.theme = mode;
            cli_theme_override = true;
        } else if let Some(Ok(Some(value))) =
            state.backend.get_setting(SETTING_THEME_KEY).try_recv()
        {
            state.theme = theme::ThemeMode::from_str_lossy(&value);
        }

        state.request_refresh_all();
        if launch.open_logs {
            state.log_panel_open = true;
        }

        if let Some(shell_id) = launch.shell {
            state.open_workbench(
                &shell_id,
                launch
                    .tab
                    .as_deref()
                    .and_then(crate::ui::next::state::WorkbenchTab::from_str_lossy),
            );
        } else if let Some(kind) = launch.tool {
            state.open_tool(kind);
        } else if let Some(page) = launch.page {
            state.open_page(page);
        }
        if launch.drawer {
            state.open_tool(ToolWindowKind::Tasks);
        }
        if let Some(shell_id) = launch.test_shell {
            state.emit_event(UiEvent::TestShell(shell_id));
        }

        Self {
            state,
            cli_theme_override,
            backend_attached: false,
            pending_clipboard: Vec::new(),
            pending_inline_tests: Vec::new(),
            pending_imports: Vec::new(),
            pending_import_links: Vec::new(),
            pending_share_link: None,
            pending_close_shell: None,
            pending_delete_shell: None,
            pending_theme_save: None,
            delete_modal: None,
            export_requested: false,
            import_requested: false,
            close_prompt_open: false,
            pending_close_action: None,
            shell_form: None,
            shell_form_focus_requested: false,
            pending_shell_form_load: None,
            pending_save_shell: None,
        }
    }

    // ---- window identity helpers -------------------------------------------

    fn target_window(shell_id: &str) -> Window {
        Window::named(format!("target-{shell_id}"))
    }

    fn shell_form_window() -> Window {
        Window::named("shell_form")
    }

    /// Which state entry (if any) does this OS window belong to?
    fn owner_of(&self, window: &Window) -> WindowOwner {
        if *window == Window::MAIN {
            return WindowOwner::Main;
        }
        for shell_id in self.state.open_target_windows.keys() {
            if *window == Self::target_window(shell_id) {
                return WindowOwner::Target(shell_id.clone());
            }
        }
        if self.shell_form.is_some() && *window == Self::shell_form_window() {
            return WindowOwner::ShellForm;
        }
        WindowOwner::Unknown
    }
}

enum WindowOwner {
    Main,
    Target(String),
    ShellForm,
    Unknown,
}

impl DesktopApp {
    // ---- backend polling ----------------------------------------------------

    /// Polls in-flight async results (inline & batch tests, imports, deletes, ...).
    fn poll_futures(&mut self) {
        // Shell form save: on success close the form, refresh the list and toast.
        if let Some(res) = PendingResult::poll_slot(&mut self.pending_save_shell) {
            match res {
                Ok(saved) => {
                    self.state.selected_shell_id = Some(saved.id.clone());
                    let label = if saved.remark.is_empty() {
                        saved.url.as_str()
                    } else {
                        saved.remark.as_str()
                    };
                    self.state.toast_success(format!("目标已保存: {label}"));
                    self.state
                        .push_log(LogLevel::Info, format!("已保存目标 {}", saved.id));
                    self.shell_form = None;
                    self.state.pending_shells = Some(self.state.backend.list_shells());
                }
                Err(e) => {
                    let msg = format!("保存失败: {e}");
                    if let Some(modal) = &mut self.shell_form {
                        modal.error = Some(msg.clone());
                        modal.saving = false;
                    }
                    self.state.toast_error(msg);
                }
            }
        }

        // Shell form edit/clone profile load.
        if let Some(mut load) = self.pending_shell_form_load.take() {
            match load.rx.try_recv() {
                Some(Ok(profile)) => {
                    let modal = match load.kind {
                        ShellFormLoadKind::Edit => ShellFormModal::from_existing(&profile),
                        ShellFormLoadKind::Clone => ShellFormModal::from_clone(&profile),
                    };
                    self.shell_form = Some(modal);
                    self.shell_form_focus_requested = true;
                }
                Some(Err(e)) => self.state.toast_error(format!("加载目标配置失败: {e}")),
                None => self.pending_shell_form_load = Some(load),
            }
        }

        // Shell form draft test (footer feedback strip).
        if let Some(modal) = &mut self.shell_form {
            if let Some(res) = PendingResult::poll_slot(&mut modal.test_pending) {
                let elapsed = modal
                    .test_started
                    .map(|t| t.elapsed().as_millis() as u64)
                    .unwrap_or(0);
                match res {
                    Ok(tr) => {
                        let lat = tr.latency_ms.max(elapsed);
                        self.state.record_op("测试连接", lat);
                        if tr.connected {
                            modal.test_error = None;
                            modal.test_status = Some(format!(
                                "连通正常 ({lat} ms) · {} · {}",
                                tr.info.os, tr.info.user
                            ));
                            if !modal.id.is_empty() {
                                self.state
                                    .mark_shell_online(&modal.id, Some(tr.info), Some(lat));
                            }
                        } else {
                            modal.test_status = None;
                            modal.test_error = Some("端点返回未连通状态".to_string());
                        }
                    }
                    Err(e) => {
                        modal.test_status = None;
                        modal.test_error = Some(e.to_string());
                    }
                }
            }
        }

        if let Some(res) = PendingResult::poll_slot(&mut self.pending_share_link) {
            match res {
                Ok(link) => {
                    self.pending_clipboard.push(link.clone());
                    let preview: String = link.chars().take(48).collect();
                    self.state
                        .toast_success(format!("已复制分享链接: {preview}..."));
                    self.state
                        .push_log(LogLevel::Info, "已生成并复制目标分享链接".to_string());
                }
                Err(e) => self.state.toast_error(format!("生成分享链接失败: {e}")),
            }
        }

        // Inline & batch tests.
        let mut still_running = Vec::new();
        for mut pending in std::mem::take(&mut self.pending_inline_tests) {
            match pending.rx.try_recv() {
                Some(Ok(res)) => {
                    let elapsed = res
                        .latency_ms
                        .max(pending.started.elapsed().as_millis() as u64);
                    self.state.record_op("测试连接", elapsed);
                    if res.connected {
                        let summary = format!(
                            "{} ({})",
                            if res.info.hostname.is_empty() {
                                res.info.os.as_str()
                            } else {
                                res.info.hostname.as_str()
                            },
                            res.info.user
                        );
                        self.state.mark_shell_online(
                            &pending.shell_id,
                            Some(res.info),
                            Some(elapsed),
                        );
                        if !pending.is_batch {
                            self.state.toast_for_owner(
                                pending.origin,
                                ToastLevel::Success,
                                format!("连接成功 ({elapsed} ms): {summary}"),
                            );
                        }
                        self.state.push_log(
                            LogLevel::Info,
                            format!(
                                "目标 {} 连通正常 ({elapsed} ms): {summary}",
                                pending.shell_id
                            ),
                        );
                    } else {
                        self.state
                            .mark_shell_offline(&pending.shell_id, "端点未建立会话");
                        if !pending.is_batch {
                            self.state.toast_for_owner(
                                pending.origin,
                                ToastLevel::Warning,
                                "目标未建立连通",
                            );
                        }
                    }
                    if pending.is_batch {
                        if let Some(progress) = self.state.batch_test_progress.as_mut() {
                            progress.completed = progress.completed.saturating_add(1);
                            if res.connected {
                                progress.online = progress.online.saturating_add(1);
                            } else {
                                progress.offline = progress.offline.saturating_add(1);
                            }
                            progress
                                .remaining_ids
                                .retain(|rid| rid != &pending.shell_id);
                        }
                    }
                }
                Some(Err(e)) => {
                    let elapsed = pending.started.elapsed().as_millis() as u64;
                    let msg = e.to_string();
                    self.state
                        .mark_shell_offline(&pending.shell_id, msg.clone());
                    self.state.record_op("连接失败", elapsed);
                    if !pending.is_batch {
                        self.state.toast_for_owner(
                            pending.origin,
                            ToastLevel::Error,
                            format!("连接测试失败: {msg}"),
                        );
                    }
                    self.state.push_log(
                        LogLevel::Error,
                        format!("测试目标 {} 失败: {msg}", pending.shell_id),
                    );
                    if pending.is_batch {
                        if let Some(progress) = self.state.batch_test_progress.as_mut() {
                            progress.completed = progress.completed.saturating_add(1);
                            progress.offline = progress.offline.saturating_add(1);
                            progress
                                .remaining_ids
                                .retain(|rid| rid != &pending.shell_id);
                        }
                    }
                }
                None => still_running.push(pending),
            }
        }
        self.pending_inline_tests = still_running;

        let batch_done = self
            .state
            .batch_test_progress
            .as_ref()
            .is_some_and(|p| p.remaining_ids.is_empty() || p.completed >= p.total);
        if batch_done {
            if let Some(done) = self.state.batch_test_progress.take() {
                let summary = format!("批量测活完成：在线 {} / 离线 {}", done.online, done.offline);
                if done.offline == 0 {
                    self.state.toast_success(summary.clone());
                } else if done.online == 0 {
                    self.state.toast_warning(summary.clone());
                } else {
                    self.state.toast_info(summary.clone());
                }
                self.state.push_log(LogLevel::Info, summary);
            }
        }

        if let Some((shell_id, origin, mut rx)) = self.pending_close_shell.take() {
            match rx.try_recv() {
                Some(Ok(closed)) => {
                    self.state
                        .shell_states
                        .insert(shell_id.clone(), TargetConnState::Unknown);
                    self.state.toast_for_owner(
                        origin,
                        ToastLevel::Info,
                        if closed {
                            "已关闭远端会话"
                        } else {
                            "该目标当前无活跃会话"
                        },
                    );
                    self.state.pending_health = Some(self.state.backend.health());
                }
                Some(Err(e)) => {
                    self.state.toast_for_owner(
                        origin,
                        ToastLevel::Error,
                        format!("关闭会话失败: {e}"),
                    );
                }
                None => self.pending_close_shell = Some((shell_id, origin, rx)),
            }
        }

        if let Some((deleted_id, origin, mut rx)) = self.pending_delete_shell.take() {
            match rx.try_recv() {
                Some(Ok(())) => {
                    self.state.shell_states.remove(&deleted_id);
                    if self.state.selected_shell_id.as_deref() == Some(deleted_id.as_str()) {
                        self.state.selected_shell_id = None;
                    }
                    self.state.close_target_window(&deleted_id);
                    self.state.close_tab(&format!("workbench:{deleted_id}"));
                    self.delete_modal = None;
                    self.state
                        .toast_for_owner(origin, ToastLevel::Warning, "目标已删除");
                    self.state
                        .push_log(LogLevel::Warn, format!("已删除目标 {deleted_id}"));
                    self.state.pending_shells = Some(self.state.backend.list_shells());
                }
                Some(Err(e)) => {
                    let msg = format!("删除失败: {e}");
                    if let Some(m) = &mut self.delete_modal {
                        m.deleting = false;
                        m.error = Some(msg.clone());
                    }
                    self.state.toast_for_owner(origin, ToastLevel::Error, msg);
                }
                None => self.pending_delete_shell = Some((deleted_id, origin, rx)),
            }
        }

        if let Some(res) = PendingResult::poll_slot(&mut self.pending_theme_save) {
            let _ = res;
        }

        if !self.pending_imports.is_empty() {
            let mut next_imports = Vec::new();
            let mut imported_any = false;
            for mut rx in std::mem::take(&mut self.pending_imports) {
                match rx.try_recv() {
                    Some(Ok(_)) => {
                        imported_any = true;
                    }
                    Some(Err(e)) => {
                        self.state.toast_error(format!("导入目标失败: {e}"));
                    }
                    None => next_imports.push(rx),
                }
            }
            self.pending_imports = next_imports;
            if imported_any && self.pending_imports.is_empty() {
                self.state.toast_success("目标配置导入完成");
                self.state.pending_shells = Some(self.state.backend.list_shells());
            }
        }

        let mut import_link_results = Vec::new();
        self.pending_import_links
            .retain_mut(|rx| match rx.try_recv() {
                None => true,
                Some(result) => {
                    import_link_results.push(result);
                    false
                }
            });
        for result in import_link_results {
            match result {
                Ok(profile) => {
                    let mut modal = ShellFormModal::from_existing(&profile);
                    modal.is_edit = false;
                    modal.id.clear();
                    if modal.remark.trim().is_empty() {
                        modal.remark = "分享目标".to_string();
                    }
                    // A C2 profile embedded in the link may have been created; refresh list.
                    self.state.pending_c2_profiles = None;
                    self.open_new_shell_form(modal);
                    self.state.toast_info("已解析分享链接，确认参数后保存目标");
                }
                Err(e) => {
                    self.state.toast_error(format!("导入分享链接失败: {e}"));
                }
            }
        }
    }

    // ---- UI event pump -------------------------------------------------------

    fn process_ui_events(&mut self) {
        let events = self.state.drain_events();
        for ev in events {
            match ev {
                UiEvent::OpenPage(page) => {
                    if matches!(page, PageKind::AuditTasks | PageKind::Tasks) {
                        self.state.pending_tasks = Some(self.state.backend.list_tasks());
                        self.state.pending_transfers = Some(self.state.backend.list_transfers());
                    }
                    self.state.open_page(page);
                }
                UiEvent::OpenTool(kind) => {
                    let was_open = self.state.is_tool_window_open(kind);
                    if kind == ToolWindowKind::Generator && !was_open {
                        crate::ui::next::pages::generator::clear_generation_result(&mut self.state);
                    }
                    if matches!(kind, ToolWindowKind::AuditTasks | ToolWindowKind::Tasks) {
                        self.state.pending_tasks = Some(self.state.backend.list_tasks());
                        self.state.pending_transfers = Some(self.state.backend.list_transfers());
                    }
                    self.state.open_tool(kind);
                }
                UiEvent::OpenWorkbench { shell_id, tab } => {
                    self.state.open_workbench(&shell_id, tab);
                }
                UiEvent::CloseTab(id) => {
                    self.state.close_tab(&id);
                }
                UiEvent::CopyShellLink(id) => {
                    self.pending_share_link = Some(self.state.backend.share_shell_link(id));
                }
                UiEvent::ImportShellLink(link) => {
                    let rx = self.state.backend.import_shell_link(link);
                    self.pending_import_links.push(rx);
                }
                UiEvent::CloseTargetWindow(shell_id) => {
                    self.state.close_target_window(&shell_id);
                }
                UiEvent::FocusTargetWindow(shell_id) => {
                    if let Some(win) = self.state.open_target_windows.get_mut(&shell_id) {
                        win.focus_requested = true;
                    } else if self.state.find_shell(&shell_id).is_some() {
                        self.state.open_workbench(&shell_id, None);
                    }
                }
                UiEvent::CloseAllTargetWindows => {
                    self.state.close_all_target_windows();
                }
                UiEvent::CloseAllTabs => {
                    self.state.close_all_tabs();
                }
                UiEvent::FocusMainWindow => {
                    self.state.main_focus_requested = true;
                }
                UiEvent::OpenCreateShellModal => {
                    self.open_new_shell_form(ShellFormModal::new_create());
                }
                UiEvent::OpenCreateDatabaseShellModal => {
                    self.open_new_shell_form(ShellFormModal::new_database_shell());
                }
                UiEvent::OpenCreateShellModalPrefilled {
                    pass,
                    key,
                    c2_profile,
                    filename,
                } => {
                    self.open_new_shell_form(ShellFormModal::new_prefilled(
                        pass, key, c2_profile, filename,
                    ));
                }
                UiEvent::OpenEditShellModal(id) => {
                    if self.state.pending_c2_profiles.is_none() {
                        self.state.pending_c2_profiles =
                            Some(self.state.backend.list_available_c2_profiles());
                    }
                    if self.state.find_shell(&id).is_some() {
                        self.pending_shell_form_load = Some(ShellFormLoad {
                            kind: ShellFormLoadKind::Edit,
                            rx: self.state.backend.get_shell_full(id),
                        });
                    } else {
                        self.state.toast_warning("未找到目标配置");
                    }
                }
                UiEvent::OpenCloneShellModal(id) => {
                    if self.state.pending_c2_profiles.is_none() {
                        self.state.pending_c2_profiles =
                            Some(self.state.backend.list_available_c2_profiles());
                    }
                    if self.state.find_shell(&id).is_some() {
                        self.pending_shell_form_load = Some(ShellFormLoad {
                            kind: ShellFormLoadKind::Clone,
                            rx: self.state.backend.get_shell_full(id),
                        });
                    } else {
                        self.state.toast_warning("未找到要复制的目标配置");
                    }
                }
                UiEvent::ShellFormSave => {
                    let Some(modal) = self.shell_form.as_mut() else {
                        continue;
                    };
                    if modal.saving {
                        continue;
                    }
                    if modal.validate() {
                        let profile = modal.to_shell_profile();
                        modal.saving = true;
                        modal.error = None;
                        let rx = self.state.backend.save_shell(profile);
                        self.pending_save_shell = Some(rx);
                    } else {
                        modal.tab = modal.first_invalid_tab();
                    }
                }
                UiEvent::ShellFormTest => {
                    let Some(modal) = self.shell_form.as_mut() else {
                        continue;
                    };
                    if modal.saving || modal.test_pending.is_some() {
                        continue;
                    }
                    if modal.validate() {
                        let profile = modal.to_shell_profile();
                        modal.error = None;
                        modal.test_status = None;
                        modal.test_error = None;
                        modal.test_started = Some(Instant::now());
                        let rx = self.state.backend.test_shell_profile(profile);
                        modal.test_pending = Some(rx);
                    } else {
                        modal.tab = modal.first_invalid_tab();
                    }
                }
                UiEvent::ShellFormClose => {
                    self.shell_form = None;
                    self.shell_form_focus_requested = false;
                }
                UiEvent::TestShell(id) => {
                    self.state
                        .shell_states
                        .insert(id.clone(), TargetConnState::Testing);
                    let rx = self.state.backend.test_shell(&id);
                    self.pending_inline_tests.push(PendingInlineTest {
                        shell_id: id,
                        origin: ModalOwner::Main,
                        started: Instant::now(),
                        is_batch: false,
                        rx,
                    });
                }
                UiEvent::OpenTestShellModal(_) => {
                    self.state
                        .toast_info("连接诊断详情将在下个迁移批次启用（弹窗迁移中）");
                }
                // (the shell form handles its own draft test via ShellFormTest)
                UiEvent::BatchTestAllShells => {
                    let ids: Vec<String> = self.state.shells.iter().map(|s| s.id.clone()).collect();
                    self.start_batch_test(ids);
                }
                UiEvent::BatchTestShells(ids) => {
                    self.start_batch_test(ids);
                }
                UiEvent::CancelBatchTests => {
                    self.cancel_batch_test();
                }
                UiEvent::ConfirmDeleteShell(id) => {
                    if let Some(shell) = self.state.find_shell(&id) {
                        let label = if shell.remark.trim().is_empty() {
                            shell.url.clone()
                        } else {
                            shell.remark.clone()
                        };
                        self.delete_modal = Some(DeleteConfirm {
                            shell_id: id,
                            label,
                            url: shell.url.clone(),
                            deleting: false,
                            error: None,
                        });
                    }
                }
                UiEvent::CloseShellSession(id) => {
                    let rx = self.state.backend.close_shell(&id);
                    self.pending_close_shell = Some((id, ModalOwner::Main, rx));
                }
                UiEvent::OpenTasksDrawer { tab } => {
                    self.state.tasks_drawer_tab = tab;
                    self.state.open_tool(ToolWindowKind::Tasks);
                    self.state.pending_tasks = Some(self.state.backend.list_tasks());
                    self.state.pending_transfers = Some(self.state.backend.list_transfers());
                }
                UiEvent::OpenZipModal { .. } => {
                    self.state
                        .toast_info("压缩包管理将在下个迁移批次启用（弹窗迁移中）");
                }
                UiEvent::OpenShortcutsModal => {
                    self.state
                        .toast_info("快捷键说明将在下个迁移批次启用（弹窗迁移中）");
                }
                UiEvent::ToggleSidebar => {
                    self.state.sidebar_open = !self.state.sidebar_open;
                }
                UiEvent::ToggleTargetNav => {
                    self.state.target_nav_collapsed = !self.state.target_nav_collapsed;
                }
                UiEvent::FocusSearch => {
                    self.state.focus_search_requested = true;
                    self.state.main_focus_requested = true;
                }
                UiEvent::ExportShellsJson | UiEvent::ExportSelectedShellsJson(_) => {
                    // The save dialog is opened during the next MAIN ui pass.
                    self.export_requested = true;
                }
                UiEvent::ImportShellsJson => {
                    self.import_requested = true;
                }
                UiEvent::SetTheme(mode) => {
                    self.state.theme = mode;
                    self.cli_theme_override = false;
                    self.pending_theme_save = Some(
                        self.state
                            .backend
                            .set_setting(SETTING_THEME_KEY, mode.as_str()),
                    );
                }
                UiEvent::RefreshShells => {
                    self.state.pending_shells = Some(self.state.backend.list_shells());
                    self.state.pending_health = Some(self.state.backend.health());
                }
                UiEvent::RefreshTasks => {
                    self.state.pending_tasks = Some(self.state.backend.list_tasks());
                    self.state.pending_transfers = Some(self.state.backend.list_transfers());
                }
                UiEvent::RefreshHealth => {
                    self.state.pending_health = Some(self.state.backend.health());
                }
                UiEvent::RefreshC2Profiles => {
                    self.state.pending_c2_profiles =
                        Some(self.state.backend.list_available_c2_profiles());
                }
                UiEvent::RefreshPlugins => {
                    self.state.pending_plugins = Some(self.state.backend.list_plugins());
                }
                UiEvent::Toast { level, message } => {
                    self.state.toast(level, message);
                }
                UiEvent::Log { level, message } => {
                    self.state.push_log(level, message);
                }
                UiEvent::CopyText(text) => {
                    self.pending_clipboard.push(text);
                }
            }
        }
    }

    /// Open (or replace) the shell form window with `modal`, prefetching the C2 profile list.
    fn open_new_shell_form(&mut self, mut modal: ShellFormModal) {
        if self.state.pending_c2_profiles.is_none() {
            self.state.pending_c2_profiles = Some(self.state.backend.list_available_c2_profiles());
        }
        if modal.c2_profile.is_empty() {
            if let Some(first) = self.state.c2_profiles.first() {
                modal.c2_profile = first.clone();
            }
        }
        self.shell_form = Some(modal);
        self.shell_form_focus_requested = true;
    }

    fn start_batch_test(&mut self, ids: Vec<String>) {
        let mut unique_ids = Vec::new();
        for id in ids {
            if !id.is_empty() && !unique_ids.contains(&id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() {
            self.state.toast_warning("当前没有可测试的目标");
            return;
        }

        self.pending_inline_tests.retain(|t| !t.is_batch);
        if let Some(prev) = self.state.batch_test_progress.take() {
            for id in prev.remaining_ids {
                if !unique_ids.contains(&id)
                    && matches!(
                        self.state.shell_states.get(&id),
                        Some(TargetConnState::Testing)
                    )
                {
                    self.state.shell_states.insert(id, TargetConnState::Unknown);
                }
            }
        }

        let total = unique_ids.len();
        for id in &unique_ids {
            self.state
                .shell_states
                .insert(id.clone(), TargetConnState::Testing);
            let rx = self.state.backend.test_shell(id);
            self.pending_inline_tests.push(PendingInlineTest {
                shell_id: id.clone(),
                origin: ModalOwner::Main,
                started: Instant::now(),
                is_batch: true,
                rx,
            });
        }
        self.state.batch_test_progress = Some(BatchTestProgress {
            total,
            completed: 0,
            online: 0,
            offline: 0,
            cancelled: false,
            remaining_ids: unique_ids,
        });
        self.state
            .push_log(LogLevel::Info, format!("开始批量测活，共 {total} 个目标"));
    }

    fn cancel_batch_test(&mut self) {
        self.pending_inline_tests.retain(|t| !t.is_batch);
        if let Some(mut progress) = self.state.batch_test_progress.take() {
            progress.cancelled = true;
            for id in &progress.remaining_ids {
                if matches!(
                    self.state.shell_states.get(id),
                    Some(TargetConnState::Testing)
                ) {
                    self.state
                        .shell_states
                        .insert(id.clone(), TargetConnState::Unknown);
                }
            }
            let summary = format!(
                "批量测活完成：在线 {} / 离线 {}（已取消剩余 {} 个）",
                progress.online,
                progress.offline,
                progress.remaining_ids.len()
            );
            self.state.toast_warning(summary.clone());
            self.state.push_log(LogLevel::Warn, summary);
        }
    }

    // ---- window reconciliation ----------------------------------------------

    /// Mirrors `state.open_*_windows` onto the real OS windows: opens the missing,
    /// closes the stale, and focuses any window whose focus was requested.
    fn sync_windows(&mut self, app: &mut AppControl<'_>) {
        let mut desired: Vec<(Window, cpui::Options)> = vec![(Window::MAIN, main_window_options())];

        for shell_id in self
            .state
            .open_target_windows
            .keys()
            .cloned()
            .collect::<Vec<_>>()
        {
            let title = self.state.target_window_title(&shell_id);
            let options = cpui::Options::new(title)
                .size(1240, 820)
                .min_size(920, 600)
                .appearance(appearance_for(self.state.theme));
            desired.push((Self::target_window(&shell_id), options));
        }

        if let Some(modal) = &self.shell_form {
            let title = if modal.db_mode {
                "Shell Setting"
            } else if modal.is_edit {
                "Genshin Impact — 编辑目标"
            } else {
                "Genshin Impact — 新建目标"
            };
            let options = cpui::Options::new(title)
                .size(580, 620)
                .min_size(520, 440)
                .appearance(appearance_for(self.state.theme));
            desired.push((Self::shell_form_window(), options));
        }

        let open: Vec<Window> = app.windows().to_vec();
        for (window, options) in &desired {
            if !open.contains(window) {
                app.open_window(*window, options.clone());
            }
        }
        let desired_keys: Vec<Window> = desired.into_iter().map(|(w, _)| w).collect();
        for window in open {
            if !desired_keys.contains(&window) {
                app.close_window(window);
            }
        }

        // Focus requests: main or target windows.
        if self.state.main_focus_requested {
            app.focus_window(Window::MAIN);
            self.state.main_focus_requested = false;
        }
        for (shell_id, win) in self.state.open_target_windows.iter_mut() {
            if std::mem::take(&mut win.focus_requested) {
                app.focus_window(Self::target_window(shell_id));
            }
        }
        if self.shell_form_focus_requested {
            app.focus_window(Self::shell_form_window());
            self.shell_form_focus_requested = false;
        }
    }
}

fn render_main_tabs(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    ui.column()
        .w_fill()
        .h(MAIN_TAB_BAR_H)
        .bg(palette.bg_base)
        .children(|ui| {
            ui.row()
                .w_fill()
                .h_fill()
                .px(8)
                .gap(4)
                .items_center()
                .children(|ui| {
                    let tabs = state.tabs.clone();
                    for tab in &tabs {
                        let active = state.active_tab_id == tab.id;
                        ui.row().gap(2).items_center().children(|ui| {
                            let mut btn = ui.button(tab.title.as_str()).small();
                            btn = if active { btn.primary() } else { btn.ghost() };
                            if btn.clicked() {
                                if let WorkspaceTabKind::Page(page) = &tab.kind {
                                    state.emit_event(UiEvent::OpenPage(*page));
                                }
                            }
                            if tab.closable {
                                let close = ui.button("×").ghost().small().tooltip("关闭标签页");
                                if close.clicked() {
                                    state.emit_event(UiEvent::CloseTab(tab.id.clone()));
                                }
                            }
                        });
                    }
                });
        });
    ui.column().w_fill().h(1.0).bg(palette.border);
}

fn appearance_for(mode: theme::ThemeMode) -> Appearance {
    if mode.is_dark() {
        Appearance::Dark
    } else {
        Appearance::Light
    }
}

fn main_window_options() -> cpui::Options {
    cpui::Options::new("Genshin Impact")
        .size(1280, 780)
        .min_size(960, 600)
}

impl App for DesktopApp {
    fn update(&mut self, app: &mut AppControl<'_>) {
        // Attach the repaint waker exactly once: backend completions must wake
        // the event loop even while idle.
        if !self.backend_attached {
            self.state.backend.attach_waker(app.waker());
            self.backend_attached = true;
            self.state
                .push_log(LogLevel::Info, "桌面端已启动（cpui 渲染）");
        }

        self.state.poll_backend();
        self.poll_futures();
        self.process_ui_events();

        match self.pending_close_action.take() {
            Some(CloseAction::Quit) => {
                self.close_prompt_open = false;
                app.quit();
                return;
            }
            Some(CloseAction::MinimizeToTaskbar) => {
                self.close_prompt_open = false;
                self.state.main_focus_requested = false;
                for win in self.state.open_target_windows.values_mut() {
                    win.focus_requested = false;
                }
                self.shell_form_focus_requested = false;
                let windows = app.windows().to_vec();
                for window in windows {
                    app.minimize_window(window);
                }
            }
            None => {}
        }

        self.sync_windows(app);

        if app.windows().is_empty() {
            app.quit();
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        // The main window close button opens the minimize/exit prompt instead of
        // closing immediately; target windows and the shell form close normally.
        match self.owner_of(&window) {
            WindowOwner::Main => {
                self.close_prompt_open = true;
                return false;
            }
            WindowOwner::Target(shell_id) => {
                self.state.close_target_window(&shell_id);
            }
            WindowOwner::ShellForm => {
                self.shell_form = None;
                self.shell_form_focus_requested = false;
            }
            WindowOwner::Unknown => {}
        }
        true
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        // Interactions during a frame queue events into state; App::update drains them
        // (opens windows, starts tasks, ...), but it only runs when the loop is woken, so
        // request a wake now instead of waiting for the next backend event.
        if self.state.has_pending_events() {
            ui.waker().wake();
        }

        let p = palette(self.state.theme);
        ui.set_theme(theme::cpui_theme(&p));
        ui.set_appearance(appearance_for(self.state.theme));

        let window = ui.window();
        match self.owner_of(&window) {
            WindowOwner::Main => self.main_window(ui),
            WindowOwner::Target(shell_id) => {
                self.state.current_viewport_owner = ModalOwner::Target(shell_id.clone());
                workbench::render_target_window(ui, &mut self.state, &shell_id);
                self.render_toasts(ui, ModalOwner::Target(shell_id));
            }
            WindowOwner::ShellForm => {
                self.state.current_viewport_owner = ModalOwner::Main;
                let state = &mut self.state;
                if let Some(modal) = self.shell_form.as_mut() {
                    shell_form::render_window(ui, state, modal);
                }
            }
            WindowOwner::Unknown => {
                ui.column().fill().p(20).children(|ui| {
                    ui.heading("未知窗口");
                });
            }
        }
    }
}

impl DesktopApp {
    fn main_window(&mut self, ui: &mut Ui<'_>) {
        self.state.current_viewport_owner = ModalOwner::Main;

        // Flush clipboard requests queued from the event pump.
        for text in std::mem::take(&mut self.pending_clipboard) {
            ui.copy_text(text);
        }

        // File dialogs requested through the event pump.
        if std::mem::take(&mut self.export_requested) {
            ui.show_file_dialog(
                EXPORT_DIALOG_KEY,
                cpui::FileDialog::save_file()
                    .file_name("ws-next-targets.json")
                    .filter("JSON", &["json"]),
            );
        }
        if let Some(paths) = ui.file_dialog_result(EXPORT_DIALOG_KEY) {
            if let Some(path) = paths.first().cloned() {
                self.export_shells_json_to(path);
            }
        }
        if std::mem::take(&mut self.import_requested) {
            ui.show_file_dialog(
                IMPORT_DIALOG_KEY,
                cpui::FileDialog::open_file().filter("JSON", &["json"]),
            );
        }
        if let Some(paths) = ui.file_dialog_result(IMPORT_DIALOG_KEY) {
            if let Some(path) = paths.first().cloned() {
                self.import_shells_json_from(&path);
            }
        }

        ui.column().fill().children(|ui| {
            // Top: menu bar + command bar + global page tab strip.
            topbar::render(ui, &mut self.state);
            render_main_tabs(ui, &mut self.state);
            // Middle: active tab page fills the remaining area.
            ui.column().fill().children(|ui| {
                let page = self.state.active_page();
                pages::render(ui, page, &mut self.state);
            });
            // Bottom: status strip (+ optional log drawer).
            statusbar::render(ui, &mut self.state);
        });

        self.render_delete_dialog(ui);
        self.render_close_prompt_dialog(ui);
        self.render_toasts(ui, ModalOwner::Main);
    }

    fn export_shells_json_to(&mut self, path: std::path::PathBuf) {
        let targets: Vec<&crate::backend::PublicShellProfile> = self.state.shells.iter().collect();
        if targets.is_empty() {
            self.state.toast_warning("当前没有可导出的目标配置");
            return;
        }
        match serde_json::to_string_pretty(&targets) {
            Ok(json) => match std::fs::write(&path, json) {
                Ok(()) => {
                    self.state.toast_success(format!(
                        "已导出 {} 个目标配置到 {}",
                        targets.len(),
                        path.display()
                    ));
                }
                Err(e) => self.state.toast_error(format!("写入文件失败: {e}")),
            },
            Err(e) => self.state.toast_error(format!("序列化失败: {e}")),
        }
    }

    fn import_shells_json_from(&mut self, path: &std::path::Path) {
        let content = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                self.state.toast_error(format!("读取文件失败: {e}"));
                return;
            }
        };
        let profiles: Vec<ws_core::model::ShellProfile> = if let Ok(list) =
            serde_json::from_str::<Vec<ws_core::model::ShellProfile>>(&content)
        {
            list
        } else if let Ok(single) = serde_json::from_str::<ws_core::model::ShellProfile>(&content) {
            vec![single]
        } else {
            self.state
                .toast_error("JSON 格式无效，无法识别为目标配置列表");
            return;
        };

        if profiles.is_empty() {
            self.state.toast_warning("导入文件中未包含目标配置");
            return;
        }
        let count = profiles.len();
        for mut p in profiles {
            p.id.clear();
            self.pending_imports.push(self.state.backend.save_shell(p));
        }
        self.state.toast_info(format!("正在导入 {count} 个目标..."));
    }

    fn render_delete_dialog(&mut self, ui: &mut Ui<'_>) {
        let mut cancelled = false;
        {
            let Some(modal) = self.delete_modal.as_mut() else {
                return;
            };
            if !modal.deleting && !ui.is_dialog_open(DELETE_DIALOG_KEY) {
                ui.open_dialog(DELETE_DIALOG_KEY);
            }
            let mut description = format!("即将删除目标配置，删除后无法恢复：\n{}", modal.url);
            if let Some(err) = &modal.error {
                description = format!("{description}\n\n删除失败：{err}");
            }
            let dialog = ui
                .alert_dialog(DELETE_DIALOG_KEY, format!("删除目标「{}」", modal.label))
                .description(description)
                .confirm("删除")
                .danger();
            if dialog.confirmed() && !modal.deleting {
                modal.deleting = true;
                modal.error = None;
                let id = modal.shell_id.clone();
                let pending = self.state.backend.delete_shell(&id);
                self.pending_delete_shell = Some((id, ModalOwner::Main, pending));
            }
            if !modal.deleting && ui.dialog_dismissed(DELETE_DIALOG_KEY) {
                cancelled = true;
            }
        }
        if cancelled {
            self.delete_modal = None;
        }
    }

    fn render_close_prompt_dialog(&mut self, ui: &mut Ui<'_>) {
        if self.close_prompt_open && !ui.is_dialog_open(CLOSE_DIALOG_KEY) {
            ui.open_dialog(CLOSE_DIALOG_KEY);
        }
        enum Choice {
            Cancel,
            Minimize,
            Quit,
        }
        let mut choice: Option<Choice> = None;
        let _ = ui
            .dialog(CLOSE_DIALOG_KEY)
            .title("关闭 Genshin Impact")
            .children(|ui| {
                ui.column().w(360.0).gap(10).children(|ui| {
                    ui.text("关闭主窗口后，您希望：").text_sm().muted();
                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        if ui.button("取消").ghost().clicked() {
                            choice = Some(Choice::Cancel);
                        }
                        if ui.button("最小化到任务栏").outline().clicked() {
                            choice = Some(Choice::Minimize);
                        }
                        if ui.button("退出").danger().clicked() {
                            choice = Some(Choice::Quit);
                        }
                    });
                });
            });
        if ui.dialog_dismissed(CLOSE_DIALOG_KEY) {
            self.close_prompt_open = false;
        }
        match choice {
            Some(Choice::Cancel) => {
                self.close_prompt_open = false;
                ui.close_dialog(CLOSE_DIALOG_KEY);
            }
            Some(Choice::Minimize) => {
                self.close_prompt_open = false;
                ui.close_dialog(CLOSE_DIALOG_KEY);
                self.pending_close_action = Some(CloseAction::MinimizeToTaskbar);
                ui.waker().wake();
            }
            Some(Choice::Quit) => {
                self.close_prompt_open = false;
                ui.close_dialog(CLOSE_DIALOG_KEY);
                self.pending_close_action = Some(CloseAction::Quit);
                ui.waker().wake();
            }
            None => {}
        }
    }

    fn render_toasts(&mut self, ui: &mut Ui<'_>, owner: ModalOwner) {
        let now = crate::ui::next::state::now_secs();
        let visible: Vec<ToastItem> = self
            .state
            .toasts
            .iter()
            .filter(|t| t.owner == owner && t.expires_at_secs > now)
            .cloned()
            .collect();
        for toast in visible {
            let duration = std::time::Duration::from_secs(toast.duration_secs.max(1.0) as u64);
            let t = match toast.level {
                ToastLevel::Info => ui.toast(&toast.message).primary(),
                ToastLevel::Success => ui.toast(&toast.message).success(),
                ToastLevel::Warning => ui.toast(&toast.message).warning(),
                ToastLevel::Error => ui.toast(&toast.message).danger(),
            };
            t.key(toast.id).duration(duration);
        }
        if !self.state.toasts.is_empty() {
            ui.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_main_window_requests_prompt_instead_of_closing() {
        let backend = BackendHandle::new_in_memory().expect("in-memory");
        let mut app = DesktopApp::new(backend);
        assert!(!App::close_requested(&mut app, Window::MAIN));
        assert!(app.close_prompt_open);

        app.state.open_workbench("s1", None);
        let target = DesktopApp::target_window("s1");
        assert!(App::close_requested(&mut app, target));
        assert!(!app.state.is_target_window_open("s1"));

        // A second main-window close request keeps the prompt open without quitting.
        assert!(!App::close_requested(&mut app, Window::MAIN));
        assert!(app.close_prompt_open);
    }

    #[test]
    fn global_tools_open_as_closable_main_tabs() {
        let backend = BackendHandle::new_in_memory().expect("in-memory");
        let mut app = DesktopApp::new(backend);
        assert_eq!(app.state.tabs.len(), 1);
        assert_eq!(app.state.active_page(), PageKind::Home);

        app.state.open_tool(ToolWindowKind::Generator);
        assert_eq!(app.state.tabs.len(), 2);
        assert_eq!(app.state.active_page(), PageKind::Generator);
        assert_eq!(app.state.open_window_total(), 1);

        // Reopening focuses the existing tab instead of adding a duplicate.
        app.state.open_tool(ToolWindowKind::Generator);
        assert_eq!(app.state.tabs.len(), 2);

        app.state.open_page(PageKind::Tasks);
        assert!(app.state.tasks_drawer_open);
        assert_eq!(app.state.active_page(), PageKind::Tasks);

        app.state.close_tool_window(ToolWindowKind::Tasks);
        assert!(!app.state.tasks_drawer_open);
        assert_eq!(app.state.active_page(), PageKind::Generator);

        app.state.close_all_tabs();
        assert_eq!(app.state.tabs.len(), 1);
        assert_eq!(app.state.active_page(), PageKind::Home);
        assert_eq!(app.state.open_window_total(), 0);
    }
}
