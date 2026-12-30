//! Main `eframe::App` multi-window desktop host (`Window 1 MainActivity` + `Window 2+ ShellManage` + standalone tool OS windows).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::backend::{
    BackendHandle, ChunkConfig, PendingResult, ProxyConfig, PublicShellProfile, RuntimeKind,
    ServerMode, ShellAuth, ShellProfile, ShellTestResult, TextEncoding, Timeouts,
};
use crate::ui::components::{
    code_block, confirm_dialog_window, copy_to_clipboard, error_banner, framed_container,
    ghost_button, hline, icon_button, primary_button, secondary_button, status_badge,
    underline_tab, BadgeTone, ConfirmDialogOutcome, ConfirmDialogSpec, ConfirmTone, IconKind,
};
use crate::ui::fonts::configure_fonts;
use crate::ui::state::{
    now_secs, BatchTestProgress, DesktopAppState, LogLevel, ModalOwner, PageKind, TargetConnState,
    TasksDrawerTab, ToastLevel, ToolWindowKind, UiEvent, WorkbenchTab, ZipModalMode,
};
use crate::ui::statusbar::{status_tokens, status_vline};
use crate::ui::theme::{apply_theme, metrics, semibold_font_for, Palette, ThemeMode};
use crate::ui::{statusbar, tasks_drawer, topbar};

const SETTING_THEME_KEY: &str = "ui.theme";
const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

/// Optional CLI launch arguments for deep-linking straight to a target window, tool window, or modal.
#[derive(Debug, Clone, Default)]
pub struct CliLaunchArgs {
    pub page: Option<PageKind>,
    pub tool: Option<ToolWindowKind>,
    pub shell: Option<String>,
    pub tab: Option<WorkbenchTab>,
    pub theme: Option<ThemeMode>,
    pub drawer: Option<TasksDrawerTab>,
    pub open_logs: bool,
    pub test_shell: bool,
    pub open_new_shell: bool,
}

impl CliLaunchArgs {
    pub fn parse_from_env() -> Self {
        Self::parse_iter(std::env::args().skip(1))
    }

    pub fn parse_iter<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let items: Vec<String> = args.into_iter().map(Into::into).collect();
        let mut out = Self::default();
        let mut i = 0;
        while i < items.len() {
            match items[i].as_str() {
                "--open-tool" if i + 1 < items.len() => {
                    out.tool = ToolWindowKind::from_str_lossy(&items[i + 1]);
                    i += 2;
                }
                "--page" if i + 1 < items.len() => {
                    let arg = &items[i + 1];
                    out.page = PageKind::from_str_lossy(arg);
                    out.tool = ToolWindowKind::from_str_lossy(arg);
                    i += 2;
                }
                "--open-shell" | "--shell" if i + 1 < items.len() => {
                    out.shell = Some(items[i + 1].clone());
                    i += 2;
                }
                "--tab" if i + 1 < items.len() => {
                    out.tab = WorkbenchTab::from_str_lossy(&items[i + 1]);
                    i += 2;
                }
                "--theme" if i + 1 < items.len() => {
                    out.theme = Some(ThemeMode::from_str_lossy(&items[i + 1]));
                    i += 2;
                }
                "--drawer" if i + 1 < items.len() => {
                    let v = items[i + 1].trim().to_ascii_lowercase();
                    out.drawer = Some(if v == "transfers" {
                        TasksDrawerTab::Transfers
                    } else {
                        TasksDrawerTab::Tasks
                    });
                    i += 2;
                }
                "--logs" => {
                    out.open_logs = true;
                    i += 1;
                }
                "--test-shell" => {
                    out.test_shell = true;
                    i += 1;
                }
                "--new-shell" => {
                    out.open_new_shell = true;
                    i += 1;
                }
                _ => {
                    i += 1;
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellFormLoadKind {
    Edit,
    Clone,
}

struct ShellFormLoad {
    kind: ShellFormLoadKind,
    rx: PendingResult<ShellProfile>,
}

struct PendingInlineTest {
    shell_id: String,
    origin: ModalOwner,
    started: Instant,
    is_batch: bool,
    rx: PendingResult<ShellTestResult>,
}

pub struct DesktopApp {
    pub state: DesktopAppState,
    cli_theme_override: bool,
    pending_cli_shell: Option<(String, Option<WorkbenchTab>, bool)>,
    window_icon: Option<Arc<egui::IconData>>,
    viewport_positions: HashMap<egui::ViewportId, egui::Pos2>,
    viewport_themes: HashMap<egui::ViewportId, ThemeMode>,
    root_hwnd: Option<isize>,

    shell_form_modal: Option<ShellFormModal>,
    shell_form_focus_requested: bool,
    test_modal: Option<TestModalState>,
    delete_modal: Option<DeleteConfirmModal>,
    zip_modal: Option<ZipModalState>,
    shortcuts_modal_open: bool,
    shortcuts_modal_owner: ModalOwner,

    pending_save_shell: Option<PendingResult<PublicShellProfile>>,
    pending_delete_shell: Option<(String, ModalOwner, PendingResult<()>)>,
    pending_inline_tests: Vec<PendingInlineTest>,
    pending_close_shell: Option<(String, ModalOwner, PendingResult<bool>)>,
    pending_theme_save: Option<PendingResult<()>>,
    pending_imports: Vec<PendingResult<PublicShellProfile>>,
    pending_shell_form_load: Option<ShellFormLoad>,
    pending_share_link: Option<PendingResult<String>>,
    pending_import_link: Option<PendingResult<ShellProfile>>,
}

impl DesktopApp {
    pub fn new(cc: &eframe::CreationContext<'_>, backend: BackendHandle) -> Self {
        Self::from_egui_ctx_with_launch(&cc.egui_ctx, backend, CliLaunchArgs::parse_from_env())
    }

    pub fn from_egui_ctx(ctx: &egui::Context, backend: BackendHandle) -> Self {
        Self::from_egui_ctx_with_launch(ctx, backend, CliLaunchArgs::default())
    }

    pub fn from_egui_ctx_with_launch(
        ctx: &egui::Context,
        backend: BackendHandle,
        launch: CliLaunchArgs,
    ) -> Self {
        backend.attach_egui_ctx(ctx.clone());
        let font_report = configure_fonts(ctx);
        let window_icon = eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG)
            .ok()
            .map(Arc::new);

        let initial_theme = launch.theme.unwrap_or(ThemeMode::Dark);
        apply_theme(ctx, initial_theme);

        let mut state = DesktopAppState::new(backend);
        state.theme = initial_theme;
        state.font_report = font_report;

        state.request_refresh_all();
        if launch.theme.is_none() {
            state.pending_theme_load = Some(state.backend.get_setting(SETTING_THEME_KEY));
        }

        if let Some(kind) = launch.tool {
            state.open_tool(kind);
        } else if let Some(page) = launch.page {
            state.open_page(page);
        }
        if let Some(drawer_tab) = launch.drawer {
            state.tasks_drawer_tab = drawer_tab;
            state.open_tool(ToolWindowKind::Tasks);
        }
        if launch.open_logs {
            state.log_panel_open = true;
        }

        let (shell_form_modal, shell_form_focus_requested) = if launch.open_new_shell {
            (Some(ShellFormModal::new_create()), true)
        } else {
            (None, false)
        };

        let pending_cli_shell = launch
            .shell
            .map(|query| (query, launch.tab, launch.test_shell));

        Self {
            state,
            cli_theme_override: launch.theme.is_some(),
            pending_cli_shell,
            window_icon,
            viewport_positions: HashMap::new(),
            viewport_themes: HashMap::new(),
            root_hwnd: None,
            shell_form_modal,
            shell_form_focus_requested,
            test_modal: None,
            delete_modal: None,
            zip_modal: None,
            shortcuts_modal_open: false,
            shortcuts_modal_owner: ModalOwner::Main,
            pending_save_shell: None,
            pending_delete_shell: None,
            pending_inline_tests: Vec::new(),
            pending_close_shell: None,
            pending_theme_save: None,
            pending_imports: Vec::new(),
            pending_shell_form_load: None,
            pending_share_link: None,
            pending_import_link: None,
        }
    }

    fn is_owner_modal_open(&self, owner: &ModalOwner) -> bool {
        self.test_modal.as_ref().is_some_and(|m| &m.owner == owner)
            || self
                .delete_modal
                .as_ref()
                .is_some_and(|m| &m.owner == owner)
            || self.zip_modal.as_ref().is_some_and(|m| &m.owner == owner)
            || (self.shortcuts_modal_open && &self.shortcuts_modal_owner == owner)
    }

    fn needs_custom_modal_backdrop(&self, owner: &ModalOwner) -> bool {
        self.test_modal.as_ref().is_some_and(|m| &m.owner == owner)
            || self.zip_modal.as_ref().is_some_and(|m| &m.owner == owner)
            || (self.shortcuts_modal_open && &self.shortcuts_modal_owner == owner)
    }

    /// Unified `Esc` dismissal chain for modals owned by `owner`.
    /// Returns `true` when an active modal owned by `owner` handled (or blocked) `Esc`.
    /// A delete confirmation with `deleting == true` cannot be cancelled by `Esc`.
    fn try_dismiss_owner_modal(&mut self, owner: &ModalOwner) -> bool {
        if self.shortcuts_modal_open && &self.shortcuts_modal_owner == owner {
            self.shortcuts_modal_open = false;
            return true;
        }
        if let Some(m) = &self.delete_modal {
            if &m.owner == owner {
                if !m.deleting {
                    self.delete_modal = None;
                }
                return true;
            }
        }
        if self.test_modal.as_ref().is_some_and(|m| &m.owner == owner) {
            self.test_modal = None;
            return true;
        }
        if self.zip_modal.as_ref().is_some_and(|m| &m.owner == owner) {
            self.zip_modal = None;
            return true;
        }
        false
    }

    fn tool_window_allows_esc_close(kind: ToolWindowKind) -> bool {
        matches!(kind, ToolWindowKind::About | ToolWindowKind::Tasks)
    }

    fn normalize_modal_and_toast_owners(&mut self) {
        let is_alive = |owner: &ModalOwner,
                        targets: &BTreeMap<String, crate::ui::state::OpenTargetWindow>,
                        tools: &BTreeMap<ToolWindowKind, crate::ui::state::OpenToolWindow>|
         -> bool {
            match owner {
                ModalOwner::Main => true,
                ModalOwner::Target(id) => targets.contains_key(id),
                ModalOwner::Tool(kind) => tools.contains_key(kind),
            }
        };
        if let Some(m) = &mut self.test_modal {
            if !is_alive(
                &m.owner,
                &self.state.open_target_windows,
                &self.state.open_tool_windows,
            ) {
                m.owner = ModalOwner::Main;
            }
        }
        if let Some(m) = &mut self.delete_modal {
            if !is_alive(
                &m.owner,
                &self.state.open_target_windows,
                &self.state.open_tool_windows,
            ) {
                m.owner = ModalOwner::Main;
            }
        }
        if let Some(m) = &mut self.zip_modal {
            if !is_alive(
                &m.owner,
                &self.state.open_target_windows,
                &self.state.open_tool_windows,
            ) {
                m.owner = ModalOwner::Main;
            }
        }
        if self.shortcuts_modal_open
            && !is_alive(
                &self.shortcuts_modal_owner,
                &self.state.open_target_windows,
                &self.state.open_tool_windows,
            )
        {
            self.shortcuts_modal_owner = ModalOwner::Main;
        }
        let open_targets = &self.state.open_target_windows;
        let open_tools = &self.state.open_tool_windows;
        for toast in &mut self.state.toasts {
            if !is_alive(&toast.owner, open_targets, open_tools) {
                toast.owner = ModalOwner::Main;
            }
        }
    }

    fn centered_position_for(
        &mut self,
        root_ctx: &egui::Context,
        vp_id: egui::ViewportId,
        size: [f32; 2],
    ) -> egui::Pos2 {
        if let Some(pos) = self.viewport_positions.get(&vp_id).copied() {
            return pos;
        }
        let (outer, monitor) = root_ctx.input(|i| {
            let vp = i.viewport();
            (vp.outer_rect, vp.monitor_size)
        });
        let center = outer
            .map(|r| r.center())
            .unwrap_or_else(|| root_ctx.screen_rect().center());
        let mut pos = egui::pos2(center.x - size[0] * 0.5, center.y - size[1] * 0.5);
        if let Some(mon) = monitor {
            let main_visible = outer
                .map(|r| r.min.x >= 0.0 && r.min.y >= 0.0 && center.x >= 0.0 && center.y >= 0.0)
                .unwrap_or(true);
            if main_visible {
                let max_x = (mon.x - size[0]).max(0.0);
                let max_y = (mon.y - size[1]).max(0.0);
                pos.x = pos.x.clamp(0.0, max_x);
                pos.y = pos.y.clamp(0.0, max_y);
            }
        }
        self.viewport_positions.insert(vp_id, pos);
        pos
    }

    fn resolve_cli_shell_if_ready(&mut self) {
        let Some((query, tab, do_test)) = self.pending_cli_shell.clone() else {
            return;
        };
        if self.state.shells.is_empty() && self.state.pending_shells.is_some() {
            return;
        }
        let q_lower = query.trim().to_ascii_lowercase();
        let matched = self
            .state
            .shells
            .iter()
            .find(|s| s.id == query)
            .or_else(|| {
                self.state
                    .shells
                    .iter()
                    .find(|s| s.remark.eq_ignore_ascii_case(query.trim()))
            })
            .or_else(|| {
                self.state.shells.iter().find(|s| {
                    s.remark.to_ascii_lowercase().contains(&q_lower)
                        || s.url.to_ascii_lowercase().contains(&q_lower)
                })
            })
            .cloned();

        self.pending_cli_shell = None;
        if let Some(shell) = matched {
            self.state.open_workbench(&shell.id, tab);
            if do_test {
                let origin = if self.state.open_target_windows.contains_key(&shell.id) {
                    ModalOwner::Target(shell.id.clone())
                } else {
                    ModalOwner::Main
                };
                self.state
                    .shell_states
                    .insert(shell.id.clone(), TargetConnState::Testing);
                let rx = self.state.backend.test_shell(&shell.id);
                self.pending_inline_tests.push(PendingInlineTest {
                    shell_id: shell.id,
                    origin,
                    started: Instant::now(),
                    is_batch: false,
                    rx,
                });
            }
        } else if !q_lower.is_empty() {
            self.state.toast_warning(format!("未找到匹配目标: {query}"));
        }
    }

    fn poll_shell_futures(&mut self, ctx: &egui::Context) {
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
                    self.shell_form_modal = None;
                    self.state.pending_shells = Some(self.state.backend.list_shells());
                }
                Err(e) => {
                    let msg = format!("保存失败: {e}");
                    if let Some(modal) = &mut self.shell_form_modal {
                        modal.error = Some(msg.clone());
                        modal.saving = false;
                    }
                    self.state.toast_error(msg);
                }
            }
        }

        if let Some(res) = PendingResult::poll_slot(&mut self.pending_share_link) {
            match res {
                Ok(link) => {
                    ctx.copy_text(link.clone());
                    let preview: String = link.chars().take(48).collect();
                    self.state
                        .toast_success(format!("已复制分享链接: {preview}..."));
                    self.state
                        .push_log(LogLevel::Info, "已生成并复制目标分享链接".to_string());
                }
                Err(e) => self.state.toast_error(format!("生成分享链接失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut self.pending_import_link) {
            match res {
                Ok(profile) => {
                    let mut modal = ShellFormModal::from_existing(&profile);
                    modal.is_edit = false;
                    modal.id.clear();
                    if modal.remark.trim().is_empty() {
                        modal.remark = "分享目标".to_string();
                    }
                    // A C2 profile embedded in the link may have been created; refresh list.
                    self.state.pending_c2_profiles = None;
                    self.open_new_shell_form(modal, ctx);
                    self.state.toast_info("已解析分享链接，确认参数后保存目标");
                }
                Err(e) => self.state.toast_error(format!("导入分享链接失败: {e}")),
            }
        }

        if let Some(mut load) = self.pending_shell_form_load.take() {
            match load.rx.try_recv() {
                Some(Ok(profile)) => {
                    let modal = match load.kind {
                        ShellFormLoadKind::Edit => ShellFormModal::from_existing(&profile),
                        ShellFormLoadKind::Clone => ShellFormModal::from_clone(&profile),
                    };
                    self.shell_form_modal = Some(modal);
                    self.shell_form_focus_requested = true;
                    ctx.request_repaint();
                }
                Some(Err(e)) => self.state.toast_error(format!("加载目标配置失败: {e}")),
                None => self.pending_shell_form_load = Some(load),
            }
        }

        if let Some(modal) = &mut self.shell_form_modal {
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

        if let Some((deleted_id, origin, mut rx)) = self.pending_delete_shell.take() {
            match rx.try_recv() {
                Some(Ok(())) => {
                    self.state.shell_states.remove(&deleted_id);
                    if self.state.selected_shell_id.as_deref() == Some(deleted_id.as_str()) {
                        self.state.selected_shell_id = None;
                    }
                    self.state.close_target_window(&deleted_id);
                    self.state.close_tab(&format!("workbench:{deleted_id}"));
                    let vp_id = egui::ViewportId::from_hash_of(("target_window", &deleted_id));
                    self.viewport_positions.remove(&vp_id);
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
                None => {
                    self.pending_delete_shell = Some((deleted_id, origin, rx));
                }
            }
        }

        let mut still_running = Vec::new();
        for mut pending in self.pending_inline_tests.drain(..) {
            match pending.rx.try_recv() {
                Some(Ok(res)) => {
                    let elapsed = res
                        .latency_ms
                        .max(pending.started.elapsed().as_millis() as u64);
                    self.state.record_op("测试连接", elapsed);
                    let is_online = res.connected;
                    if is_online {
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
                            if is_online {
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
                None => {
                    still_running.push(pending);
                }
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
                None => {
                    self.pending_close_shell = Some((shell_id, origin, rx));
                }
            }
        }

        if let Some(res) = PendingResult::poll_slot(&mut self.pending_theme_save) {
            let _ = res;
        }

        if !self.pending_imports.is_empty() {
            let mut next_imports = Vec::new();
            let mut imported_any = false;
            for mut rx in self.pending_imports.drain(..) {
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

        if let Some(tm) = &mut self.test_modal {
            if let Some(res) = PendingResult::poll_slot(&mut tm.pending) {
                let elapsed = tm.started.elapsed().as_millis() as u64;
                match res {
                    Ok(tr) => {
                        let lat = tr.latency_ms.max(elapsed);
                        tm.latency_ms = Some(lat);
                        tm.result = Some(tr.clone());
                        tm.error = None;
                        self.state.record_op("测试连接", lat);
                        if tr.connected {
                            self.state
                                .mark_shell_online(&tm.shell_id, Some(tr.info), Some(lat));
                        } else {
                            self.state.mark_shell_offline(&tm.shell_id, "未连通");
                        }
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        tm.latency_ms = Some(elapsed);
                        tm.error = Some(msg.clone());
                        self.state.mark_shell_offline(&tm.shell_id, msg);
                    }
                }
            }
        }

        if let Some(zm) = &mut self.zip_modal {
            if let Some(res) = PendingResult::poll_slot(&mut zm.pending) {
                match res {
                    Ok(val) => {
                        zm.error = None;
                        zm.output =
                            serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
                        self.state.toast_success("压缩包操作完成");
                    }
                    Err(e) => {
                        zm.error = Some(e.to_string());
                    }
                }
            }
        }

        let _ = ctx;
    }

    fn process_ui_events(&mut self, ctx: &egui::Context, origin: ModalOwner) {
        let events = self.state.drain_events();
        let prev_owner = std::mem::replace(&mut self.state.current_viewport_owner, origin.clone());
        for ev in events {
            match ev {
                UiEvent::OpenPage(page) => {
                    self.state.open_page(page);
                    if page == PageKind::AuditTasks {
                        self.state.pending_tasks = Some(self.state.backend.list_tasks());
                    }
                    ctx.request_repaint();
                }
                UiEvent::OpenTool(kind) => {
                    let was_open = self.state.is_tool_window_open(kind);
                    if kind == ToolWindowKind::Generator && !was_open {
                        crate::ui::pages::generator::clear_generation_result(&mut self.state);
                    }
                    self.state.open_tool(kind);
                    match kind {
                        ToolWindowKind::AuditTasks => {
                            self.state.pending_tasks = Some(self.state.backend.list_tasks());
                            self.state.pending_transfers =
                                Some(self.state.backend.list_transfers());
                        }
                        ToolWindowKind::Tasks => {
                            self.state.pending_tasks = Some(self.state.backend.list_tasks());
                            self.state.pending_transfers =
                                Some(self.state.backend.list_transfers());
                        }
                        _ => {}
                    }
                    ctx.request_repaint();
                }
                UiEvent::OpenWorkbench { shell_id, tab } => {
                    self.state.open_workbench(&shell_id, tab);
                    ctx.request_repaint();
                }
                UiEvent::CloseTab(id) => {
                    self.state.close_tab(&id);
                    ctx.request_repaint();
                }
                UiEvent::CopyShellLink(id) => {
                    self.pending_share_link = Some(self.state.backend.share_shell_link(id.clone()));
                    ctx.request_repaint();
                }
                UiEvent::ImportShellLink(link) => {
                    self.pending_import_link = Some(self.state.backend.import_shell_link(link));
                    ctx.request_repaint();
                }
                UiEvent::CloseTargetWindow(shell_id) => {
                    self.state.close_target_window(&shell_id);
                    let vp_id = egui::ViewportId::from_hash_of(("target_window", &shell_id));
                    self.viewport_positions.remove(&vp_id);
                    ctx.request_repaint();
                }
                UiEvent::CloseToolWindow(kind) => {
                    self.state.close_tool_window(kind);
                    let vp_id = egui::ViewportId::from_hash_of(("tool_window", kind));
                    self.viewport_positions.remove(&vp_id);
                    ctx.request_repaint();
                }
                UiEvent::FocusTargetWindow(shell_id) => {
                    if let Some(win) = self.state.open_target_windows.get_mut(&shell_id) {
                        win.focus_requested = true;
                        ctx.request_repaint();
                    } else if self.state.find_shell(&shell_id).is_some() {
                        self.state.open_workbench(&shell_id, None);
                        ctx.request_repaint();
                    }
                }
                UiEvent::CloseAllTargetWindows => {
                    let open_ids: Vec<String> =
                        self.state.open_target_windows.keys().cloned().collect();
                    for id in open_ids {
                        let vp_id = egui::ViewportId::from_hash_of(("target_window", &id));
                        self.viewport_positions.remove(&vp_id);
                    }
                    self.state.close_all_target_windows();
                    ctx.request_repaint();
                }
                UiEvent::CloseAllToolWindows => {
                    let open_kinds: Vec<ToolWindowKind> =
                        self.state.open_tool_windows.keys().copied().collect();
                    for kind in open_kinds {
                        let vp_id = egui::ViewportId::from_hash_of(("tool_window", kind));
                        self.viewport_positions.remove(&vp_id);
                    }
                    self.state.close_all_tool_windows();
                    ctx.request_repaint();
                }
                UiEvent::FocusMainWindow => {
                    self.state.main_focus_requested = true;
                    ctx.request_repaint();
                }
                UiEvent::OpenCreateShellModal => {
                    self.open_new_shell_form(ShellFormModal::new_create(), ctx);
                }
                UiEvent::OpenCreateDatabaseShellModal => {
                    self.open_new_shell_form(ShellFormModal::new_database_shell(), ctx);
                }
                UiEvent::OpenCreateShellModalPrefilled {
                    pass,
                    key,
                    c2_profile,
                    filename,
                } => {
                    self.open_new_shell_form(
                        ShellFormModal::new_prefilled(pass, key, c2_profile, filename),
                        ctx,
                    );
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
                        ctx.request_repaint();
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
                        ctx.request_repaint();
                    } else {
                        self.state.toast_warning("未找到要复制的目标配置");
                    }
                }
                UiEvent::TestShell(id) => {
                    self.state
                        .shell_states
                        .insert(id.clone(), TargetConnState::Testing);
                    let rx = self.state.backend.test_shell(&id);
                    self.pending_inline_tests.push(PendingInlineTest {
                        shell_id: id,
                        origin: origin.clone(),
                        started: Instant::now(),
                        is_batch: false,
                        rx,
                    });
                }
                UiEvent::OpenTestShellModal(id) => {
                    self.state
                        .shell_states
                        .insert(id.clone(), TargetConnState::Testing);
                    let pending = self.state.backend.test_shell(&id);
                    self.test_modal = Some(TestModalState {
                        shell_id: id,
                        owner: origin.clone(),
                        started: Instant::now(),
                        latency_ms: None,
                        result: None,
                        error: None,
                        pending: Some(pending),
                    });
                }
                UiEvent::BatchTestAllShells => {
                    let ids: Vec<String> = self.state.shells.iter().map(|s| s.id.clone()).collect();
                    self.start_batch_test(ids, origin.clone());
                }
                UiEvent::BatchTestShells(ids) => {
                    self.start_batch_test(ids, origin.clone());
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
                        self.delete_modal = Some(DeleteConfirmModal {
                            shell_id: id,
                            owner: origin.clone(),
                            label,
                            url: shell.url.clone(),
                            deleting: false,
                            error: None,
                        });
                    }
                }
                UiEvent::CloseShellSession(id) => {
                    let rx = self.state.backend.close_shell(&id);
                    self.pending_close_shell = Some((id, origin.clone(), rx));
                }
                UiEvent::OpenTasksDrawer { tab } => {
                    self.state.tasks_drawer_tab = tab;
                    self.state.open_tool(ToolWindowKind::Tasks);
                    self.state.pending_tasks = Some(self.state.backend.list_tasks());
                    self.state.pending_transfers = Some(self.state.backend.list_transfers());
                    ctx.request_repaint();
                }
                UiEvent::OpenZipModal {
                    shell_id,
                    mode,
                    path,
                } => {
                    let mut modal = ZipModalState::new(shell_id.clone(), mode, path.clone());
                    modal.owner = origin.clone();
                    if mode == ZipModalMode::Inspect && !path.trim().is_empty() {
                        modal.pending = Some(self.state.backend.zip_list(&shell_id, &path));
                    }
                    self.zip_modal = Some(modal);
                }
                UiEvent::OpenShortcutsModal => {
                    self.shortcuts_modal_open = true;
                    self.shortcuts_modal_owner = origin.clone();
                }
                UiEvent::ToggleSidebar => {
                    self.state.sidebar_open = !self.state.sidebar_open;
                }
                UiEvent::ToggleTargetNav => {
                    self.state.target_nav_collapsed = !self.state.target_nav_collapsed;
                    ctx.request_repaint();
                }
                UiEvent::FocusSearch => {
                    self.state.focus_search_requested = true;
                    self.state.main_focus_requested = true;
                }
                UiEvent::ExportShellsJson => {
                    self.export_shells_json();
                }
                UiEvent::ExportSelectedShellsJson(ids) => {
                    self.export_shells_json_filtered(Some(&ids));
                }
                UiEvent::ImportShellsJson => {
                    self.import_shells_json();
                }
                UiEvent::SetTheme(mode) => {
                    self.state.theme = mode;
                    self.cli_theme_override = false;
                    apply_theme(ctx, mode);
                    self.pending_theme_save = Some(
                        self.state
                            .backend
                            .set_setting(SETTING_THEME_KEY, mode.as_str()),
                    );
                    ctx.request_repaint();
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
                    copy_to_clipboard(ctx, &text);
                    self.state.toast_info("已复制到剪贴板");
                }
            }
        }
        self.state.current_viewport_owner = prev_owner;
    }

    fn open_new_shell_form(&mut self, mut modal: ShellFormModal, ctx: &egui::Context) {
        if self.state.pending_c2_profiles.is_none() {
            self.state.pending_c2_profiles = Some(self.state.backend.list_available_c2_profiles());
        }
        if modal.c2_profile.is_empty() {
            if let Some(first) = self.state.c2_profiles.first() {
                modal.c2_profile = first.clone();
            }
        }
        self.shell_form_modal = Some(modal);
        self.shell_form_focus_requested = true;
        ctx.request_repaint();
    }

    fn start_batch_test(&mut self, ids: Vec<String>, origin: ModalOwner) {
        let mut unique_ids = Vec::new();
        for id in ids {
            if !id.is_empty() && !unique_ids.contains(&id) {
                unique_ids.push(id);
            }
        }
        if unique_ids.is_empty() {
            self.state
                .toast_for_owner(origin, ToastLevel::Warning, "当前没有可测试的目标");
            return;
        }

        // Clear any unfinished previous batch tasks before starting a new batch.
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
                origin: origin.clone(),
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

    fn export_shells_json(&mut self) {
        self.export_shells_json_filtered(None);
    }

    fn export_shells_json_filtered(&mut self, selected_ids: Option<&[String]>) {
        let targets: Vec<&PublicShellProfile> = match selected_ids {
            Some(ids) => self
                .state
                .shells
                .iter()
                .filter(|s| ids.iter().any(|id| id == &s.id))
                .collect(),
            None => self.state.shells.iter().collect(),
        };
        if targets.is_empty() {
            self.state.toast_warning("当前没有可导出的目标配置");
            return;
        }
        let default_name = if selected_ids.is_some() {
            "ws-next-targets-selected.json"
        } else {
            "ws-next-targets.json"
        };
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(default_name)
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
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

    fn import_shells_json(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let content = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                self.state.toast_error(format!("读取文件失败: {e}"));
                return;
            }
        };
        let profiles: Vec<ShellProfile> =
            if let Ok(list) = serde_json::from_str::<Vec<ShellProfile>>(&content) {
                list
            } else if let Ok(single) = serde_json::from_str::<ShellProfile>(&content) {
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

    fn handle_main_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::Num0)) {
            self.state.main_focus_requested = true;
        }

        let modal_open = self.is_owner_modal_open(&ModalOwner::Main);
        let popup_open = ctx.memory(|m| m.any_popup_open());

        if modal_open {
            if !popup_open
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                let _ = self.try_dismiss_owner_modal(&ModalOwner::Main);
            }
            return;
        }

        let text_focused = ctx.wants_keyboard_input();

        let (
            new_target,
            edit_selected,
            toggle_tasks,
            toggle_log,
            toggle_sidebar,
            focus_search,
            refresh_all,
            open_shortcuts,
        ) = ctx.input(|i| {
            let ctrl_only = i.modifiers.ctrl && !i.modifiers.shift && !i.modifiers.alt;
            let no_mods =
                !i.modifiers.ctrl && !i.modifiers.alt && !i.modifiers.shift && !i.modifiers.command;
            let question_pressed = !text_focused
                && !i.modifiers.ctrl
                && !i.modifiers.alt
                && ((i.modifiers.shift && i.key_pressed(egui::Key::Slash))
                    || i.events
                        .iter()
                        .any(|e| matches!(e, egui::Event::Text(t) if t == "?")));
            (
                ctrl_only && i.key_pressed(egui::Key::N),
                !text_focused && no_mods && i.key_pressed(egui::Key::F2),
                i.modifiers.ctrl
                    && i.modifiers.shift
                    && !i.modifiers.alt
                    && i.key_pressed(egui::Key::T),
                ctrl_only && i.key_pressed(egui::Key::L),
                ctrl_only && i.key_pressed(egui::Key::B),
                ctrl_only && i.key_pressed(egui::Key::F),
                no_mods && i.key_pressed(egui::Key::F5),
                (!text_focused && no_mods && i.key_pressed(egui::Key::F1)) || question_pressed,
            )
        });

        if new_target {
            self.state.emit_event(UiEvent::OpenCreateShellModal);
        }
        if edit_selected {
            if let Some(id) = self.state.selected_shell_id.clone() {
                self.state.emit_event(UiEvent::OpenEditShellModal(id));
            }
        }
        if toggle_tasks {
            self.state.emit_event(UiEvent::OpenTasksDrawer {
                tab: TasksDrawerTab::Tasks,
            });
        }
        if toggle_log {
            self.state.toggle_log_panel();
        }
        if toggle_sidebar {
            self.state.sidebar_open = !self.state.sidebar_open;
        }
        if focus_search {
            self.state.focus_search_requested = true;
        }
        if refresh_all {
            self.state.emit_event(UiEvent::RefreshShells);
            self.state.emit_event(UiEvent::RefreshTasks);
            self.state.emit_event(UiEvent::RefreshHealth);
        }
        if open_shortcuts {
            self.state.emit_event(UiEvent::OpenShortcutsModal);
        }

        // Share links: Ctrl+C copies the selected target's wsnext://shell/... link,
        // Ctrl+V (or pasting into the main window) imports one into the create dialog.
        if !text_focused {
            let (copy_event, pasted) = ctx.input(|i| {
                let copy = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
                let pasted = i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                });
                (copy, pasted)
            });
            if copy_event {
                if let Some(id) = self.state.selected_shell_id.clone() {
                    self.state.emit_event(UiEvent::CopyShellLink(id));
                }
            }
            if let Some(text) = pasted {
                if text.contains("wsnext://shell/") {
                    self.state.emit_event(UiEvent::ImportShellLink(text));
                }
            }
        }
    }

    fn system_theme_for(mode: ThemeMode) -> egui::SystemTheme {
        match mode {
            ThemeMode::Light => egui::SystemTheme::Light,
            ThemeMode::Dark => egui::SystemTheme::Dark,
        }
    }

    fn sync_viewport_os_theme(&mut self, ctx: &egui::Context, vp_id: egui::ViewportId) {
        let mode = self.state.theme;
        if self.viewport_themes.get(&vp_id) != Some(&mode) {
            let sys_theme = Self::system_theme_for(mode);
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sys_theme));
            self.viewport_themes.insert(vp_id, mode);
        }
    }

    /// Render one full application frame into `ctx` (Window 1 + Target OS Windows + Tool OS Windows).
    pub fn render_ui(&mut self, ctx: &egui::Context) {
        let prev_theme = self.state.theme;
        if self.cli_theme_override {
            self.state.pending_theme_load = None;
        }
        self.state.poll_backend();
        if self.state.theme != prev_theme {
            apply_theme(ctx, self.state.theme);
        }
        self.sync_viewport_os_theme(ctx, egui::ViewportId::ROOT);

        self.resolve_cli_shell_if_ready();
        self.poll_shell_futures(ctx);
        self.normalize_modal_and_toast_owners();

        // 1. Render Window 1 (`MainActivity`: menu bar + toolbar + pure `pages::home` + log + status bar)
        self.state.current_viewport_owner = ModalOwner::Main;
        self.process_ui_events(ctx, ModalOwner::Main);
        self.handle_main_shortcuts(ctx);
        self.process_ui_events(ctx, ModalOwner::Main);

        let palette = self.state.palette();
        topbar::render(ctx, &mut self.state);
        statusbar::render(ctx, &mut self.state);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(palette.bg_base)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ctx, |ui| {
                if let Some(banner) = self.state.error_banner.clone() {
                    egui::Frame::NONE
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            if error_banner(ui, &palette, &banner) {
                                self.state.error_banner = None;
                            }
                        });
                }

                egui::Frame::NONE
                    .inner_margin(egui::Margin::same(0))
                    .show(ui, |ui| {
                        crate::ui::pages::render(ui, PageKind::Home, &mut self.state);
                    });
            });

        self.render_modals_for_owner(ctx, &ModalOwner::Main);
        let toast_bottom = if self.state.log_panel_open {
            self.state.log_panel_height + 56.0
        } else {
            30.0
        };
        render_toasts_for_owner(ctx, &mut self.state, &ModalOwner::Main, toast_bottom);
        self.process_ui_events(ctx, ModalOwner::Main);

        if self.state.main_focus_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.state.main_focus_requested = false;
        }

        // 2. Render independent Target OS Windows (Window 2+ `ShellManage`)
        self.render_target_viewports(ctx);

        // 3. Render independent singleton Tool OS Windows
        self.render_tool_viewports(ctx);

        // 4. Render independent New/Edit Target OS Window (`580x460`)
        self.render_shell_form_viewport(ctx);

        self.state.current_viewport_owner = ModalOwner::Main;
    }

    fn render_target_viewports(&mut self, root_ctx: &egui::Context) {
        let target_ids: Vec<String> = self.state.open_target_windows.keys().cloned().collect();
        for shell_id in target_ids {
            let Some(mut win_entry) = self.state.open_target_windows.get(&shell_id).cloned() else {
                continue;
            };
            win_entry.title = self.state.target_window_title(&shell_id);
            let vp_id = egui::ViewportId::from_hash_of(("target_window", &shell_id));
            let pos = self.centered_position_for(root_ctx, vp_id, [1240.0, 820.0]);
            let mut builder = egui::ViewportBuilder::default()
                .with_title(win_entry.title.clone())
                .with_inner_size([1240.0, 820.0])
                .with_min_inner_size([920.0, 600.0])
                .with_position(pos);
            if let Some(icon) = &self.window_icon {
                builder = builder.with_icon(icon.clone());
            }

            let mut closed = false;
            let owner = ModalOwner::Target(shell_id.clone());
            let mut active_tab = *self.state.active_workbench_tab(&shell_id);

            root_ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, vp_class| {
                let prev_owner =
                    std::mem::replace(&mut self.state.current_viewport_owner, owner.clone());
                let palette = self.state.palette();

                if vp_ctx.input(|i| i.viewport().close_requested()) {
                    closed = true;
                    self.state.current_viewport_owner = prev_owner;
                    return;
                }

                if vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::Num0)) {
                    self.state.main_focus_requested = true;
                }

                let modal_open = self.is_owner_modal_open(&owner);
                let popup_open = vp_ctx.memory(|m| m.any_popup_open());
                if modal_open {
                    if !popup_open
                        && vp_ctx
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    {
                        let _ = self.try_dismiss_owner_modal(&owner);
                    }
                } else {
                    if vp_ctx.input_mut(|i| {
                        i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::T)
                    }) {
                        self.state.emit_event(UiEvent::OpenTasksDrawer {
                            tab: TasksDrawerTab::Tasks,
                        });
                    }
                    if !vp_ctx.wants_keyboard_input()
                        && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::W))
                    {
                        closed = true;
                    }
                }

                if closed {
                    self.state.current_viewport_owner = prev_owner;
                    return;
                }

                if vp_class != egui::ViewportClass::Embedded {
                    self.sync_viewport_os_theme(vp_ctx, vp_id);
                }

                match vp_class {
                    egui::ViewportClass::Embedded => {
                        egui::Window::new(&win_entry.title)
                            .id(egui::Id::new(("embedded_target_win", &shell_id)))
                            .default_size([960.0, 640.0])
                            .show(vp_ctx, |ui| {
                                ui.push_id(("wb_viewport", &shell_id), |ui| {
                                    crate::ui::workbench::render(
                                        ui,
                                        &shell_id,
                                        &mut active_tab,
                                        &mut self.state,
                                    );
                                });
                            });
                    }
                    _ => {
                        Self::render_target_status_strip(
                            vp_ctx,
                            &self.state,
                            &shell_id,
                            active_tab,
                        );

                        egui::CentralPanel::default()
                            .frame(
                                egui::Frame::NONE
                                    .fill(palette.bg_base)
                                    .inner_margin(egui::Margin::same(0)),
                            )
                            .show(vp_ctx, |ui| {
                                ui.push_id(("wb_viewport", &shell_id), |ui| {
                                    crate::ui::workbench::render(
                                        ui,
                                        &shell_id,
                                        &mut active_tab,
                                        &mut self.state,
                                    );
                                });
                            });

                        self.render_modals_for_owner(vp_ctx, &owner);
                        render_toasts_for_owner(vp_ctx, &mut self.state, &owner, 30.0);
                    }
                }

                self.process_ui_events(vp_ctx, owner.clone());
                self.state.current_viewport_owner = prev_owner;
            });

            self.state
                .active_workbench_tabs
                .insert(shell_id.clone(), active_tab);
            self.state.record_domain_tab(&shell_id, active_tab);
            if let Some(entry) = self.state.open_target_windows.get_mut(&shell_id) {
                entry.title = win_entry.title;
                entry.active_tab = active_tab;
            }

            if closed {
                self.state.close_target_window(&shell_id);
                self.viewport_positions.remove(&vp_id);
                self.viewport_themes.remove(&vp_id);
                root_ctx.request_repaint();
            } else {
                let focus_now = self
                    .state
                    .open_target_windows
                    .get(&shell_id)
                    .is_some_and(|w| w.focus_requested);
                if focus_now {
                    root_ctx.send_viewport_cmd_to(vp_id, egui::ViewportCommand::Minimized(false));
                    root_ctx.send_viewport_cmd_to(vp_id, egui::ViewportCommand::Focus);
                    if let Some(w) = self.state.open_target_windows.get_mut(&shell_id) {
                        w.focus_requested = false;
                    }
                }
            }
        }
    }

    fn render_target_status_strip(
        ctx: &egui::Context,
        state: &DesktopAppState,
        shell_id: &str,
        active_tab: WorkbenchTab,
    ) {
        let palette = state.palette();
        let tokens = status_tokens(&palette);
        egui::TopBottomPanel::bottom(egui::Id::new(("target_status_strip", shell_id)))
            .exact_height(24.0)
            .frame(
                egui::Frame::NONE
                    .fill(tokens.bg)
                    .inner_margin(egui::Margin::symmetric(10, 3)),
            )
            .show(ctx, |ui| {
                let top_rect = ui.max_rect().expand2(egui::vec2(10.0, 3.0));
                ui.painter().line_segment(
                    [top_rect.left_top(), top_rect.right_top()],
                    egui::Stroke::new(metrics::STROKE_UI, tokens.divider),
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 18.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let display_name = state
                            .find_shell(shell_id)
                            .map(|s| {
                                if !s.remark.trim().is_empty() {
                                    s.remark.as_str()
                                } else {
                                    s.url.as_str()
                                }
                            })
                            .unwrap_or(shell_id);
                        let conn_state = state
                            .shell_states
                            .get(shell_id)
                            .unwrap_or(&TargetConnState::Unknown);
                        let (status_text, status_color) = match conn_state {
                            TargetConnState::Online { latency_ms, .. } => (
                                if let Some(ms) = latency_ms {
                                    format!("状态: 在线 ({ms} ms)")
                                } else {
                                    "状态: 在线".to_string()
                                },
                                tokens.ok,
                            ),
                            TargetConnState::Testing => {
                                ("状态: 检测中...".to_string(), tokens.warn)
                            }
                            TargetConnState::Offline { .. } => {
                                ("状态: 离线".to_string(), tokens.err)
                            }
                            TargetConnState::Unknown => ("状态: 未检测".to_string(), tokens.muted),
                        };
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 3.0, status_color);
                        ui.label(
                            egui::RichText::new(format!("目标: {display_name}"))
                                .size(metrics::FONT_SM)
                                .color(tokens.fg),
                        );
                        status_vline(ui, tokens.divider);

                        ui.label(
                            egui::RichText::new(status_text)
                                .size(metrics::FONT_SM)
                                .color(status_color),
                        );
                        status_vline(ui, tokens.divider);

                        let group_label =
                            crate::ui::workbench::TopWorkbenchGroup::from_tab(active_tab).label();
                        let tab_desc = if group_label == active_tab.label() {
                            group_label.to_string()
                        } else {
                            format!("{group_label} · {}", active_tab.label())
                        };
                        ui.label(
                            egui::RichText::new(format!("模块: {tab_desc}"))
                                .size(metrics::FONT_SM)
                                .color(tokens.fg),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let (Some(label), Some(ms)) =
                                (&state.last_op_label, state.last_op_duration_ms)
                            {
                                ui.label(
                                    egui::RichText::new(format!("耗时: {label} {ms} ms"))
                                        .size(metrics::FONT_SM)
                                        .monospace()
                                        .color(tokens.muted),
                                );
                            } else {
                                ui.label(
                                    egui::RichText::new("就绪")
                                        .size(metrics::FONT_SM)
                                        .color(tokens.muted),
                                );
                            }
                        });
                    },
                );
            });
    }

    fn render_tool_viewports(&mut self, root_ctx: &egui::Context) {
        let kinds: Vec<ToolWindowKind> = self.state.open_tool_windows.keys().copied().collect();
        for kind in kinds {
            let Some(_win_entry) = self.state.open_tool_windows.get(&kind).cloned() else {
                continue;
            };
            let vp_id = egui::ViewportId::from_hash_of(("tool_window", kind));
            let pos = self.centered_position_for(root_ctx, vp_id, kind.default_size());
            let mut builder = egui::ViewportBuilder::default()
                .with_title(kind.window_title())
                .with_inner_size(kind.default_size())
                .with_min_inner_size(kind.min_size())
                .with_position(pos);
            if let Some(icon) = &self.window_icon {
                builder = builder.with_icon(icon.clone());
            }

            let mut closed = false;
            let owner = ModalOwner::Tool(kind);

            root_ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, vp_class| {
                let prev_owner =
                    std::mem::replace(&mut self.state.current_viewport_owner, owner.clone());
                let palette = self.state.palette();

                if vp_ctx.input(|i| i.viewport().close_requested()) {
                    closed = true;
                    self.state.current_viewport_owner = prev_owner;
                    return;
                }

                if vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::Num0)) {
                    self.state.main_focus_requested = true;
                }

                let modal_open = self.is_owner_modal_open(&owner);
                let popup_open = vp_ctx.memory(|m| m.any_popup_open());
                if modal_open {
                    if !popup_open
                        && vp_ctx
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    {
                        let _ = self.try_dismiss_owner_modal(&owner);
                    }
                } else if vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::W))
                    || (Self::tool_window_allows_esc_close(kind)
                        && !vp_ctx.wants_keyboard_input()
                        && !popup_open
                        && vp_ctx
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
                {
                    closed = true;
                }
                if closed {
                    self.state.current_viewport_owner = prev_owner;
                    return;
                }

                if vp_class != egui::ViewportClass::Embedded {
                    self.sync_viewport_os_theme(vp_ctx, vp_id);
                }

                match vp_class {
                    egui::ViewportClass::Embedded => {
                        egui::Window::new(kind.title())
                            .id(egui::Id::new(("embedded_tool_win", kind)))
                            .default_size(kind.default_size())
                            .show(vp_ctx, |ui| {
                                Self::render_tool_contents(ui, kind, &mut self.state);
                            });
                    }
                    _ => {
                        egui::CentralPanel::default()
                            .frame(
                                egui::Frame::NONE
                                    .fill(palette.bg_base)
                                    .inner_margin(egui::Margin::same(0)),
                            )
                            .show(vp_ctx, |ui| {
                                Self::render_tool_contents(ui, kind, &mut self.state);
                            });
                        self.render_modals_for_owner(vp_ctx, &owner);
                        render_toasts_for_owner(vp_ctx, &mut self.state, &owner, 14.0);
                    }
                }

                self.process_ui_events(vp_ctx, owner.clone());
                self.state.current_viewport_owner = prev_owner;
            });

            if closed {
                self.state.close_tool_window(kind);
                self.viewport_positions.remove(&vp_id);
                self.viewport_themes.remove(&vp_id);
                root_ctx.request_repaint();
            } else {
                let focus_now = self
                    .state
                    .open_tool_windows
                    .get(&kind)
                    .is_some_and(|w| w.focus_requested);
                if focus_now {
                    root_ctx.send_viewport_cmd_to(vp_id, egui::ViewportCommand::Minimized(false));
                    root_ctx.send_viewport_cmd_to(vp_id, egui::ViewportCommand::Focus);
                    if let Some(w) = self.state.open_tool_windows.get_mut(&kind) {
                        w.focus_requested = false;
                    }
                }
            }
        }
    }

    fn render_tool_contents(ui: &mut egui::Ui, kind: ToolWindowKind, state: &mut DesktopAppState) {
        if kind == ToolWindowKind::Tasks {
            tasks_drawer::render_window_contents(ui, state);
        } else if let Some(page) = kind.to_page() {
            crate::ui::pages::render(ui, page, state);
        }
    }
}

impl eframe::App for DesktopApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.root_hwnd = crate::ui::window_chrome::root_hwnd(frame);
        self.render_ui(ctx);
        if !self.state.open_target_windows.is_empty()
            || !self.state.open_tool_windows.is_empty()
            || self.shell_form_modal.is_some()
        {
            crate::ui::window_chrome::hide_secondary_windows_from_switcher(self.root_hwnd);
        }
    }
}

fn render_toasts_for_owner(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    owner: &ModalOwner,
    bottom_offset: f32,
) {
    let now = now_secs();
    state.toasts.retain(|t| t.expires_at_secs > now);

    let matching: Vec<_> = state
        .toasts
        .iter()
        .filter(|t| &t.owner == owner)
        .cloned()
        .collect();
    if matching.is_empty() {
        return;
    }

    // Schedule wake-up so idle viewports reliably expire toasts without burning 60fps.
    let min_remaining = matching
        .iter()
        .map(|t| t.toast_remaining_secs(now) as f32)
        .fold(f32::INFINITY, f32::min);
    if min_remaining.is_finite() {
        ctx.request_repaint_after(Duration::from_secs_f32(min_remaining.clamp(0.05, 0.25)));
    }

    let palette = state.palette();
    let hidden_count = matching.len().saturating_sub(3);
    let visible = &matching[hidden_count..];
    let max_toast_w = (ctx.screen_rect().width() - 24.0).clamp(240.0, 380.0);

    let mut dismiss_id: Option<u64> = None;
    let mut copy_msg: Option<String> = None;
    let mut open_logs = false;
    let mut hovered_ids: Vec<u64> = Vec::new();
    let is_main = matches!(owner, ModalOwner::Main);

    egui::Area::new(egui::Id::new(("desktop_toast_overlay", owner_salt(owner))))
        .anchor(
            egui::Align2::RIGHT_BOTTOM,
            egui::vec2(-12.0, -bottom_offset),
        )
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(max_toast_w);
            if hidden_count > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::Frame::NONE
                        .fill(palette.bg_elevated)
                        .stroke(egui::Stroke::new(metrics::STROKE_UI, palette.border_strong))
                        .corner_radius(egui::CornerRadius::same(metrics::RADIUS_CTRL))
                        .inner_margin(egui::Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(format!("+{hidden_count} 条更多提示"))
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        });
                });
                ui.add_space(4.0);
            }

            for toast in visible {
                let (bar_color, tag_color, tag) = match toast.level {
                    ToastLevel::Info => (palette.accent, palette.accent_text, "信息"),
                    ToastLevel::Success => (palette.success, palette.success, "完成"),
                    ToastLevel::Warning => (palette.warning, palette.warning, "提示"),
                    ToastLevel::Error => (palette.danger, palette.danger, "错误"),
                };
                let show_copy = matches!(toast.level, ToastLevel::Error | ToastLevel::Warning)
                    || toast.message.chars().count() > 48;
                let show_logs = is_main && toast.level == ToastLevel::Error;
                let actions_w =
                    24.0 + if show_copy { 38.0 } else { 0.0 } + if show_logs { 38.0 } else { 0.0 };
                let body_w = (max_toast_w - actions_w - 28.0).max(140.0);

                let toast_shadow = egui::Shadow {
                    offset: [0, 3],
                    blur: 10,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(if palette.mode.is_dark() {
                        100
                    } else {
                        36
                    }),
                };

                let frame_resp = egui::Frame::NONE
                    .fill(palette.bg_surface)
                    .stroke(egui::Stroke::new(metrics::STROKE_UI, palette.border_strong))
                    .corner_radius(egui::CornerRadius::same(metrics::RADIUS_CTRL))
                    .shadow(toast_shadow)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(max_toast_w - 20.0);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.allocate_ui_with_layout(
                                egui::vec2(body_w, 0.0),
                                egui::Layout::left_to_right(egui::Align::Min),
                                |ui| {
                                    ui.set_max_width(body_w);
                                    let prev_clip = ui.clip_rect();
                                    let max_x = ui.max_rect().left() + body_w;
                                    let x_clip = egui::Rect::from_x_y_ranges(
                                        ui.max_rect().left()..=max_x,
                                        prev_clip.top()..=prev_clip.bottom(),
                                    );
                                    ui.set_clip_rect(prev_clip.intersect(x_clip));
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let tag_resp = ui.label(
                                        egui::RichText::new(tag)
                                            .font(semibold_font_for(ui, metrics::FONT_XS))
                                            .color(tag_color),
                                    );
                                    let mut used_w = tag_resp.rect.width() + 5.0;
                                    if toast.repeat_count > 1 {
                                        let rep_resp = ui.label(
                                            egui::RichText::new(format!("×{}", toast.repeat_count))
                                                .size(metrics::FONT_XS)
                                                .monospace()
                                                .color(palette.text_muted),
                                        );
                                        used_w += rep_resp.rect.width() + 5.0;
                                    }
                                    let msg_w = (body_w - used_w).max(80.0);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(msg_w, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.set_max_width(msg_w);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&toast.message)
                                                        .size(metrics::FONT_SM)
                                                        .color(palette.text_primary),
                                                )
                                                .wrap(),
                                            );
                                        },
                                    );
                                },
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.spacing_mut().button_padding = egui::vec2(4.0, 0.0);
                                ui.spacing_mut().interact_size = egui::vec2(16.0, 16.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("×")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        )
                                        .fill(egui::Color32::TRANSPARENT)
                                        .stroke(egui::Stroke::NONE),
                                    )
                                    .on_hover_text("关闭提示")
                                    .clicked()
                                {
                                    dismiss_id = Some(toast.id);
                                }
                                if show_copy
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("复制")
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_muted),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(egui::Stroke::NONE),
                                        )
                                        .on_hover_text("复制提示内容")
                                        .clicked()
                                {
                                    copy_msg = Some(toast.message.clone());
                                }
                                if show_logs
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("日志")
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.accent_text),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(egui::Stroke::NONE),
                                        )
                                        .on_hover_text("打开运行日志面板")
                                        .clicked()
                                {
                                    open_logs = true;
                                }
                            });
                        });
                    });

                let rect = frame_resp.response.rect;
                let bar_rect = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 1.0, rect.top() + 1.0),
                    egui::pos2((rect.left() + 4.0).min(rect.right()), rect.bottom() - 1.0),
                );
                ui.painter().rect_filled(
                    bar_rect,
                    egui::CornerRadius {
                        nw: metrics::RADIUS_CTRL.saturating_sub(1),
                        sw: metrics::RADIUS_CTRL.saturating_sub(1),
                        ne: 0,
                        se: 0,
                    },
                    bar_color,
                );

                if frame_resp.response.hovered() || ui.rect_contains_pointer(rect) {
                    hovered_ids.push(toast.id);
                }

                ui.add_space(4.0);
            }
        });

    for id in hovered_ids {
        if let Some(t) = state.toasts.iter_mut().find(|t| t.id == id) {
            t.refresh_expiry(now);
        }
    }
    if let Some(text) = copy_msg {
        copy_to_clipboard(ctx, &text);
    }
    if open_logs {
        state.set_log_panel_open(true);
    }
    if let Some(id) = dismiss_id {
        state.toasts.retain(|t| t.id != id);
    }
}

fn owner_salt(owner: &ModalOwner) -> String {
    match owner {
        ModalOwner::Main => "main".to_string(),
        ModalOwner::Target(id) => format!("target:{id}"),
        ModalOwner::Tool(kind) => kind.id().to_string(),
    }
}

// ---------------------------------------------------------------------------
// Modals: Backdrop + New/Edit Shell (3 tabs), Test Connection, Delete, Zip, Shortcuts
// ---------------------------------------------------------------------------

impl DesktopApp {
    fn render_modal_backdrop(&self, ctx: &egui::Context, owner: &ModalOwner) {
        let screen = ctx.screen_rect();
        let shade =
            egui::Color32::from_black_alpha(if self.state.theme.is_dark() { 108 } else { 56 });
        egui::Area::new(egui::Id::new(("desktop_modal_backdrop", owner_salt(owner))))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .interactable(true)
            .show(ctx, |ui| {
                ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(screen, 0.0, shade);
            });
    }

    fn render_modals_for_owner(&mut self, ctx: &egui::Context, owner: &ModalOwner) {
        if self.needs_custom_modal_backdrop(owner) {
            self.render_modal_backdrop(ctx, owner);
        }
        self.render_test_modal(ctx, owner);
        self.render_delete_modal(ctx, owner);
        self.render_zip_modal(ctx, owner);
        self.render_shortcuts_modal(ctx, owner);
    }

    fn render_shell_form_viewport(&mut self, root_ctx: &egui::Context) {
        let Some(mut modal) = self.shell_form_modal.take() else {
            return;
        };
        if !modal.is_edit && !modal.db_mode && modal.c2_profile.is_empty() {
            if let Some(first) = self.state.c2_profiles.first() {
                modal.c2_profile = first.clone();
            }
        }
        let vp_id = egui::ViewportId::from_hash_of("shell_form_window");
        let title = if modal.db_mode {
            "Shell Setting"
        } else if modal.is_edit {
            "Genshin Impact — 编辑目标"
        } else {
            "Genshin Impact — 新建目标"
        };
        let pos = self.centered_position_for(root_ctx, vp_id, [580.0, 620.0]);
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([580.0, 620.0])
            .with_min_inner_size([520.0, 440.0])
            .with_resizable(true)
            .with_position(pos);
        if let Some(icon) = &self.window_icon {
            builder = builder.with_icon(icon.clone());
        }

        let mut keep_open = true;
        let mut submit_save = false;
        let mut submit_test = false;
        let mut actions = ShellFormTabActions::default();

        root_ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, vp_class| {
            let palette = self.state.palette();
            if vp_ctx.input(|i| i.viewport().close_requested()) {
                keep_open = false;
                return;
            }
            if vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::Num0)) {
                self.state.main_focus_requested = true;
            }
            let popup_open = vp_ctx.memory(|m| m.any_popup_open());
            if !popup_open
                && !modal.saving
                && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                keep_open = false;
                return;
            }
            if !modal.saving
                && modal.test_pending.is_none()
                && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::T))
            {
                submit_test = true;
            }
            if !modal.saving
                && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter))
            {
                submit_save = true;
            }

            if vp_class != egui::ViewportClass::Embedded {
                self.sync_viewport_os_theme(vp_ctx, vp_id);
            }

            match vp_class {
                egui::ViewportClass::Embedded => {
                    let modal_shadow = egui::Shadow {
                        offset: [0, 6],
                        blur: 18,
                        spread: 2,
                        color: egui::Color32::from_black_alpha(if palette.mode.is_dark() {
                            140
                        } else {
                            50
                        }),
                    };
                    let mut win_open = true;
                    let win_resp = egui::Window::new(title)
                        .id(egui::Id::new("embedded_shell_form_modal"))
                        .order(egui::Order::Middle)
                        .collapsible(false)
                        .resizable(true)
                        .default_size([580.0, 600.0])
                        .min_size([520.0, 440.0])
                        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                        .frame(
                            egui::Frame::window(&vp_ctx.style())
                                .fill(palette.bg_surface)
                                .stroke(egui::Stroke::new(
                                    metrics::STROKE_UI,
                                    palette.border_strong,
                                ))
                                .shadow(modal_shadow),
                        )
                        .open(&mut win_open)
                        .show(vp_ctx, |ui| {
                            Self::render_shell_form_tabs(
                                ui,
                                &palette,
                                &self.state.c2_profiles,
                                &mut modal,
                                &mut actions,
                                260.0,
                            );
                            hline(ui, &palette);
                            Self::render_shell_form_footer(
                                ui,
                                &palette,
                                &mut modal,
                                &mut submit_save,
                                &mut submit_test,
                                actions.enter_in_singleline,
                            );
                        });
                    if let Some(inner) = win_resp {
                        vp_ctx.move_to_top(inner.response.layer_id);
                    }
                    if !win_open {
                        keep_open = false;
                    }
                }
                _ => {
                    egui::TopBottomPanel::bottom("shell_form_footer")
                        .frame(
                            egui::Frame::NONE
                                .fill(palette.bg_elevated)
                                .inner_margin(egui::Margin::symmetric(14, 8)),
                        )
                        .show(vp_ctx, |ui| {
                            let top_rect = ui.max_rect().expand2(egui::vec2(14.0, 8.0));
                            ui.painter().line_segment(
                                [top_rect.left_top(), top_rect.right_top()],
                                egui::Stroke::new(metrics::STROKE_UI, palette.border),
                            );
                            Self::render_shell_form_footer(
                                ui,
                                &palette,
                                &mut modal,
                                &mut submit_save,
                                &mut submit_test,
                                actions.enter_in_singleline,
                            );
                        });

                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::NONE
                                .fill(palette.bg_surface)
                                .inner_margin(egui::Margin::symmetric(14, 10)),
                        )
                        .show(vp_ctx, |ui| {
                            let body_h = ui.available_height().max(240.0);
                            Self::render_shell_form_tabs(
                                ui,
                                &palette,
                                &self.state.c2_profiles,
                                &mut modal,
                                &mut actions,
                                body_h,
                            );
                        });
                }
            }
        });

        if actions.enter_in_singleline && !modal.saving {
            submit_save = true;
        }
        if actions.refresh_c2_profiles {
            self.state.pending_c2_profiles = Some(self.state.backend.list_available_c2_profiles());
            root_ctx.request_repaint();
        }
        if actions.open_profiles_tool {
            self.state.open_tool(ToolWindowKind::Profiles);
            root_ctx.request_repaint();
        }

        if submit_test && !modal.saving && modal.test_pending.is_none() {
            if modal.validate() {
                let profile = modal.to_shell_profile();
                modal.error = None;
                modal.test_status = None;
                modal.test_error = None;
                modal.test_started = Some(Instant::now());
                modal.test_pending = Some(self.state.backend.test_shell_profile(profile));
            } else {
                modal.tab = modal.first_invalid_tab();
            }
        } else if submit_save && !modal.saving {
            if modal.validate() {
                let profile = modal.to_shell_profile();
                modal.saving = true;
                modal.error = None;
                self.pending_save_shell = Some(self.state.backend.save_shell(profile));
            } else {
                modal.tab = modal.first_invalid_tab();
            }
        }

        if keep_open && !modal.cancelled {
            let focus_now = self.shell_form_focus_requested;
            self.shell_form_modal = Some(modal);
            if focus_now {
                root_ctx.send_viewport_cmd_to(vp_id, egui::ViewportCommand::Minimized(false));
                root_ctx.send_viewport_cmd_to(vp_id, egui::ViewportCommand::Focus);
                self.shell_form_focus_requested = false;
            }
        } else {
            self.shell_form_focus_requested = false;
            self.viewport_positions.remove(&vp_id);
            self.viewport_themes.remove(&vp_id);
            root_ctx.request_repaint();
        }
    }

    fn render_shell_form_tabs(
        ui: &mut egui::Ui,
        palette: &Palette,
        c2_profiles: &[String],
        modal: &mut ShellFormModal,
        actions: &mut ShellFormTabActions,
        body_h: f32,
    ) {
        const LABEL_W: f32 = 82.0;
        const GRID_GAP_X: f32 = 10.0;

        if modal.db_mode {
            if let Some(err) = &modal.error {
                if error_banner(ui, palette, err) {
                    modal.error = None;
                }
                ui.add_space(6.0);
            }
            // GSL5-style single "基础配置" tab header.
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), metrics::TAB_H_SUB),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let resp = underline_tab(ui, palette, "基础配置", true);
                    if modal.url_error.is_some() {
                        ui.painter().circle_filled(
                            egui::pos2(resp.rect.right() - 4.0, resp.rect.top() + 7.0),
                            3.0,
                            palette.danger,
                        );
                    }
                },
            );
            hline(ui, palette);
            ui.add_space(6.0);

            let scroll_h = ui.available_height().min(body_h).max(200.0);
            egui::ScrollArea::vertical()
                .id_salt("db_shell_form_scroll")
                .min_scrolled_height(scroll_h)
                .max_height(scroll_h)
                .show(ui, |ui| {
                    let content_w = ui.available_width().max(320.0);
                    let field_w = (content_w - LABEL_W - GRID_GAP_X).max(200.0);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    egui::Grid::new("db_shell_form_grid")
                        .num_columns(2)
                        .striped(false)
                        .min_col_width(LABEL_W)
                        .spacing([GRID_GAP_X, 8.0])
                        .show(ui, |ui| {
                            let label = |ui: &mut egui::Ui, text: &str| {
                                ui.label(
                                    egui::RichText::new(text)
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                            };

                            label(ui, "数据库主机(可填完整的JDBC URL):");
                            let host_hint = if modal.db_kind == "Oracle" {
                                "127.0.0.1 或完整 jdbc:oracle:thin:@..."
                            } else {
                                "127.0.0.1 或完整 jdbc:sqlserver://..."
                            };
                            let host_edit = ui.add_sized(
                                egui::vec2(field_w, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.db_host)
                                    .vertical_align(egui::Align::Center)
                                    .hint_text(host_hint),
                            );
                            if host_edit.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                actions.enter_in_singleline = true;
                            }
                            ui.end_row();

                            label(ui, "端口:");
                            let port_hint = if modal.db_kind == "Oracle" {
                                "1521"
                            } else {
                                "1433"
                            };
                            let port_edit = ui.add_sized(
                                egui::vec2(160.0, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.db_port)
                                    .vertical_align(egui::Align::Center)
                                    .hint_text(port_hint),
                            );
                            if port_edit.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                actions.enter_in_singleline = true;
                            }
                            ui.end_row();

                            label(ui, "数据库类型:");
                            let prev_db_kind = modal.db_kind.clone();
                            egui::ComboBox::from_id_salt("sf_db_kind_gsl5")
                                .selected_text(&modal.db_kind)
                                .width(160.0)
                                .show_ui(ui, |ui| {
                                    for kind in ["SQL Server", "Oracle"] {
                                        ui.selectable_value(
                                            &mut modal.db_kind,
                                            kind.to_string(),
                                            kind,
                                        );
                                    }
                                });
                            if modal.db_kind != prev_db_kind {
                                let port = modal.db_port.trim();
                                let default_port = if modal.db_kind == "Oracle" {
                                    "1521"
                                } else {
                                    "1433"
                                };
                                if port.is_empty() || port == "1433" || port == "1521" {
                                    modal.db_port = default_port.to_string();
                                }
                                if modal.db_kind == "Oracle"
                                    && modal.db_service_name.trim().is_empty()
                                {
                                    modal.db_service_name = "XE".to_string();
                                }
                            }
                            ui.end_row();

                            let is_oracle = modal.db_kind == "Oracle";
                            label(ui, "服务名:");
                            ui.add_enabled_ui(is_oracle, |ui| {
                                ui.add_sized(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::TextEdit::singleline(&mut modal.db_service_name)
                                        .vertical_align(egui::Align::Center)
                                        .hint_text("SID / Service Name，例如 XE"),
                                );
                            });
                            ui.end_row();

                            label(ui, "服务名类型:");
                            ui.add_enabled_ui(is_oracle, |ui| {
                                egui::ComboBox::from_id_salt("sf_db_service_type_gsl5")
                                    .selected_text(&modal.db_service_type)
                                    .width(160.0)
                                    .show_ui(ui, |ui| {
                                        for v in ["SID", "Service Name"] {
                                            ui.selectable_value(
                                                &mut modal.db_service_type,
                                                v.to_string(),
                                                v,
                                            );
                                        }
                                    });
                            });
                            ui.end_row();

                            label(ui, "用户名:");
                            let user_hint = if modal.db_kind == "Oracle" {
                                "system"
                            } else {
                                "sa"
                            };
                            let user_edit = ui.add_sized(
                                egui::vec2(field_w, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.password)
                                    .vertical_align(egui::Align::Center)
                                    .hint_text(user_hint),
                            );
                            if user_edit.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                actions.enter_in_singleline = true;
                            }
                            ui.end_row();

                            label(ui, "密码:");
                            let pass_edit = ui.add_sized(
                                egui::vec2(field_w, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.secret_key)
                                    .vertical_align(egui::Align::Center)
                                    .hint_text("数据库登录密码"),
                            );
                            if pass_edit.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                actions.enter_in_singleline = true;
                            }
                            ui.end_row();

                            label(ui, "GROUP:");
                            ui.add_sized(
                                egui::vec2(field_w, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.db_group)
                                    .vertical_align(egui::Align::Center),
                            );
                            ui.end_row();

                            label(ui, "代理主机:");
                            ui.add_sized(
                                egui::vec2(field_w, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.proxy_host)
                                    .vertical_align(egui::Align::Center),
                            );
                            ui.end_row();

                            label(ui, "代理端口:");
                            ui.add_sized(
                                egui::vec2(160.0, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.proxy_port)
                                    .vertical_align(egui::Align::Center)
                                    .hint_text("1080"),
                            );
                            ui.end_row();

                            label(ui, "备注:");
                            let remark_edit = ui.add_sized(
                                egui::vec2(field_w, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.remark)
                                    .vertical_align(egui::Align::Center),
                            );
                            if remark_edit.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                actions.enter_in_singleline = true;
                            }
                            ui.end_row();

                            label(ui, "代理类型:");
                            let proxy_label = match modal.proxy_kind.as_str() {
                                "http" => "HTTP",
                                "socks5" => "SOCKS",
                                _ => "NO_PROXY",
                            };
                            egui::ComboBox::from_id_salt("sf_db_proxy_kind_gsl5")
                                .selected_text(proxy_label)
                                .width(160.0)
                                .show_ui(ui, |ui| {
                                    for (value, text) in
                                        [("off", "NO_PROXY"), ("http", "HTTP"), ("socks5", "SOCKS")]
                                    {
                                        ui.selectable_value(
                                            &mut modal.proxy_kind,
                                            value.to_string(),
                                            text,
                                        );
                                    }
                                });
                            ui.end_row();

                            label(ui, "编码:");
                            egui::ComboBox::from_id_salt("sf_db_encoding_gsl5")
                                .selected_text(modal.encoding.as_str())
                                .width(160.0)
                                .show_ui(ui, |ui| {
                                    for enc in [
                                        TextEncoding::Auto,
                                        TextEncoding::Utf8,
                                        TextEncoding::Gbk,
                                        TextEncoding::Gb2312,
                                    ] {
                                        ui.selectable_value(&mut modal.encoding, enc, enc.as_str());
                                    }
                                });
                            ui.end_row();
                        });

                    if let Some(err) = &modal.url_error {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(err)
                                .size(metrics::FONT_SM)
                                .color(palette.danger),
                        );
                    }
                });
            return;
        }

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), metrics::TAB_H_SUB),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for (tab, label) in [
                        (ShellFormTab::Core, "基础配置"),
                        (ShellFormTab::Extra, "请求与附加"),
                    ] {
                        let resp = underline_tab(ui, palette, label, modal.tab == tab);
                        if modal.tab_has_error(tab) {
                            ui.painter().circle_filled(
                                egui::pos2(resp.rect.right() - 4.0, resp.rect.top() + 7.0),
                                3.0,
                                palette.danger,
                            );
                        }
                        if resp.clicked() {
                            modal.tab = tab;
                        }
                    }
                },
            );
            hline(ui, palette);
        });
        ui.add_space(6.0);

        if let Some(err) = &modal.error {
            if error_banner(ui, palette, err) {
                modal.error = None;
            }
            ui.add_space(6.0);
        }

        let scroll_h = ui.available_height().min(body_h).max(200.0);

        let grid_label = |ui: &mut egui::Ui, text: &str| {
            ui.allocate_ui_with_layout(
                egui::vec2(LABEL_W, metrics::CONTROL_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        egui::RichText::new(text)
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                },
            );
        };
        let grid_required_label = |ui: &mut egui::Ui, text: &str| {
            ui.allocate_ui_with_layout(
                egui::vec2(LABEL_W, metrics::CONTROL_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    ui.label(
                        egui::RichText::new(text)
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.label(
                        egui::RichText::new("*")
                            .size(metrics::FONT_SM)
                            .color(palette.danger),
                    );
                },
            );
        };

        egui::ScrollArea::vertical()
            .id_salt("shell_form_modal_scroll")
            .min_scrolled_height(scroll_h)
            .max_height(scroll_h)
            .show(ui, |ui| {
                let content_w = ui.available_width().max(320.0);
                let field_w = (content_w - LABEL_W - GRID_GAP_X).max(200.0);
                ui.spacing_mut().item_spacing.y = 8.0;

                match modal.tab {
                    ShellFormTab::Core => {
                        egui::Grid::new("shell_form_core_grid")
                            .num_columns(2)
                            .striped(false)
                            .min_col_width(LABEL_W)
                            .spacing([GRID_GAP_X, 8.0])
                            .show(ui, |ui| {
                                if modal.db_mode {
                                    grid_required_label(ui, "数据库主机");
                                    let db_host_edit = ui.add_sized(
                                        egui::vec2(field_w, metrics::CONTROL_H),
                                        egui::TextEdit::singleline(&mut modal.db_host)
                                            .vertical_align(egui::Align::Center)
                                            .hint_text("127.0.0.1 或完整 jdbc:sqlserver://..."),
                                    );
                                    if db_host_edit.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        actions.enter_in_singleline = true;
                                    }
                                    ui.end_row();

                                    grid_label(ui, "端口");
                                    ui.add_sized(
                                        egui::vec2(160.0, metrics::CONTROL_H),
                                        egui::TextEdit::singleline(&mut modal.db_port)
                                            .vertical_align(egui::Align::Center)
                                            .hint_text("1433"),
                                    );
                                    ui.end_row();

                                    grid_label(ui, "数据库类型");
                                    ui.add_enabled_ui(false, |ui| {
                                        egui::ComboBox::from_id_salt("sf_db_kind")
                                            .selected_text(&modal.db_kind)
                                            .width(150.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut modal.db_kind,
                                                    "SQL Server".to_string(),
                                                    "SQL Server",
                                                );
                                            });
                                    });
                                    ui.end_row();

                                    grid_label(ui, "服务名");
                                    ui.add_enabled(
                                        false,
                                        egui::TextEdit::singleline(&mut modal.db_service_name)
                                            .desired_width(field_w),
                                    );
                                    ui.end_row();

                                    grid_label(ui, "服务名类型");
                                    ui.add_enabled_ui(false, |ui| {
                                        egui::ComboBox::from_id_salt("sf_db_service_type")
                                            .selected_text(&modal.db_service_type)
                                            .width(150.0)
                                            .show_ui(ui, |ui| {
                                                for v in ["SID", "Service Name"] {
                                                    ui.selectable_value(
                                                        &mut modal.db_service_type,
                                                        v.to_string(),
                                                        v,
                                                    );
                                                }
                                            });
                                    });
                                    ui.end_row();
                                } else {
                                    grid_required_label(ui, "目标地址");
                                    let url_edit = ui.add_sized(
                                        egui::vec2(field_w, metrics::CONTROL_H),
                                        egui::TextEdit::singleline(&mut modal.url)
                                            .vertical_align(egui::Align::Center)
                                            .hint_text("http://host:port/shell.jsp"),
                                    );
                                    if url_edit.changed() && !modal.runtime_touched {
                                        if let Some(inferred) = infer_runtime_from_url(&modal.url) {
                                            modal.runtime = inferred;
                                        }
                                    }
                                    if url_edit.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    {
                                        actions.enter_in_singleline = true;
                                    }
                                    ui.end_row();
                                }

                                if let Some(u_err) = &modal.url_error {
                                    ui.label("");
                                    ui.label(
                                        egui::RichText::new(u_err)
                                            .size(metrics::FONT_SM)
                                            .color(palette.danger),
                                    );
                                    ui.end_row();
                                }

                                if !modal.is_database_shell_url() {
                                grid_required_label(ui, "流量配置");
                                ui.allocate_ui_with_layout(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if secondary_button(ui, palette, "去配置")
                                            .on_hover_text("打开流量配置管理窗口")
                                            .clicked()
                                        {
                                            actions.open_profiles_tool = true;
                                        }
                                        if icon_button(
                                            ui,
                                            palette,
                                            IconKind::Refresh,
                                            13.0,
                                            "刷新流量配置列表",
                                        )
                                        .clicked()
                                        {
                                            actions.refresh_c2_profiles = true;
                                        }
                                        let combo_w = ui.available_width().max(120.0);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(combo_w, metrics::CONTROL_H),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                let (selected_label, selected_color) = if modal
                                                    .c2_profile
                                                    .is_empty()
                                                {
                                                    if c2_profiles.is_empty() {
                                                        (
                                                            "暂无已保存配置 — 点击右侧「去配置」"
                                                                .to_string(),
                                                            palette.text_muted,
                                                        )
                                                    } else {
                                                        (
                                                            "请选择流量配置".to_string(),
                                                            palette.text_muted,
                                                        )
                                                    }
                                                } else {
                                                    (modal.c2_profile.clone(), palette.text_primary)
                                                };
                                                egui::ComboBox::from_id_salt("sf_c2_profile")
                                                    .selected_text(
                                                        egui::RichText::new(selected_label)
                                                            .size(metrics::FONT_MD)
                                                            .color(selected_color),
                                                    )
                                                    .width(combo_w)
                                                    .show_ui(ui, |ui| {
                                                        if c2_profiles.is_empty() {
                                                            ui.label(
                                                                egui::RichText::new(
                                                                    "暂无可用流量配置，请先创建或刷新",
                                                                )
                                                                .size(metrics::FONT_SM)
                                                                .color(palette.text_muted),
                                                            );
                                                            if ui
                                                                .selectable_label(
                                                                    false,
                                                                    egui::RichText::new(
                                                                        "打开流量配置管理...",
                                                                    )
                                                                    .size(metrics::FONT_SM)
                                                                    .color(palette.accent_text),
                                                                )
                                                                .clicked()
                                                            {
                                                                actions.open_profiles_tool = true;
                                                            }
                                                        } else {
                                                            for name in c2_profiles {
                                                                ui.selectable_value(
                                                                    &mut modal.c2_profile,
                                                                    name.clone(),
                                                                    name,
                                                                );
                                                            }
                                                        }
                                                    });
                                            },
                                        );
                                    },
                                );
                                ui.end_row();

                                if let Some(c_err) = &modal.c2_error {
                                    ui.label("");
                                    ui.label(
                                        egui::RichText::new(c_err)
                                            .size(metrics::FONT_SM)
                                            .color(palette.danger),
                                    );
                                    ui.end_row();
                                }
                                }

                                grid_label(ui, "载荷");
                                ui.allocate_ui_with_layout(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let enc_label_w = ui
                                            .fonts(|f| {
                                                f.layout_no_wrap(
                                                    "编码".to_string(),
                                                    egui::FontId::proportional(metrics::FONT_SM),
                                                    palette.text_muted,
                                                )
                                                .size()
                                                .x
                                            })
                                            .ceil();
                                        let rt_w = ((field_w - enc_label_w - 16.0) * 0.54)
                                            .floor()
                                            .max(90.0);
                                        let prev_rt = modal.runtime;
                                        egui::ComboBox::from_id_salt("sf_runtime")
                                            .selected_text(shell_runtime_label(modal.runtime))
                                            .width(rt_w)
                                            .show_ui(ui, |ui| {
                                                for rt in [
                                                    RuntimeKind::Java,
                                                    RuntimeKind::NetFramework,
                                                    RuntimeKind::NetCore,
                                                    RuntimeKind::NodeJs,
                                                ] {
                                                    ui.selectable_value(
                                                        &mut modal.runtime,
                                                        rt,
                                                        shell_runtime_label(rt),
                                                    );
                                                }
                                            });
                                        if modal.runtime != prev_rt {
                                            modal.runtime_touched = true;
                                        }

                                        ui.label(
                                            egui::RichText::new("编码")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        let enc_w = ui.available_width().max(80.0);
                                        egui::ComboBox::from_id_salt("sf_encoding")
                                            .selected_text(modal.encoding.as_str())
                                            .width(enc_w)
                                            .show_ui(ui, |ui| {
                                                for enc in [
                                                    TextEncoding::Utf8,
                                                    TextEncoding::Auto,
                                                    TextEncoding::Gbk,
                                                    TextEncoding::Gb2312,
                                                ] {
                                                    ui.selectable_value(
                                                        &mut modal.encoding,
                                                        enc,
                                                        enc.as_str(),
                                                    );
                                                }
                                            });
                                    },
                                );
                                ui.end_row();

                                grid_label(
                                    ui,
                                    if modal.is_database_shell_url() {
                                        "数据库用户名"
                                    } else {
                                        "连接密码"
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let eye_w = metrics::CONTROL_H;
                                        let rand_w = 46.0;
                                        let input_w = (field_w - eye_w - rand_w - 8.0).max(100.0);
                                        let is_db_shell = modal.is_database_shell_url();
                                        let pw_edit = ui.add_sized(
                                            egui::vec2(input_w, metrics::CONTROL_H),
                                            egui::TextEdit::singleline(&mut modal.password)
                                                .vertical_align(egui::Align::Center)
                                                .hint_text(if is_db_shell {
                                                    "数据库用户名，例如 sa"
                                                } else {
                                                    "连接鉴权密码"
                                                }),
                                        );
                                        if pw_edit.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        {
                                            actions.enter_in_singleline = true;
                                        }
                                        if ui
                                            .add_sized(
                                                egui::vec2(rand_w, metrics::CONTROL_H),
                                                egui::Button::new(
                                                    egui::RichText::new("随机")
                                                        .size(metrics::FONT_SM),
                                                ),
                                            )
                                            .clicked()
                                        {
                                            modal.password = random_token(12);
                                        }
                                    },
                                );
                                ui.end_row();

                                grid_label(
                                    ui,
                                    if modal.is_database_shell_url() {
                                        "数据库密码"
                                    } else {
                                        "通信密钥"
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let eye_w = metrics::CONTROL_H;
                                        let rand_w = 46.0;
                                        let input_w = (field_w - eye_w - rand_w - 8.0).max(100.0);
                                        let is_db_shell = modal.is_database_shell_url();
                                        let sk_edit = ui.add_sized(
                                            egui::vec2(input_w, metrics::CONTROL_H),
                                            egui::TextEdit::singleline(&mut modal.secret_key)
                                                .vertical_align(egui::Align::Center)
                                                .hint_text(if is_db_shell {
                                                    "数据库登录密码"
                                                } else {
                                                    "16 字符密钥"
                                                }),
                                        );
                                        if sk_edit.lost_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                        {
                                            actions.enter_in_singleline = true;
                                        }
                                        if ui
                                            .add_sized(
                                                egui::vec2(rand_w, metrics::CONTROL_H),
                                                egui::Button::new(
                                                    egui::RichText::new("随机")
                                                        .size(metrics::FONT_SM),
                                                ),
                                            )
                                            .clicked()
                                        {
                                            modal.secret_key = random_token(16);
                                        }
                                    },
                                );
                                ui.end_row();

                                grid_label(ui, "备注名称");
                                let r_edit = ui.add_sized(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::TextEdit::singleline(&mut modal.remark)
                                        .vertical_align(egui::Align::Center)
                                        .hint_text("输入目标备注（如 prod-tomcat-01）"),
                                );
                                if r_edit.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    actions.enter_in_singleline = true;
                                }
                                ui.end_row();

                                grid_label(ui, "错误重试");
                                ui.allocate_ui_with_layout(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.add(
                                            egui::DragValue::new(&mut modal.err_retry_num)
                                                .range(0..=3000)
                                                .speed(1)
                                                .suffix(" 次"),
                                        );
                                        ui.label(
                                            egui::RichText::new("0=跟随流量配置 (默认 5)")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                    },
                                );
                                ui.end_row();
                            });

                        ui.add_space(8.0);
                        hline(ui, palette);
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("网络与传输")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        egui::Grid::new("shell_form_network_grid")
                            .num_columns(2)
                            .striped(false)
                            .min_col_width(LABEL_W)
                            .spacing([GRID_GAP_X, 8.0])
                            .show(ui, |ui| {
                                grid_label(ui, "代理类型");
                                ui.allocate_ui_with_layout(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        egui::ComboBox::from_id_salt("sf_proxy_kind")
                                            .selected_text(&modal.proxy_kind)
                                            .width(110.0)
                                            .show_ui(ui, |ui| {
                                                for k in ["off", "http", "socks5"] {
                                                    ui.selectable_value(
                                                        &mut modal.proxy_kind,
                                                        k.to_string(),
                                                        k,
                                                    );
                                                }
                                            });
                                        if modal.proxy_kind == "off" {
                                            ui.label(
                                                egui::RichText::new("直连目标，不经过代理")
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_muted),
                                            );
                                        }
                                    },
                                );
                                ui.end_row();

                                if modal.proxy_kind != "off" {
                                    grid_label(ui, "代理地址");
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(field_w, metrics::CONTROL_H),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let port_label_w = 36.0;
                                            let port_drag_w = 72.0;
                                            let host_w =
                                                (field_w - port_label_w - port_drag_w - 12.0)
                                                    .max(100.0);
                                            ui.add_sized(
                                                egui::vec2(host_w, metrics::CONTROL_H),
                                                egui::TextEdit::singleline(&mut modal.proxy_host)
                                                    .vertical_align(egui::Align::Center)
                                                    .hint_text("127.0.0.1"),
                                            );
                                            ui.label(
                                                egui::RichText::new("端口")
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_muted),
                                            );
                                            ui.add_sized(
                                                egui::vec2(port_drag_w, metrics::CONTROL_H),
                                                egui::TextEdit::singleline(&mut modal.proxy_port)
                                                    .vertical_align(egui::Align::Center)
                                                    .hint_text("1080"),
                                            );
                                        },
                                    );
                                    ui.end_row();

                                    if let Some(p_err) = &modal.proxy_error {
                                        ui.label("");
                                        ui.label(
                                            egui::RichText::new(p_err)
                                                .size(metrics::FONT_SM)
                                                .color(palette.danger),
                                        );
                                        ui.end_row();
                                    }

                                    grid_label(ui, "代理凭据");
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(field_w, metrics::CONTROL_H),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let eye_w = metrics::CONTROL_H;
                                            let half_cred =
                                                ((field_w - eye_w - 12.0) * 0.5).floor().max(80.0);
                                            ui.add_sized(
                                                egui::vec2(half_cred, metrics::CONTROL_H),
                                                egui::TextEdit::singleline(
                                                    &mut modal.proxy_username,
                                                )
                                                .vertical_align(egui::Align::Center)
                                                .hint_text("用户名（可选）"),
                                            );
                                            ui.add_sized(
                                                egui::vec2(half_cred, metrics::CONTROL_H),
                                                egui::TextEdit::singleline(
                                                    &mut modal.proxy_password,
                                                )
                                                .vertical_align(egui::Align::Center)
                                                .hint_text("密码（可选）"),
                                            );

                                        },
                                    );
                                    ui.end_row();
                                }

                                grid_label(ui, "连接超时");
                                ui.allocate_ui_with_layout(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.add(
                                            egui::DragValue::new(&mut modal.connect_ms)
                                                .speed(500)
                                                .range(1000..=600_000)
                                                .suffix(" ms"),
                                        );
                                        ui.label(
                                            egui::RichText::new("默认 10000 ms")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                    },
                                );
                                ui.end_row();

                                grid_label(ui, "读取超时");
                                ui.allocate_ui_with_layout(
                                    egui::vec2(field_w, metrics::CONTROL_H),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.add(
                                            egui::DragValue::new(&mut modal.read_ms)
                                                .speed(500)
                                                .range(1000..=600_000)
                                                .suffix(" ms"),
                                        );
                                        ui.label(
                                            egui::RichText::new("默认 60000 ms")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                    },
                                );
                                ui.end_row();
                            });

                        ui.add_space(4.0);
                        egui::CollapsingHeader::new(
                            egui::RichText::new("分块传输设置")
                                .size(metrics::FONT_SM)
                                .color(palette.text_primary),
                        )
                        .id_salt("sf_chunk_collapse")
                        .default_open(false)
                        .show(ui, |ui| {
                            egui::Grid::new("shell_form_chunk_grid")
                                .num_columns(2)
                                .striped(false)
                                .min_col_width(LABEL_W)
                                .spacing([GRID_GAP_X, 8.0])
                                .show(ui, |ui| {
                                    grid_label(ui, "上传分块");
                                    ui.add(
                                        egui::DragValue::new(&mut modal.upload_bytes)
                                            .speed(4096)
                                            .range(4096..=16_777_216)
                                            .suffix(" B"),
                                    );
                                    ui.end_row();

                                    grid_label(ui, "下载分块");
                                    ui.add(
                                        egui::DragValue::new(&mut modal.download_bytes)
                                            .speed(4096)
                                            .range(4096..=16_777_216)
                                            .suffix(" B"),
                                    );
                                    ui.end_row();
                                });
                        });
                    }
                    ShellFormTab::Extra => {
                        ui.allocate_ui_with_layout(
                            egui::vec2(content_w, metrics::CONTROL_H),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.label(
                                    egui::RichText::new("自定义请求头")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let has_headers = !modal.headers_text.trim().is_empty();
                                        if ui
                                            .add_enabled_ui(has_headers, |ui| {
                                                ghost_button(ui, palette, "清空", false)
                                            })
                                            .inner
                                            .clicked()
                                        {
                                            modal.headers_text.clear();
                                        }
                                        if ghost_button(ui, palette, "默认请求头", false)
                                            .on_hover_text(
                                                "插入完整 Chrome 默认请求头（顺序按真实浏览器排列；Cookie 始终由传输层排在最后）",
                                            )
                                            .clicked()
                                        {
                                            apply_default_browser_headers(&mut modal.headers_text);
                                        }
                                    },
                                );
                            },
                        );
                        let box_w = (content_w - 10.0).max(200.0);
                        ui.add(
                            egui::TextEdit::multiline(&mut modal.headers_text)
                                .desired_rows(5)
                                .desired_width(box_w)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("Header-Name: value（每行一条）"),
                        );
                        if let Some(line_no) = first_missing_colon_header_line(&modal.headers_text)
                        {
                            ui.label(
                                egui::RichText::new(format!(
                                    "第 {line_no} 行缺少冒号分隔符，建议格式: Header-Name: value"
                                ))
                                .size(metrics::FONT_SM)
                                .color(palette.warning),
                            );
                        }

                        ui.label(
                            egui::RichText::new("环境变量")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.add(
                            egui::TextEdit::multiline(&mut modal.env_text)
                                .desired_rows(3)
                                .desired_width(box_w)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("KEY=VALUE（每行一条）"),
                        );

                        ui.label(
                            egui::RichText::new("工作区笔记")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.add(
                            egui::TextEdit::multiline(&mut modal.note)
                                .desired_rows(3)
                                .desired_width(box_w)
                                .hint_text("记录目标背景、权限或注意事项..."),
                        );
                    }
                }
            });
    }

    fn render_shell_form_footer(
        ui: &mut egui::Ui,
        palette: &Palette,
        modal: &mut ShellFormModal,
        submit_save: &mut bool,
        submit_test: &mut bool,
        enter_in_singleline: bool,
    ) {
        let has_test_feedback = modal.test_pending.is_some()
            || modal.test_status.is_some()
            || modal.test_error.is_some();
        if has_test_feedback {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), metrics::SUB_BAR_H),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if modal.test_pending.is_some() {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("正在测试连接（仅试连，不写入数据库）...")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    } else if let Some(ok_msg) = &modal.test_status {
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 3.0, palette.success);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(ok_msg)
                                    .size(metrics::FONT_SM)
                                    .color(palette.success),
                            )
                            .truncate(),
                        )
                        .on_hover_text(ok_msg);
                    } else if let Some(err_msg) = &modal.test_error {
                        let err_copy = err_msg.clone();
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 3.0, palette.danger);
                        ui.label(
                            egui::RichText::new("测试失败:")
                                .font(semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.danger),
                        );
                        let copy_w = 42.0;
                        let msg_w = (ui.available_width() - copy_w - 8.0).max(80.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(msg_w, metrics::SUB_BAR_H),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&err_copy)
                                            .size(metrics::FONT_SM)
                                            .color(palette.danger),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&err_copy);
                            },
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("复制")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    )
                                    .fill(egui::Color32::TRANSPARENT)
                                    .stroke(egui::Stroke::NONE),
                                )
                                .on_hover_text("复制失败原因")
                                .clicked()
                            {
                                copy_to_clipboard(ui.ctx(), &err_copy);
                            }
                        });
                    }
                },
            );
            ui.add_space(4.0);
        }

        if modal.db_mode {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 28.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let busy = modal.saving || modal.test_pending.is_some();
                    let action_label = if modal.is_edit { "修改" } else { "添加" };
                    if ui
                        .add_enabled_ui(!busy, |ui| primary_button(ui, palette, action_label))
                        .inner
                        .clicked()
                        || (!modal.saving && enter_in_singleline)
                    {
                        *submit_save = true;
                    }
                    if ui
                        .add_enabled_ui(!busy, |ui| secondary_button(ui, palette, "测试连接"))
                        .inner
                        .clicked()
                    {
                        *submit_test = true;
                    }
                    if modal.saving {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("保存中...")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    }
                },
            );
            return;
        }

        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let busy = modal.saving || modal.test_pending.is_some();
                if ui
                    .add_enabled_ui(!busy, |ui| secondary_button(ui, palette, "测试连接"))
                    .inner
                    .on_hover_text("测试草稿配置连通性，不会自动保存 (Ctrl+T)")
                    .clicked()
                {
                    *submit_test = true;
                }
                if modal.saving {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new("保存中...")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                } else if !has_test_feedback {
                    let right_reserve_w = 116.0;
                    let hint_w = (ui.available_width() - right_reserve_w).max(0.0);
                    if hint_w >= 80.0 {
                        ui.allocate_ui_with_layout(
                            egui::vec2(hint_w, 28.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(
                                            "按 Ctrl+T 试连草稿配置，Ctrl+Enter 保存",
                                        )
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!modal.saving, |ui| primary_button(ui, palette, "保存"))
                        .inner
                        .on_hover_text("保存目标配置 (Ctrl+Enter)")
                        .clicked()
                        || (!modal.saving && enter_in_singleline)
                    {
                        *submit_save = true;
                    }
                    if ui
                        .add_enabled_ui(!modal.saving, |ui| secondary_button(ui, palette, "取消"))
                        .inner
                        .clicked()
                    {
                        modal.cancelled = true;
                    }
                });
            },
        );
    }

    fn render_test_modal(&mut self, ctx: &egui::Context, owner: &ModalOwner) {
        if !self.test_modal.as_ref().is_some_and(|m| &m.owner == owner) {
            return;
        }
        let Some(mut modal) = self.test_modal.take() else {
            return;
        };
        let palette = self.state.palette();
        let (shell_url, meta_line) = if let Some(s) = self.state.find_shell(&modal.shell_id) {
            let proxy_desc = if s.proxy.kind == "off" || s.proxy.host.trim().is_empty() {
                "直连".to_string()
            } else {
                format!("代理 {}://{}:{}", s.proxy.kind, s.proxy.host, s.proxy.port)
            };
            let profile_desc = if s.c2_profile.trim().is_empty() {
                "-"
            } else {
                s.c2_profile.as_str()
            };
            (
                s.url.clone(),
                format!(
                    "{} · {} · {} · {}",
                    s.runtime.as_str(),
                    profile_desc,
                    s.encoding.as_str(),
                    proxy_desc
                ),
            )
        } else {
            (modal.shell_id.clone(), String::new())
        };

        let mut keep_open = true;
        let mut close_clicked = false;
        let mut open_wb = false;
        let mut retest = false;
        let mut copy_details: Option<String> = None;

        let win_resp = egui::Window::new("目标连通性测试")
            .id(egui::Id::new(("test_modal_win", owner_salt(owner))))
            .order(egui::Order::Middle)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .min_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut keep_open)
            .show(ctx, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&shell_url)
                            .size(metrics::FONT_SM)
                            .monospace()
                            .color(palette.text_primary),
                    )
                    .wrap(),
                );
                if !meta_line.is_empty() {
                    ui.label(
                        egui::RichText::new(&meta_line)
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                }
                ui.add_space(4.0);
                hline(ui, &palette);
                ui.add_space(6.0);

                if modal.pending.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("正在探测目标运行时...")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    });
                } else if let Some(err) = &modal.error {
                    let _ = error_banner(ui, &palette, err);
                    ui.add_space(4.0);
                    code_block(ui, &palette, "test_modal_err", Some("错误详情"), err, 120.0);
                } else if let Some(res) = &modal.result {
                    ui.horizontal(|ui| {
                        status_badge(
                            ui,
                            &palette,
                            if res.connected {
                                "连通正常"
                            } else {
                                "未连通"
                            },
                            if res.connected {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Danger
                            },
                        );
                        if let Some(ms) = modal.latency_ms {
                            status_badge(ui, &palette, &format!("{ms} ms"), BadgeTone::Info);
                        }
                    });
                    ui.add_space(6.0);
                    framed_container(&palette).show(ui, |ui| {
                        egui::Grid::new("test_modal_info_grid")
                            .num_columns(2)
                            .striped(false)
                            .min_col_width(88.0)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("操作系统")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.monospace(&res.info.os);
                                ui.end_row();
                                ui.label(
                                    egui::RichText::new("当前用户")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.monospace(&res.info.user);
                                ui.end_row();
                                ui.label(
                                    egui::RichText::new("系统架构")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.monospace(&res.info.arch);
                                ui.end_row();
                                ui.label(
                                    egui::RichText::new("主机名称")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.monospace(&res.info.hostname);
                                ui.end_row();
                            });
                    });
                }

                ui.add_space(10.0);
                hline(ui, &palette);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add_enabled_ui(modal.pending.is_none(), |ui| {
                            secondary_button(ui, &palette, "重新测试")
                        })
                        .inner
                        .clicked()
                    {
                        retest = true;
                    }
                    let has_details = modal.result.is_some() || modal.error.is_some();
                    if ui
                        .add_enabled_ui(has_details, |ui| {
                            secondary_button(ui, &palette, "复制详情")
                        })
                        .inner
                        .clicked()
                    {
                        let mut lines = vec![format!("URL: {shell_url}")];
                        if !meta_line.is_empty() {
                            lines.push(format!("配置: {meta_line}"));
                        }
                        if let Some(ms) = modal.latency_ms {
                            lines.push(format!("耗时: {ms} ms"));
                        }
                        if let Some(res) = &modal.result {
                            lines.push(format!(
                                "状态: {}",
                                if res.connected {
                                    "连通正常"
                                } else {
                                    "未连通"
                                }
                            ));
                            lines.push(format!(
                                "信息: OS={} | User={} | Arch={} | Host={}",
                                res.info.os, res.info.user, res.info.arch, res.info.hostname
                            ));
                        } else if let Some(err) = &modal.error {
                            lines.push(format!("错误: {err}"));
                        }
                        copy_details = Some(lines.join("\n"));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let already_inside =
                            matches!(owner, ModalOwner::Target(ref id) if id == &modal.shell_id);
                        if !already_inside
                            && modal.result.as_ref().map(|r| r.connected).unwrap_or(false)
                            && primary_button(ui, &palette, "进入目标").clicked()
                        {
                            open_wb = true;
                        }
                        if secondary_button(ui, &palette, "关闭").clicked() {
                            close_clicked = true;
                        }
                    });
                });
            });
        if let Some(inner) = win_resp {
            ctx.move_to_top(inner.response.layer_id);
        }

        if let Some(text) = copy_details {
            copy_to_clipboard(ctx, &text);
            self.state.toast_info("已复制连通性诊断详情");
        }
        if retest {
            modal.started = Instant::now();
            modal.error = None;
            modal.pending = Some(self.state.backend.test_shell(&modal.shell_id));
            self.state
                .shell_states
                .insert(modal.shell_id.clone(), TargetConnState::Testing);
        }
        if open_wb {
            self.state.emit_event(UiEvent::OpenWorkbench {
                shell_id: modal.shell_id.clone(),
                tab: None,
            });
            close_clicked = true;
        }

        if keep_open && !close_clicked {
            self.test_modal = Some(modal);
        }
    }

    fn render_delete_modal(&mut self, ctx: &egui::Context, owner: &ModalOwner) {
        if !self
            .delete_modal
            .as_ref()
            .is_some_and(|m| &m.owner == owner)
        {
            return;
        }
        let Some(mut modal) = self.delete_modal.take() else {
            return;
        };
        let palette = self.state.palette();
        let spec = ConfirmDialogSpec {
            id: egui::Id::new(("delete_modal_win", owner_salt(owner))),
            title: "确认删除目标",
            confirm_label: "确认删除",
            cancel_label: "取消",
            tone: ConfirmTone::Danger,
            busy: modal.deleting,
            busy_label: Some("删除中..."),
            error: modal.error.as_deref(),
        };

        let outcome = confirm_dialog_window(ctx, &palette, &spec, |ui| {
            ui.label(
                egui::RichText::new(format!("确定要删除目标 \"{}\" 吗？", modal.label))
                    .font(semibold_font_for(ui, metrics::FONT_MD))
                    .color(palette.text_primary),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&modal.url)
                        .size(metrics::FONT_SM)
                        .monospace()
                        .color(palette.text_muted),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("此操作会从本地数据库永久移除该目标配置与密钥。")
                    .size(metrics::FONT_SM)
                    .color(palette.warning),
            );
        });

        match outcome {
            ConfirmDialogOutcome::Confirmed => {
                modal.deleting = true;
                modal.error = None;
                let rx = self.state.backend.delete_shell(&modal.shell_id);
                self.pending_delete_shell = Some((modal.shell_id.clone(), modal.owner.clone(), rx));
                self.delete_modal = Some(modal);
            }
            ConfirmDialogOutcome::Cancelled => {
                if modal.deleting {
                    self.delete_modal = Some(modal);
                }
            }
            ConfirmDialogOutcome::Open => {
                self.delete_modal = Some(modal);
            }
        }
    }

    fn render_zip_modal(&mut self, ctx: &egui::Context, owner: &ModalOwner) {
        if !self.zip_modal.as_ref().is_some_and(|m| &m.owner == owner) {
            return;
        }
        let Some(mut modal) = self.zip_modal.take() else {
            return;
        };
        let palette = self.state.palette();
        let mut keep_open = true;
        let mut close = false;
        let mut run = false;

        let win_resp = egui::Window::new("压缩包管理")
            .id(egui::Id::new(("zip_modal_win", owner_salt(owner))))
            .order(egui::Order::Middle)
            .collapsible(false)
            .resizable(true)
            .default_width(550.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut keep_open)
            .show(ctx, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), metrics::TAB_H_SUB + 2.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        for (m, label) in [
                            (ZipModalMode::Inspect, "查看列表"),
                            (ZipModalMode::Compress, "压缩目录"),
                            (ZipModalMode::Extract, "解压文件"),
                        ] {
                            if underline_tab(ui, &palette, label, modal.mode == m).clicked() {
                                modal.mode = m;
                            }
                        }
                    },
                );
                hline(ui, &palette);
                ui.add_space(6.0);

                if let Some(err) = &modal.error {
                    let _ = error_banner(ui, &palette, err);
                    ui.add_space(4.0);
                }

                egui::Grid::new("zip_modal_grid")
                    .num_columns(2)
                    .striped(false)
                    .min_col_width(96.0)
                    .spacing([10.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("压缩包路径");
                        ui.add_sized(
                            egui::vec2(400.0, metrics::CONTROL_H),
                            egui::TextEdit::singleline(&mut modal.archive_path),
                        );
                        ui.end_row();

                        if modal.mode == ZipModalMode::Compress {
                            ui.label("源路径");
                            ui.add_sized(
                                egui::vec2(400.0, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.source_path),
                            );
                            ui.end_row();

                            ui.label("压缩级别");
                            ui.add(egui::Slider::new(&mut modal.compression_level, 0..=9));
                            ui.end_row();
                        } else if modal.mode == ZipModalMode::Extract {
                            ui.label("解压目标目录");
                            ui.add_sized(
                                egui::vec2(400.0, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut modal.dest_path),
                            );
                            ui.end_row();
                        }
                    });

                ui.add_space(8.0);
                hline(ui, &palette);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if modal.pending.is_some() {
                        ui.spinner();
                        ui.label("执行中...");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if modal.pending.is_none() && primary_button(ui, &palette, "执行").clicked()
                        {
                            run = true;
                        }
                        if secondary_button(ui, &palette, "关闭").clicked() {
                            close = true;
                        }
                    });
                });

                if !modal.output.is_empty() {
                    ui.add_space(6.0);
                    code_block(
                        ui,
                        &palette,
                        "zip_modal_output",
                        Some("返回结果"),
                        &modal.output,
                        220.0,
                    );
                }
            });
        if let Some(inner) = win_resp {
            ctx.move_to_top(inner.response.layer_id);
        }

        if run && modal.pending.is_none() {
            modal.error = None;
            modal.pending = Some(match modal.mode {
                ZipModalMode::Inspect => self
                    .state
                    .backend
                    .zip_list(&modal.shell_id, modal.archive_path.trim()),
                ZipModalMode::Compress => self.state.backend.zip_compress(
                    &modal.shell_id,
                    modal.source_path.trim(),
                    modal.archive_path.trim(),
                    modal.compression_level,
                ),
                ZipModalMode::Extract => self.state.backend.zip_extract(
                    &modal.shell_id,
                    modal.archive_path.trim(),
                    modal.dest_path.trim(),
                ),
            });
        }

        if keep_open && !close {
            self.zip_modal = Some(modal);
        }
    }

    fn render_shortcuts_modal(&mut self, ctx: &egui::Context, owner: &ModalOwner) {
        if !self.shortcuts_modal_open || &self.shortcuts_modal_owner != owner {
            return;
        }
        let palette = self.state.palette();
        let mut open = self.shortcuts_modal_open;
        let mut close_clicked = false;
        let max_body_h = (ctx.screen_rect().height() - 160.0).clamp(240.0, 480.0);

        let win_resp = egui::Window::new("快捷键说明")
            .id(egui::Id::new(("shortcuts_modal_win", owner_salt(owner))))
            .order(egui::Order::Middle)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .min_width(440.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                let sections: &[(&str, &[(&str, &str)])] = &[
                    (
                        "主窗口",
                        &[
                            ("Ctrl + N", "新建目标配置"),
                            ("Ctrl + F", "聚焦顶部目标过滤框"),
                            ("Ctrl + B", "显示 / 隐藏筛选侧栏（宽屏）"),
                            ("Ctrl + L", "展开 / 收起底部运行日志"),
                            ("F5", "刷新目标列表、任务与健康状态"),
                            ("↑ / ↓ / Enter", "切换选中目标 / 打开目标工作台"),
                            ("F2 / Delete", "编辑 / 删除选中目标配置"),
                            ("Ctrl + T / Ctrl + C", "测试选中目标连通性 / 复制目标地址"),
                            ("Ctrl + A", "全选当前筛选目标"),
                        ],
                    ),
                    (
                        "目标工作台",
                        &[
                            ("Ctrl + 1..9", "切换 9 大顶层工作台分组"),
                            ("Ctrl + Tab / Shift+Tab", "顺序 / 逆序切换工作台分组"),
                            ("F5", "刷新当前工作台模块"),
                            ("Ctrl + Enter", "执行命令 / 发送请求 / 生成载荷"),
                            ("Ctrl + S / Ctrl + F", "保存内容 / 页内检索"),
                            (
                                "Ctrl + L / Ctrl + U",
                                "终端清屏 / 清空输入行（文件管理切路径）",
                            ),
                            ("Ctrl + W", "关闭当前目标窗口（非输入焦点时）"),
                        ],
                    ),
                    (
                        "全局与工具窗",
                        &[
                            ("Alt + 0", "聚焦返回主窗口"),
                            ("Ctrl + Shift + T", "打开任务与传输独立窗口"),
                            ("F1 / ?", "打开快捷键说明（主窗非输入焦点）"),
                            ("Ctrl + T / Ctrl + Enter", "目标表单窗口内试连 / 保存"),
                            ("Ctrl + W", "关闭当前独立工具窗口"),
                            ("Esc", "依次关闭下拉菜单 / 弹窗 / 关于与任务窗"),
                        ],
                    ),
                ];

                egui::ScrollArea::vertical()
                    .id_salt("shortcuts_help_scroll")
                    .max_height(max_body_h)
                    .show(ui, |ui| {
                        for (idx, (section_title, rows)) in sections.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(10.0);
                            }
                            ui.label(
                                egui::RichText::new(*section_title)
                                    .font(semibold_font_for(ui, metrics::FONT_SM))
                                    .color(palette.accent_text),
                            );
                            ui.add_space(3.0);
                            hline(ui, &palette);
                            ui.add_space(5.0);

                            egui::Grid::new(("shortcuts_help_grid", idx))
                                .num_columns(2)
                                .striped(false)
                                .min_col_width(168.0)
                                .spacing([14.0, 5.0])
                                .show(ui, |ui| {
                                    for (keys, desc) in *rows {
                                        ui.label(
                                            egui::RichText::new(*keys)
                                                .size(metrics::FONT_SM)
                                                .monospace()
                                                .color(palette.text_primary),
                                        );
                                        ui.label(
                                            egui::RichText::new(*desc)
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.end_row();
                                    }
                                });
                        }
                    });

                ui.add_space(10.0);
                hline(ui, &palette);
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                    if secondary_button(ui, &palette, "关闭").clicked() {
                        close_clicked = true;
                    }
                });
            });
        if let Some(inner) = win_resp {
            ctx.move_to_top(inner.response.layer_id);
        }
        self.shortcuts_modal_open = open && !close_clicked;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ShellFormTab {
    #[default]
    Core,
    Extra,
}

#[derive(Default)]
struct ShellFormTabActions {
    enter_in_singleline: bool,
    refresh_c2_profiles: bool,
    open_profiles_tool: bool,
}

struct ShellFormModal {
    tab: ShellFormTab,
    is_edit: bool,
    id: String,
    url: String,
    url_error: Option<String>,
    c2_error: Option<String>,
    db_mode: bool,
    db_host: String,
    db_port: String,
    db_kind: String,
    db_group: String,
    db_service_name: String,
    db_service_type: String,
    runtime: RuntimeKind,
    runtime_touched: bool,
    encoding: TextEncoding,
    c2_profile: String,
    password: String,
    secret_key: String,
    proxy_kind: String,
    proxy_host: String,
    proxy_port: String,
    proxy_username: String,
    proxy_password: String,
    proxy_error: Option<String>,
    headers_text: String,
    connect_ms: u64,
    read_ms: u64,
    err_retry_num: u32,
    upload_bytes: usize,
    download_bytes: usize,
    remark: String,
    note: String,
    env_text: String,
    extras: Value,
    saving: bool,
    cancelled: bool,
    error: Option<String>,
    test_started: Option<Instant>,
    test_pending: Option<PendingResult<ShellTestResult>>,
    test_status: Option<String>,
    test_error: Option<String>,
}

impl ShellFormModal {
    fn is_database_shell_url(&self) -> bool {
        ws_core::model::is_database_shell_url(&self.url)
    }

    fn new_database_shell() -> Self {
        let mut modal = Self::new_create();
        modal.db_mode = true;
        modal.db_host = "127.0.0.1".to_string();
        modal.db_port = "1433".to_string();
        modal.db_kind = "SQL Server".to_string();
        modal.db_service_name = "ORCL".to_string();
        modal.db_service_type = "SID".to_string();
        modal.db_group = "/".to_string();
        modal.url = "jdbc:sqlserver://127.0.0.1:1433".to_string();
        modal.runtime = RuntimeKind::NetFramework;
        modal.runtime_touched = true;
        modal.encoding = TextEncoding::Auto;
        modal.proxy_kind = "off".to_string();
        modal.proxy_host = "127.0.0.1".to_string();
        modal.proxy_port = "1080".to_string();
        modal.c2_profile.clear();
        modal.password = "sa".to_string();
        modal.secret_key = String::new();
        modal.remark = "备注".to_string();
        modal
    }

    fn compose_database_shell_url(&self) -> String {
        let host = self.db_host.trim();
        if host.to_ascii_lowercase().starts_with("jdbc:") {
            return host.to_string();
        }
        let port = self.db_port.trim().parse::<u16>().unwrap_or(1433);
        if self.db_kind == "Oracle" {
            let service = self.db_service_name.trim();
            if self.db_service_type == "SID" {
                return format!("jdbc:oracle:thin:@{}:{}:{}", host, port, service);
            }
            return format!("jdbc:oracle:thin:@//{}:{}/{}", host, port, service);
        }
        if host.contains('\\') {
            return format!("jdbc:sqlserver://{host}");
        }
        format!("jdbc:sqlserver://{host}:{}", port)
    }

    fn new_create() -> Self {
        let def = ShellProfile::default();
        Self {
            tab: ShellFormTab::Core,
            is_edit: false,
            id: String::new(),
            url: String::new(),
            url_error: None,
            c2_error: None,
            db_mode: false,
            db_host: "127.0.0.1".to_string(),
            db_port: "1433".to_string(),
            db_kind: "SQL Server".to_string(),
            db_group: "/".to_string(),
            db_service_name: "ORCL".to_string(),
            db_service_type: "SID".to_string(),
            runtime: def.runtime,
            runtime_touched: false,
            encoding: TextEncoding::Utf8,
            c2_profile: def.c2_profile,
            password: String::new(),
            secret_key: String::new(),
            proxy_kind: def.proxy.kind,
            proxy_host: def.proxy.host,
            proxy_port: def.proxy.port.to_string(),
            proxy_username: def.proxy.username,
            proxy_password: String::new(),
            proxy_error: None,
            headers_text: default_browser_headers_text(),
            connect_ms: 10_000,
            read_ms: 60_000,
            err_retry_num: 5,
            upload_bytes: def.chunk.upload_bytes,
            download_bytes: def.chunk.download_bytes,
            remark: String::new(),
            note: String::new(),
            env_text: String::new(),
            extras: Value::Null,
            saving: false,
            cancelled: false,
            error: None,
            test_started: None,
            test_pending: None,
            test_status: None,
            test_error: None,
        }
    }

    fn from_existing(p: &ShellProfile) -> Self {
        let headers_text = if p.headers.is_empty() {
            default_browser_headers_text()
        } else {
            p.headers
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let env_text = p
            .env
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            tab: ShellFormTab::Core,
            is_edit: true,
            id: p.id.clone(),
            url: p.url.clone(),
            url_error: None,
            c2_error: None,
            db_mode: ws_core::model::is_sqlserver_database_url(&p.url)
                || ws_core::model::is_oracle_database_url(&p.url),
            db_host: parse_jdbc_oracle_host(&p.url)
                .or_else(|| parse_jdbc_sqlserver_host(&p.url))
                .unwrap_or_else(|| p.url.clone()),
            db_port: parse_jdbc_oracle_port(&p.url)
                .or_else(|| parse_jdbc_sqlserver_port(&p.url))
                .map(|p| p.to_string())
                .unwrap_or_else(|| {
                    if ws_core::model::is_oracle_database_url(&p.url) {
                        "1521".to_string()
                    } else {
                        "1433".to_string()
                    }
                }),
            db_kind: if ws_core::model::is_oracle_database_url(&p.url) {
                "Oracle".to_string()
            } else {
                "SQL Server".to_string()
            },
            db_group: "/".to_string(),
            db_service_name: parse_jdbc_oracle_service(&p.url)
                .map(|(service, _)| service)
                .unwrap_or_else(|| "ORCL".to_string()),
            db_service_type: parse_jdbc_oracle_service(&p.url)
                .map(|(_, is_sid)| {
                    if is_sid {
                        "SID".to_string()
                    } else {
                        "Service Name".to_string()
                    }
                })
                .unwrap_or_else(|| "SID".to_string()),
            runtime: p.runtime,
            runtime_touched: true,
            encoding: p.encoding,
            c2_profile: p.c2_profile.clone(),
            password: p.auth.password.clone(),
            secret_key: p.auth.secret_key.clone(),
            proxy_kind: p.proxy.kind.clone(),
            proxy_host: p.proxy.host.clone(),
            proxy_port: p.proxy.port.to_string(),
            proxy_username: p.proxy.username.clone(),
            proxy_password: p.proxy.password.clone(),
            proxy_error: None,
            headers_text,
            connect_ms: p.timeouts.connect_ms,
            read_ms: p.timeouts.read_ms,
            err_retry_num: p.err_retry_num,
            upload_bytes: p.chunk.upload_bytes,
            download_bytes: p.chunk.download_bytes,
            remark: p.remark.clone(),
            note: p.note.clone(),
            env_text,
            extras: p.extras.clone(),
            saving: false,
            cancelled: false,
            error: None,
            test_started: None,
            test_pending: None,
            test_status: None,
            test_error: None,
        }
    }

    fn from_clone(p: &ShellProfile) -> Self {
        let mut modal = Self::from_existing(p);
        modal.is_edit = false;
        modal.id.clear();
        let base = if !p.remark.trim().is_empty() {
            p.remark.trim()
        } else {
            p.url.trim()
        };
        modal.remark = if base.is_empty() {
            "副本".to_string()
        } else {
            format!("{base} (副本)")
        };
        modal
    }

    fn new_prefilled(pass: String, key: String, c2_profile: String, filename: String) -> Self {
        let mut modal = Self::new_create();
        modal.password = pass;
        modal.secret_key = key;
        if !c2_profile.trim().is_empty() {
            modal.c2_profile = c2_profile;
        }
        let trimmed = filename.trim();
        if !trimmed.is_empty() {
            if let Some(rt) = infer_runtime_from_url(trimmed) {
                modal.runtime = rt;
            }
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                modal.url = trimmed.to_string();
            } else {
                modal.remark = trimmed.to_string();
            }
        }
        modal
    }

    fn tab_has_error(&self, tab: ShellFormTab) -> bool {
        match tab {
            ShellFormTab::Core => {
                self.url_error.is_some() || self.c2_error.is_some() || self.proxy_error.is_some()
            }
            ShellFormTab::Extra => false,
        }
    }

    fn validate(&mut self) -> bool {
        self.url_error = None;
        self.c2_error = None;
        self.proxy_error = None;

        if self.db_mode {
            self.url = self.compose_database_shell_url();
        }
        let u = self.url.trim();
        let is_db_shell = ws_core::model::is_database_shell_url(u);
        if u.is_empty() {
            self.url_error = Some("目标地址不能为空".to_string());
        } else if is_db_shell {
            let is_sqlserver = ws_core::model::is_sqlserver_database_url(u);
            let is_oracle = ws_core::model::is_oracle_database_url(u);
            if !is_sqlserver && !is_oracle {
                self.url_error = Some("仅支持 SQL Server / Oracle 数据库 Shell".to_string());
            } else if self.password.trim().is_empty() || self.secret_key.trim().is_empty() {
                self.url_error = Some("请填写数据库用户名与数据库密码".to_string());
            } else if self
                .db_port
                .trim()
                .parse::<u16>()
                .map(|p| p == 0)
                .unwrap_or(true)
            {
                self.url_error = Some("端口必须是 1-65535".to_string());
            } else if is_oracle
                && !self
                    .db_host
                    .trim()
                    .to_ascii_lowercase()
                    .starts_with("jdbc:")
                && self.db_service_name.trim().is_empty()
            {
                self.url_error = Some("请填写服务名（SID 或 Service Name）".to_string());
            }
        } else if !(u.starts_with("http://") || u.starts_with("https://")) {
            self.url_error = Some("目标地址必须以 http:// 或 https:// 开头".to_string());
        }

        if !is_db_shell && self.c2_profile.trim().is_empty() {
            self.c2_error = Some("请选择流量配置 (C2 Profile)".to_string());
        }

        let proxy_port_num = self.proxy_port.trim().parse::<u16>().unwrap_or(0);
        if self.proxy_kind != "off" && (self.proxy_host.trim().is_empty() || proxy_port_num == 0) {
            self.proxy_error = Some("启用代理时主机与端口均不能为空".to_string());
        }

        self.url_error.is_none() && self.c2_error.is_none() && self.proxy_error.is_none()
    }

    fn first_invalid_tab(&self) -> ShellFormTab {
        if self.url_error.is_some() || self.c2_error.is_some() || self.proxy_error.is_some() {
            ShellFormTab::Core
        } else {
            self.tab
        }
    }

    fn to_shell_profile(&self) -> ShellProfile {
        let headers = self
            .headers_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|line| match line.split_once(':') {
                Some((k, v)) => (k.trim().to_string(), v.trim().to_string()),
                None => (line.to_string(), String::new()),
            })
            .collect();

        let mut env = BTreeMap::new();
        for line in self
            .env_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            if let Some((k, v)) = line.split_once('=') {
                env.insert(k.trim().to_string(), v.trim().to_string());
            }
        }

        let url = if self.db_mode {
            self.compose_database_shell_url()
        } else {
            self.url.trim().to_string()
        };
        let is_sqlserver_db = ws_core::model::is_sqlserver_database_url(&url);
        let is_oracle_db = ws_core::model::is_oracle_database_url(&url);
        let is_db_shell = is_sqlserver_db || is_oracle_db;
        ShellProfile {
            id: self.id.clone(),
            url,
            runtime: if is_sqlserver_db {
                RuntimeKind::NetFramework
            } else if is_oracle_db {
                RuntimeKind::Java
            } else {
                self.runtime
            },
            // 载荷、服务端模式与加密链全部由流量配置 (C2Profile) 决定；这两个字段仅保留历史兼容默认值。
            server_mode: ServerMode::Mini,
            payload: if is_db_shell {
                "dbshell".to_string()
            } else {
                "wsnext".to_string()
            },
            cryption: if is_db_shell {
                "db".to_string()
            } else {
                "xor".to_string()
            },
            encoding: self.encoding,
            auth: ShellAuth {
                password: self.password.clone(),
                secret_key: self.secret_key.clone(),
                runtime_key: String::new(),
            },
            headers,
            req_left: String::new(),
            req_right: String::new(),
            c2_profile: if is_db_shell {
                String::new()
            } else {
                self.c2_profile.trim().to_string()
            },
            proxy: ProxyConfig {
                kind: self.proxy_kind.clone(),
                host: self.proxy_host.trim().to_string(),
                port: self.proxy_port.trim().parse::<u16>().unwrap_or(0),
                username: self.proxy_username.trim().to_string(),
                password: self.proxy_password.clone(),
            },
            timeouts: Timeouts {
                connect_ms: self.connect_ms.max(1000),
                read_ms: self.read_ms.max(1000),
            },
            chunk: ChunkConfig {
                upload_bytes: self.upload_bytes.max(4096),
                download_bytes: self.download_bytes.max(4096),
            },
            err_retry_num: self.err_retry_num.min(3000),
            remark: self.remark.trim().to_string(),
            note: self.note.clone(),
            env,
            extras: self.extras.clone(),
        }
    }
}

fn parse_jdbc_sqlserver_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let prefix = "jdbc:sqlserver://";
    if !trimmed.to_ascii_lowercase().starts_with(prefix) {
        return None;
    }
    let rest = &trimmed[prefix.len()..];
    if rest.contains(';') || rest.contains('\\') {
        return None;
    }
    let host = rest.rsplit_once(':').map(|(h, _)| h).unwrap_or(rest).trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn parse_jdbc_sqlserver_port(url: &str) -> Option<u16> {
    let trimmed = url.trim();
    let prefix = "jdbc:sqlserver://";
    if !trimmed.to_ascii_lowercase().starts_with(prefix) {
        return None;
    }
    let rest = &trimmed[prefix.len()..];
    if rest.contains(';') || rest.contains('\\') {
        return None;
    }
    rest.rsplit_once(':')
        .and_then(|(_, p)| p.trim().parse::<u16>().ok())
}

fn parse_jdbc_oracle_target(url: &str) -> Option<(String, u16, String, bool)> {
    let trimmed = url.trim();
    if !trimmed.to_ascii_lowercase().starts_with("jdbc:oracle:") {
        return None;
    }
    let rest = &trimmed["jdbc:oracle:".len()..];
    let (_, after_driver) = rest.split_once(':')?;
    let mut target = after_driver.trim();
    if target.starts_with('@') {
        target = &target[1..];
    } else {
        let at = target.find('@')?;
        target = &target[at + 1..];
    }
    let target = target.trim();
    if target.starts_with('(') {
        return None;
    }
    if let Some(stripped) = target.strip_prefix("//") {
        let (host_port, service) = stripped.split_once('/')?;
        let (host, port) = match host_port.rsplit_once(':') {
            Some((h, p)) => (h.trim().to_string(), p.trim().parse::<u16>().ok()?),
            None => (host_port.trim().to_string(), 1521),
        };
        return Some((host, port, service.trim().to_string(), false));
    }
    if let Some((host_port, service)) = target.split_once('/') {
        let (host, port) = match host_port.rsplit_once(':') {
            Some((h, p)) => (h.trim().to_string(), p.trim().parse::<u16>().ok()?),
            None => (host_port.trim().to_string(), 1521),
        };
        return Some((host, port, service.trim().to_string(), false));
    }
    let parts: Vec<&str> = target.split(':').collect();
    if parts.len() == 3 {
        let port = parts[1].trim().parse::<u16>().ok()?;
        return Some((
            parts[0].trim().to_string(),
            port,
            parts[2].trim().to_string(),
            true,
        ));
    }
    None
}

fn parse_jdbc_oracle_host(url: &str) -> Option<String> {
    parse_jdbc_oracle_target(url).map(|(host, _, _, _)| host)
}

fn parse_jdbc_oracle_port(url: &str) -> Option<u16> {
    parse_jdbc_oracle_target(url).map(|(_, port, _, _)| port)
}

fn parse_jdbc_oracle_service(url: &str) -> Option<(String, bool)> {
    parse_jdbc_oracle_target(url).map(|(_, _, service, is_sid)| (service, is_sid))
}

fn infer_runtime_from_url(url: &str) -> Option<RuntimeKind> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("jdbc:sqlserver:") {
        return Some(RuntimeKind::NetFramework);
    }
    if lower.starts_with("jdbc:oracle:") {
        return Some(RuntimeKind::Java);
    }
    let without_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let path_part = if let Some(idx) = without_query.find("://") {
        let rest = &without_query[idx + 3..];
        let slash = rest.find('/')?;
        &rest[slash + 1..]
    } else {
        without_query
    };
    let file_name = path_part.rsplit(['/', '\\']).next().unwrap_or("");
    let (_, ext) = file_name.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "jsp" | "jspx" | "do" | "action" => Some(RuntimeKind::Java),
        "php" | "phtml" | "php5" | "php7" => Some(RuntimeKind::Php),
        "aspx" | "ashx" | "asmx" | "cs" => Some(RuntimeKind::Aspx),
        "asp" => Some(RuntimeKind::Asp),
        "js" | "mjs" | "cjs" | "node" => Some(RuntimeKind::NodeJs),
        _ => None,
    }
}

fn shell_runtime_label(rt: RuntimeKind) -> &'static str {
    match rt {
        RuntimeKind::Java => "Java",
        RuntimeKind::NetFramework => ".NET Framework",
        RuntimeKind::NetCore => ".NET Core",
        RuntimeKind::NodeJs => "Node.js",
        RuntimeKind::Php => "PHP",
        RuntimeKind::Asp => "ASP",
        RuntimeKind::Aspx => "ASPX",
    }
}

fn first_missing_colon_header_line(headers_text: &str) -> Option<usize> {
    headers_text
        .lines()
        .enumerate()
        .find(|(_, line)| {
            let trimmed = line.trim();
            !trimmed.is_empty() && !trimmed.contains(':')
        })
        .map(|(idx, _)| idx + 1)
}

fn default_browser_headers_text() -> String {
    ws_core::model::default_browser_headers()
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn apply_default_browser_headers(headers_text: &mut String) {
    let defaults = ws_core::model::default_browser_headers();
    let default_keys: Vec<String> = defaults
        .iter()
        .map(|(k, _)| k.to_ascii_lowercase())
        .collect();
    let mut custom: Vec<String> = headers_text
        .lines()
        .filter(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return false;
            }
            match trimmed.split_once(':') {
                Some((k, _)) => !default_keys
                    .iter()
                    .any(|d| k.trim().eq_ignore_ascii_case(d)),
                None => true,
            }
        })
        .map(str::to_string)
        .collect();
    let mut out: Vec<String> = defaults
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect();
    out.append(&mut custom);
    *headers_text = out.join("\n");
}

fn random_token(len: usize) -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    raw.chars().take(len).collect()
}

struct TestModalState {
    shell_id: String,
    owner: ModalOwner,
    started: Instant,
    latency_ms: Option<u64>,
    result: Option<ShellTestResult>,
    error: Option<String>,
    pending: Option<PendingResult<ShellTestResult>>,
}

struct DeleteConfirmModal {
    shell_id: String,
    owner: ModalOwner,
    label: String,
    url: String,
    deleting: bool,
    error: Option<String>,
}

struct ZipModalState {
    shell_id: String,
    owner: ModalOwner,
    mode: ZipModalMode,
    archive_path: String,
    source_path: String,
    dest_path: String,
    compression_level: u8,
    output: String,
    error: Option<String>,
    pending: Option<PendingResult<Value>>,
}

impl ZipModalState {
    fn new(shell_id: String, mode: ZipModalMode, path: String) -> Self {
        let archive_path = if path.is_empty() {
            "/tmp/archive.zip".to_string()
        } else {
            path.clone()
        };
        Self {
            shell_id,
            owner: ModalOwner::Main,
            mode,
            archive_path,
            source_path: if mode == ZipModalMode::Compress && !path.is_empty() {
                path
            } else {
                "/tmp/source".to_string()
            },
            dest_path: "/tmp/extracted".to_string(),
            compression_level: 6,
            output: String::new(),
            error: None,
            pending: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_launch_args_parses_deep_links() {
        let args = CliLaunchArgs::parse_iter([
            "--open-tool",
            "generator",
            "--open-shell",
            "tomcat-local",
            "--tab",
            "terminal",
            "--theme",
            "light",
            "--drawer",
            "transfers",
            "--logs",
            "--test-shell",
            "--new-shell",
        ]);
        assert_eq!(args.tool, Some(ToolWindowKind::Generator));
        assert_eq!(args.shell.as_deref(), Some("tomcat-local"));
        assert_eq!(args.tab, Some(WorkbenchTab::InteractiveShell));
        assert_eq!(args.theme, Some(ThemeMode::Light));
        assert_eq!(args.drawer, Some(TasksDrawerTab::Transfers));
        assert!(args.open_logs);
        assert!(args.test_shell);
        assert!(args.open_new_shell);
    }

    #[test]
    fn shell_form_modal_parses_and_validates_all_fields() {
        let mut modal = ShellFormModal::new_create();
        modal.url = "bad-url".into();
        assert!(!modal.validate());
        assert!(modal.url_error.is_some());

        modal.url = "http://127.0.0.1:8080/wsnext_test.jsp".into();
        modal.runtime = RuntimeKind::Java;
        // 流量配置为必选；服务端格式/有效载荷/加密器/运行时密钥已移除，统一由 C2Profile 决定
        assert!(!modal.validate());
        assert!(modal.c2_error.is_some());
        modal.c2_profile = "default_json".into();
        modal.password = "pass1".into();
        modal.secret_key = "sec1".into();
        modal.headers_text = "User-Agent: custom
X-Test: 123"
            .into();
        modal.env_text = "FOO=bar
BAZ=qux"
            .into();
        modal.proxy_kind = "socks5".into();
        modal.proxy_host = "127.0.0.1".into();
        modal.proxy_port = "1080".to_string();
        modal.remark = "tomcat-local".into();
        modal.note = "local test note".into();
        assert!(modal.validate());

        let p = modal.to_shell_profile();
        assert_eq!(p.url, "http://127.0.0.1:8080/wsnext_test.jsp");
        assert_eq!(p.c2_profile, "default_json");
        assert_eq!(p.payload, "wsnext");
        assert_eq!(p.cryption, "xor");
        assert_eq!(p.headers.len(), 2);
        assert_eq!(p.headers[0], ("User-Agent".into(), "custom".into()));
        assert_eq!(p.env.get("FOO").map(String::as_str), Some("bar"));
        assert_eq!(p.proxy.kind, "socks5");
        assert_eq!(p.proxy.port, 1080);
        assert_eq!(p.remark, "tomcat-local");
        assert_eq!(p.note, "local test note");
    }

    #[test]
    fn shell_form_modal_supports_sqlserver_database_shell() {
        let mut modal = ShellFormModal::new_database_shell();
        assert!(modal.url.starts_with("jdbc:sqlserver://"));
        modal.url = "jdbc:sqlserver://127.0.0.1:1433;databaseName=master".into();
        modal.password = "sa".into();
        modal.secret_key = "SqlServer@2026".into();
        assert!(modal.validate());
        let p = modal.to_shell_profile();
        assert_eq!(p.runtime, RuntimeKind::NetFramework);
        assert_eq!(p.payload, "dbshell");
        assert_eq!(p.cryption, "db");
        assert!(p.c2_profile.is_empty());
        assert_eq!(p.auth.password, "sa");
        assert_eq!(p.auth.secret_key, "SqlServer@2026");
    }

    #[test]
    fn shell_form_modal_supports_oracle_database_shell() {
        let mut modal = ShellFormModal::new_database_shell();
        modal.db_kind = "Oracle".to_string();
        modal.db_host = "127.0.0.1".to_string();
        modal.db_port = "1521".to_string();
        modal.db_service_name = "XE".to_string();
        modal.db_service_type = "SID".to_string();
        modal.password = "system".to_string();
        modal.secret_key = "Oracle12345".to_string();
        assert!(modal.validate(), "{:?}", modal.url_error);
        let p = modal.to_shell_profile();
        assert_eq!(p.url, "jdbc:oracle:thin:@127.0.0.1:1521:XE");
        assert_eq!(p.runtime, RuntimeKind::Java);
        assert_eq!(p.payload, "dbshell");
        assert_eq!(p.cryption, "db");
        assert!(p.c2_profile.is_empty());

        modal.db_service_type = "Service Name".to_string();
        modal.db_service_name = "XEPDB1".to_string();
        assert!(modal.validate(), "{:?}", modal.url_error);
        let p = modal.to_shell_profile();
        assert_eq!(p.url, "jdbc:oracle:thin:@//127.0.0.1:1521/XEPDB1");
        assert_eq!(p.runtime, RuntimeKind::Java);

        let restored = ShellFormModal::from_existing(&p);
        assert!(restored.db_mode);
        assert_eq!(restored.db_kind, "Oracle");
        assert_eq!(restored.db_host, "127.0.0.1");
        assert_eq!(restored.db_port, "1521");
        assert_eq!(restored.db_service_name, "XEPDB1");
        assert_eq!(restored.db_service_type, "Service Name");

        let mut missing_service = ShellFormModal::new_database_shell();
        missing_service.db_kind = "Oracle".to_string();
        missing_service.db_host = "127.0.0.1".to_string();
        missing_service.db_port = "1521".to_string();
        missing_service.db_service_name.clear();
        missing_service.password = "system".to_string();
        missing_service.secret_key = "Oracle12345".to_string();
        assert!(!missing_service.validate());
    }

    #[test]
    fn headless_desktop_app_starts_directly_in_workspace_without_login_gate() {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let shell = backend
            .save_shell(ShellProfile {
                url: "http://127.0.0.1:8080/wsnext_test.jsp".into(),
                remark: "tomcat-local".into(),
                payload: "wsnext".into(),
                cryption: "xor".into(),
                ..Default::default()
            })
            .wait_blocking()
            .expect("save shell directly without login");

        let ctx = egui::Context::default();
        let mut app = DesktopApp::from_egui_ctx_with_launch(
            &ctx,
            backend,
            CliLaunchArgs {
                shell: Some("tomcat-local".into()),
                tab: Some(WorkbenchTab::CmdExec),
                theme: Some(ThemeMode::Light),
                open_logs: true,
                ..Default::default()
            },
        );
        app.state.shells = vec![shell.clone()];

        let _ = ctx.run(egui::RawInput::default(), |ctx| app.render_ui(ctx));
        assert_eq!(app.state.theme, ThemeMode::Light);
        assert!(app.state.is_target_window_open(&shell.id));
        assert_eq!(app.state.open_target_count(), 1);
        assert_eq!(
            app.state.active_workbench_tabs.get(&shell.id).copied(),
            Some(WorkbenchTab::CmdExec)
        );

        app.state.emit_event(UiEvent::OpenPage(PageKind::Home));
        for kind in ToolWindowKind::ALL {
            app.state.emit_event(UiEvent::OpenTool(*kind));
        }
        app.state.emit_event(UiEvent::OpenTasksDrawer {
            tab: TasksDrawerTab::Transfers,
        });
        app.state.emit_event(UiEvent::OpenShortcutsModal);
        app.state.emit_event(UiEvent::OpenCreateShellModal);
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.render_ui(ctx));
        assert!(app.shortcuts_modal_open);
        assert!(app.shell_form_modal.is_some());
        assert_eq!(app.state.open_tool_windows.len(), ToolWindowKind::ALL.len());

        app.state
            .emit_event(UiEvent::CloseTargetWindow(shell.id.clone()));
        let _ = ctx.run(egui::RawInput::default(), |ctx| app.render_ui(ctx));
        assert!(!app.state.is_target_window_open(&shell.id));
    }

    fn key_raw_input(key: egui::Key, modifiers: egui::Modifiers) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn tool_window_esc_preserves_editor_tools_while_ctrl_w_closes() {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let ctx = egui::Context::default();
        let mut app = DesktopApp::from_egui_ctx(&ctx, backend);
        let base_input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };

        // Non-editor tool windows (About & Tasks) close on bare Esc when no keyboard focus.
        for kind in [ToolWindowKind::About, ToolWindowKind::Tasks] {
            app.state.open_tool(kind);
            let _ = ctx.run(base_input(), |ctx| app.render_ui(ctx));
            assert!(
                app.state.is_tool_window_open(kind),
                "{kind:?} should be open before Esc"
            );

            let _ = ctx.run(
                key_raw_input(egui::Key::Escape, egui::Modifiers::NONE),
                |ctx| app.render_ui(ctx),
            );
            assert!(
                !app.state.is_tool_window_open(kind),
                "{kind:?} should close on bare Esc"
            );
        }

        // Editor tool windows stay open on bare Esc and close on Ctrl+W.
        for kind in [
            ToolWindowKind::Generator,
            ToolWindowKind::Profiles,
            ToolWindowKind::Settings,
            ToolWindowKind::Mcp,
            ToolWindowKind::AuditTasks,
        ] {
            app.state.open_tool(kind);
            let _ = ctx.run(base_input(), |ctx| app.render_ui(ctx));
            assert!(
                app.state.is_tool_window_open(kind),
                "{kind:?} should be open before Esc"
            );

            let _ = ctx.run(
                key_raw_input(egui::Key::Escape, egui::Modifiers::NONE),
                |ctx| app.render_ui(ctx),
            );
            assert!(
                app.state.is_tool_window_open(kind),
                "{kind:?} must stay open on bare Esc"
            );

            let _ = ctx.run(key_raw_input(egui::Key::W, egui::Modifiers::CTRL), |ctx| {
                app.render_ui(ctx)
            });
            assert!(
                !app.state.is_tool_window_open(kind),
                "{kind:?} should close on Ctrl+W"
            );
        }
    }

    #[test]
    fn shell_form_modal_clone_and_url_runtime_inference_and_3_tabs_headless() {
        // 1. URL runtime inference
        assert_eq!(
            infer_runtime_from_url("http://127.0.0.1:8080/app/shell.jsp?x=1#top"),
            Some(RuntimeKind::Java)
        );
        assert_eq!(
            infer_runtime_from_url("https://host/api.jspx"),
            Some(RuntimeKind::Java)
        );
        assert_eq!(
            infer_runtime_from_url("https://host/login.do"),
            Some(RuntimeKind::Java)
        );
        assert_eq!(
            infer_runtime_from_url("https://host/index.action"),
            Some(RuntimeKind::Java)
        );
        assert_eq!(
            infer_runtime_from_url("http://host/shell.php"),
            Some(RuntimeKind::Php)
        );
        assert_eq!(
            infer_runtime_from_url("http://host/upload.phtml"),
            Some(RuntimeKind::Php)
        );
        assert_eq!(
            infer_runtime_from_url("http://host/handler.aspx"),
            Some(RuntimeKind::Aspx)
        );
        assert_eq!(
            infer_runtime_from_url("http://host/api.ashx"),
            Some(RuntimeKind::Aspx)
        );
        assert_eq!(
            infer_runtime_from_url("http://host/service.asmx"),
            Some(RuntimeKind::Aspx)
        );
        assert_eq!(
            infer_runtime_from_url("http://host/shell.cs"),
            Some(RuntimeKind::Aspx)
        );
        assert_eq!(
            infer_runtime_from_url("http://host/legacy.asp"),
            Some(RuntimeKind::Asp)
        );
        assert_eq!(infer_runtime_from_url("http://127.0.0.1:8080"), None);

        // 2. from_clone & new_prefilled
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let full = ShellProfile {
            url: "http://127.0.0.1:8080/demo.jsp".into(),
            runtime: RuntimeKind::Java,
            c2_profile: "default_json".into(),
            remark: "prod-tomcat".into(),
            auth: ShellAuth {
                password: "p@ss".into(),
                secret_key: "sec-0123456789ab".into(),
                runtime_key: String::new(),
            },
            ..Default::default()
        };
        let saved = backend
            .save_shell(full.clone())
            .wait_blocking()
            .expect("save shell");

        let cloned = ShellFormModal::from_clone(&full);
        assert!(!cloned.is_edit);
        assert!(cloned.id.is_empty());
        assert_eq!(cloned.remark, "prod-tomcat (副本)");
        assert_eq!(cloned.url, saved.url);
        assert_eq!(cloned.runtime, RuntimeKind::Java);
        // Clone/edit forms show the real secrets (no blank + hidden placeholder).
        assert_eq!(cloned.password, "p@ss");
        assert_eq!(cloned.secret_key, "sec-0123456789ab");

        let mut no_remark = full.clone();
        no_remark.remark.clear();
        let cloned_no_remark = ShellFormModal::from_clone(&no_remark);
        assert_eq!(
            cloned_no_remark.remark,
            "http://127.0.0.1:8080/demo.jsp (副本)"
        );

        let prefilled = ShellFormModal::new_prefilled(
            "p@ss".into(),
            "k3y".into(),
            "default_json".into(),
            "server.php".into(),
        );
        assert_eq!(prefilled.password, "p@ss");
        assert_eq!(prefilled.secret_key, "k3y");
        assert_eq!(prefilled.c2_profile, "default_json");
        assert_eq!(prefilled.runtime, RuntimeKind::Php);
        assert!(!prefilled.runtime_touched);

        // 3. Headless render of both tabs in Dark & Light at 560x500 with zero horizontal overflow
        let c2_profiles = vec!["default_json".to_string(), "stealth_form".to_string()];
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let ctx = egui::Context::default();
            apply_theme(&ctx, mode);
            let palette = crate::ui::theme::palette(mode);
            let mut modal = ShellFormModal::from_clone(&full);
            modal.proxy_kind = "socks5".to_string();
            modal.proxy_host = "127.0.0.1".to_string();
            modal.proxy_port = "1080".to_string();
            modal.headers_text = "User-Agent: custom\nInvalidHeaderLine".to_string();

            for tab in [ShellFormTab::Core, ShellFormTab::Extra] {
                modal.tab = tab;
                let mut max_right = 0.0_f32;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(560.0, 500.0),
                    )),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    let mut submit_save = false;
                    let mut submit_test = false;
                    let mut actions = ShellFormTabActions::default();
                    egui::TopBottomPanel::bottom("test_sf_footer")
                        .frame(
                            egui::Frame::NONE
                                .fill(palette.bg_elevated)
                                .inner_margin(egui::Margin::symmetric(14, 8)),
                        )
                        .show(ctx, |ui| {
                            DesktopApp::render_shell_form_footer(
                                ui,
                                &palette,
                                &mut modal,
                                &mut submit_save,
                                &mut submit_test,
                                false,
                            );
                            max_right = max_right.max(ui.min_rect().right());
                        });
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::NONE
                                .fill(palette.bg_surface)
                                .inner_margin(egui::Margin::symmetric(14, 10)),
                        )
                        .show(ctx, |ui| {
                            let body_h = ui.available_height().max(240.0);
                            DesktopApp::render_shell_form_tabs(
                                ui,
                                &palette,
                                &c2_profiles,
                                &mut modal,
                                &mut actions,
                                body_h,
                            );
                            max_right = max_right.max(ui.min_rect().right());
                        });
                });
                assert!(
                    max_right <= 560.0 + 1.0,
                    "ShellFormModal {tab:?} in {mode:?} overflowed horizontally: {max_right} > 560.0"
                );
            }
        }
    }
}
