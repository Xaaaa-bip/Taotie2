//! Main `eframe::App` multi-window desktop host (`Window 1 MainActivity` + `Window 2+ ShellManage` + standalone tool OS windows).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;

use crate::backend::{
    BackendHandle, ChunkConfig, PendingResult, ProxyConfig, PublicShellProfile, RuntimeKind,
    ServerMode, ShellAuth, ShellProfile, ShellTestResult, TextEncoding, Timeouts,
};
use crate::ui::components::{
    code_block, copy_to_clipboard, danger_button, elevated_frame, error_banner, hline,
    primary_button, secondary_button, status_badge, underline_tab, vline, BadgeTone,
};
use crate::ui::fonts::configure_fonts;
use crate::ui::state::{
    DesktopAppState, LogLevel, ModalOwner, PageKind, TargetConnState, TasksDrawerTab, ToastLevel,
    ToolWindowKind, UiEvent, WorkbenchTab, ZipModalMode,
};
use crate::ui::theme::{apply_theme, ThemeMode};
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

pub struct DesktopApp {
    pub state: DesktopAppState,
    cli_theme_override: bool,
    pending_cli_shell: Option<(String, Option<WorkbenchTab>, bool)>,
    window_icon: Option<Arc<egui::IconData>>,
    viewport_positions: HashMap<egui::ViewportId, egui::Pos2>,

    shell_form_modal: Option<ShellFormModal>,
    shell_form_focus_requested: bool,
    shell_form_cascade: usize,
    test_modal: Option<TestModalState>,
    delete_modal: Option<DeleteConfirmModal>,
    zip_modal: Option<ZipModalState>,
    shortcuts_modal_open: bool,
    shortcuts_modal_owner: ModalOwner,

    pending_save_shell: Option<PendingResult<PublicShellProfile>>,
    pending_delete_shell: Option<(String, PendingResult<()>)>,
    pending_inline_tests: Vec<(String, Instant, PendingResult<ShellTestResult>)>,
    pending_close_shell: Option<(String, PendingResult<bool>)>,
    pending_theme_save: Option<PendingResult<()>>,
    pending_imports: Vec<PendingResult<PublicShellProfile>>,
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
            shell_form_modal,
            shell_form_focus_requested,
            shell_form_cascade: 0,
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

    fn cascade_position_for(
        &mut self,
        root_ctx: &egui::Context,
        vp_id: egui::ViewportId,
        cascade_index: usize,
    ) -> egui::Pos2 {
        if let Some(pos) = self.viewport_positions.get(&vp_id).copied() {
            return pos;
        }
        let base = root_ctx
            .input(|i| i.viewport().outer_rect)
            .map(|r| r.min)
            .unwrap_or(egui::pos2(96.0, 56.0));
        let step = (cascade_index % 6) as f32;
        let pos = egui::pos2(base.x + 48.0 + step * 32.0, base.y + 36.0 + step * 28.0);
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
                self.state.emit_event(UiEvent::TestShell(shell.id));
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

        if let Some((deleted_id, mut rx)) = self.pending_delete_shell.take() {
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
                    self.state.toast_warning("目标已删除");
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
                    self.state.toast_error(msg);
                }
                None => {
                    self.pending_delete_shell = Some((deleted_id, rx));
                }
            }
        }

        let mut still_running = Vec::new();
        for (shell_id, started, mut rx) in self.pending_inline_tests.drain(..) {
            match rx.try_recv() {
                Some(Ok(res)) => {
                    let elapsed = res.latency_ms.max(started.elapsed().as_millis() as u64);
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
                        self.state
                            .mark_shell_online(&shell_id, Some(res.info), Some(elapsed));
                        self.state
                            .toast_success(format!("连接成功 ({elapsed} ms): {summary}"));
                        self.state.push_log(
                            LogLevel::Info,
                            format!("目标 {shell_id} 连通正常 ({elapsed} ms): {summary}"),
                        );
                    } else {
                        self.state.mark_shell_offline(&shell_id, "端点未建立会话");
                        self.state.toast_warning("目标未建立连通");
                    }
                }
                Some(Err(e)) => {
                    let elapsed = started.elapsed().as_millis() as u64;
                    let msg = e.to_string();
                    self.state.mark_shell_offline(&shell_id, msg.clone());
                    self.state.record_op("连接失败", elapsed);
                    self.state.toast_error(format!("连接测试失败: {msg}"));
                    self.state
                        .push_log(LogLevel::Error, format!("测试目标 {shell_id} 失败: {msg}"));
                }
                None => {
                    still_running.push((shell_id, started, rx));
                }
            }
        }
        self.pending_inline_tests = still_running;

        if let Some((shell_id, mut rx)) = self.pending_close_shell.take() {
            match rx.try_recv() {
                Some(Ok(closed)) => {
                    self.state
                        .shell_states
                        .insert(shell_id.clone(), TargetConnState::Unknown);
                    self.state.toast_info(if closed {
                        "已关闭远端会话"
                    } else {
                        "该目标当前无活跃会话"
                    });
                    self.state.pending_health = Some(self.state.backend.health());
                }
                Some(Err(e)) => {
                    self.state.toast_error(format!("关闭会话失败: {e}"));
                }
                None => {
                    self.pending_close_shell = Some((shell_id, rx));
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
                UiEvent::FocusMainWindow => {
                    self.state.main_focus_requested = true;
                    ctx.request_repaint();
                }
                UiEvent::OpenCreateShellModal => {
                    if self.state.pending_c2_profiles.is_none() {
                        self.state.pending_c2_profiles =
                            Some(self.state.backend.list_c2_profiles());
                    }
                    self.shell_form_modal = Some(ShellFormModal::new_create());
                    self.shell_form_focus_requested = true;
                    self.shell_form_cascade = self.shell_form_cascade.wrapping_add(1);
                    ctx.request_repaint();
                }
                UiEvent::OpenEditShellModal(id) => {
                    if self.state.pending_c2_profiles.is_none() {
                        self.state.pending_c2_profiles =
                            Some(self.state.backend.list_c2_profiles());
                    }
                    if let Some(profile) = self.state.find_shell(&id).cloned() {
                        self.shell_form_modal = Some(ShellFormModal::from_existing(&profile));
                        self.shell_form_focus_requested = true;
                        self.shell_form_cascade = self.shell_form_cascade.wrapping_add(1);
                        ctx.request_repaint();
                    } else {
                        self.state.toast_warning("未找到目标配置");
                    }
                }
                UiEvent::TestShell(id) => {
                    self.state
                        .shell_states
                        .insert(id.clone(), TargetConnState::Testing);
                    let rx = self.state.backend.test_shell(&id);
                    self.pending_inline_tests.push((id, Instant::now(), rx));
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
                    if ids.is_empty() {
                        self.state.toast_warning("当前没有可测试的目标");
                    } else {
                        let count = ids.len();
                        for id in ids {
                            self.state
                                .shell_states
                                .insert(id.clone(), TargetConnState::Testing);
                            let rx = self.state.backend.test_shell(&id);
                            self.pending_inline_tests.push((id, Instant::now(), rx));
                        }
                        self.state
                            .toast_info(format!("已发起 {count} 个目标连通性批量测试"));
                    }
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
                    self.pending_close_shell = Some((id, rx));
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
                    self.state.pending_c2_profiles = Some(self.state.backend.list_c2_profiles());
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

    fn export_shells_json(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("ws-next-targets.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        match serde_json::to_string_pretty(&self.state.shells) {
            Ok(json) => match std::fs::write(&path, json) {
                Ok(()) => {
                    self.state.toast_success(format!(
                        "已导出 {} 个目标配置到 {}",
                        self.state.shells.len(),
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

    fn is_terminal_focused(ctx: &egui::Context, active_tab: WorkbenchTab) -> bool {
        ctx.wants_keyboard_input() && active_tab == WorkbenchTab::InteractiveShell
    }

    fn handle_main_shortcuts(&mut self, ctx: &egui::Context) {
        let modal_open = self.is_owner_modal_open(&ModalOwner::Main);
        let text_focused = ctx.wants_keyboard_input();

        let (new_target, edit_selected, toggle_tasks, toggle_log, focus_search, refresh_all, esc) =
            ctx.input(|i| {
                (
                    i.modifiers.ctrl && i.key_pressed(egui::Key::N),
                    !text_focused && i.key_pressed(egui::Key::F2),
                    i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::T),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::L),
                    i.modifiers.ctrl && i.key_pressed(egui::Key::F),
                    i.key_pressed(egui::Key::F5),
                    i.key_pressed(egui::Key::Escape),
                )
            });

        if esc {
            if self.shortcuts_modal_open && self.shortcuts_modal_owner == ModalOwner::Main {
                self.shortcuts_modal_open = false;
            } else if self
                .delete_modal
                .as_ref()
                .is_some_and(|m| m.owner == ModalOwner::Main)
            {
                self.delete_modal = None;
            } else if self
                .test_modal
                .as_ref()
                .is_some_and(|m| m.owner == ModalOwner::Main)
            {
                self.test_modal = None;
            } else if self
                .zip_modal
                .as_ref()
                .is_some_and(|m| m.owner == ModalOwner::Main)
            {
                self.zip_modal = None;
            }
            return;
        }

        if modal_open {
            return;
        }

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
            self.state.log_panel_open = !self.state.log_panel_open;
        }
        if focus_search {
            self.state.focus_search_requested = true;
        }
        if refresh_all {
            self.state.emit_event(UiEvent::RefreshShells);
            self.state.emit_event(UiEvent::RefreshTasks);
            self.state.emit_event(UiEvent::RefreshHealth);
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
            216.0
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
            let pos = self.cascade_position_for(root_ctx, vp_id, win_entry.cascade_index);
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

                let modal_open = self.is_owner_modal_open(&owner);
                let terminal_focused = Self::is_terminal_focused(vp_ctx, active_tab);
                let (esc, close_win, refresh) = vp_ctx.input(|i| {
                    (
                        i.key_pressed(egui::Key::Escape),
                        i.modifiers.ctrl && i.key_pressed(egui::Key::W),
                        i.key_pressed(egui::Key::F5),
                    )
                });
                if esc {
                    if self.shortcuts_modal_open && self.shortcuts_modal_owner == owner {
                        self.shortcuts_modal_open = false;
                    } else if self.delete_modal.as_ref().is_some_and(|m| m.owner == owner) {
                        self.delete_modal = None;
                    } else if self.test_modal.as_ref().is_some_and(|m| m.owner == owner) {
                        self.test_modal = None;
                    } else if self.zip_modal.as_ref().is_some_and(|m| m.owner == owner) {
                        self.zip_modal = None;
                    }
                } else if !modal_open {
                    if vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::B)) {
                        self.state.target_nav_collapsed = !self.state.target_nav_collapsed;
                    }
                    let switched_core = vp_ctx.input_mut(|i| {
                        [
                            egui::Key::Num1,
                            egui::Key::Num2,
                            egui::Key::Num3,
                            egui::Key::Num4,
                            egui::Key::Num5,
                            egui::Key::Num6,
                        ]
                        .into_iter()
                        .enumerate()
                        .find_map(|(idx, key)| {
                            i.consume_key(egui::Modifiers::CTRL, key).then_some(idx)
                        })
                    });
                    if let Some(core_idx) = switched_core {
                        if let Some(&tab) = WorkbenchTab::CORE_SIX.get(core_idx) {
                            active_tab = tab;
                        }
                    }

                    let (prev_tab, next_tab) = vp_ctx.input_mut(|i| {
                        let back = i.consume_key(
                            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
                            egui::Key::Tab,
                        );
                        let fwd = !back && i.consume_key(egui::Modifiers::CTRL, egui::Key::Tab);
                        (back, fwd)
                    });
                    if prev_tab || next_tab {
                        let list = &WorkbenchTab::RAIL_ORDER;
                        let cur = list.iter().position(|t| *t == active_tab).unwrap_or(0);
                        let next_idx = if prev_tab {
                            (cur + list.len() - 1) % list.len()
                        } else {
                            (cur + 1) % list.len()
                        };
                        active_tab = list[next_idx];
                    }
                    if close_win && !terminal_focused {
                        closed = true;
                    }
                    if refresh {
                        self.state.emit_event(UiEvent::RefreshShells);
                        crate::ui::workbench::common::request_tab_refresh(
                            &mut self.state,
                            &shell_id,
                            active_tab,
                        );
                    }
                }

                if closed {
                    self.state.current_viewport_owner = prev_owner;
                    return;
                }

                match vp_class {
                    egui::ViewportClass::Embedded => {
                        egui::Window::new(&win_entry.title)
                            .id(egui::Id::new(("embedded_target_win", &shell_id)))
                            .default_size([960.0, 640.0])
                            .show(vp_ctx, |ui| {
                                crate::ui::workbench::render(
                                    ui,
                                    &shell_id,
                                    &mut active_tab,
                                    &mut self.state,
                                );
                            });
                    }
                    _ => {
                        if active_tab != WorkbenchTab::FileManager {
                            Self::render_target_status_strip(
                                vp_ctx,
                                &self.state,
                                &shell_id,
                                active_tab,
                            );
                        }

                        egui::CentralPanel::default()
                            .frame(
                                egui::Frame::NONE
                                    .fill(palette.bg_base)
                                    .inner_margin(egui::Margin::same(0)),
                            )
                            .show(vp_ctx, |ui| {
                                crate::ui::workbench::render(
                                    ui,
                                    &shell_id,
                                    &mut active_tab,
                                    &mut self.state,
                                );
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
        let status_muted = egui::Color32::from_rgb(0x94, 0xa3, 0xb8);
        egui::TopBottomPanel::bottom(egui::Id::new(("target_status_strip", shell_id)))
            .exact_height(22.0)
            .frame(
                egui::Frame::NONE
                    .fill(palette.status_bg)
                    .inner_margin(egui::Margin::symmetric(10, 2)),
            )
            .show(ctx, |ui| {
                let top_rect = ui.max_rect().expand2(egui::vec2(10.0, 2.0));
                ui.painter().line_segment(
                    [top_rect.left_top(), top_rect.right_top()],
                    egui::Stroke::new(1.0_f32, palette.border_strong),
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
                                egui::Color32::from_rgb(0x4a, 0xde, 0x80),
                            ),
                            TargetConnState::Testing => (
                                "状态: 检测中...".to_string(),
                                egui::Color32::from_rgb(0xfb, 0xbf, 0x24),
                            ),
                            TargetConnState::Offline { .. } => (
                                "状态: 离线".to_string(),
                                egui::Color32::from_rgb(0xf8, 0x71, 0x71),
                            ),
                            TargetConnState::Unknown => ("状态: 未检测".to_string(), status_muted),
                        };
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 3.2, status_color);
                        ui.label(
                            egui::RichText::new(format!("目标: {display_name}"))
                                .size(11.0)
                                .color(palette.status_fg),
                        );
                        vline(ui, &palette);

                        ui.label(
                            egui::RichText::new(status_text)
                                .size(11.0)
                                .color(status_color),
                        );
                        vline(ui, &palette);

                        let group_label = WorkbenchTab::RAIL_GROUPS
                            .iter()
                            .find(|(_, _, tabs)| tabs.contains(&active_tab))
                            .map(|(name, _, _)| *name)
                            .unwrap_or_else(|| active_tab.domain().label());
                        let tab_desc = format!("{group_label} · {}", active_tab.label());
                        ui.label(
                            egui::RichText::new(format!("模块: {tab_desc}"))
                                .size(11.0)
                                .color(palette.status_fg),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let (Some(label), Some(ms)) =
                                (&state.last_op_label, state.last_op_duration_ms)
                            {
                                ui.label(
                                    egui::RichText::new(format!("耗时: {label} {ms} ms"))
                                        .size(11.0)
                                        .color(status_muted),
                                );
                            } else {
                                ui.label(
                                    egui::RichText::new("就绪").size(11.0).color(status_muted),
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
            let Some(win_entry) = self.state.open_tool_windows.get(&kind).cloned() else {
                continue;
            };
            let vp_id = egui::ViewportId::from_hash_of(("tool_window", kind));
            let pos = self.cascade_position_for(root_ctx, vp_id, win_entry.cascade_index);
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

                let modal_open = self.is_owner_modal_open(&owner);
                let esc = vp_ctx.input(|i| i.key_pressed(egui::Key::Escape));
                if esc {
                    if self.shortcuts_modal_open && self.shortcuts_modal_owner == owner {
                        self.shortcuts_modal_open = false;
                    } else if !modal_open {
                        closed = true;
                    }
                }
                if closed {
                    self.state.current_viewport_owner = prev_owner;
                    return;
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
                                    .inner_margin(egui::Margin::same(10)),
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
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render_ui(ctx);
    }
}

fn render_toasts_for_owner(
    ctx: &egui::Context,
    state: &mut DesktopAppState,
    owner: &ModalOwner,
    bottom_offset: f32,
) {
    let matching: Vec<_> = state
        .toasts
        .iter()
        .filter(|t| &t.owner == owner)
        .cloned()
        .collect();
    if matching.is_empty() {
        return;
    }
    let palette = state.palette();
    let mut dismiss_id: Option<u64> = None;
    let mut copy_msg: Option<String> = None;

    egui::Area::new(egui::Id::new(("desktop_toast_overlay", owner_salt(owner))))
        .anchor(
            egui::Align2::RIGHT_BOTTOM,
            egui::vec2(-12.0, -bottom_offset),
        )
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            for toast in &matching {
                let (accent, tag) = match toast.level {
                    ToastLevel::Info => (BadgeTone::Info.colors(&palette).1, "[信息]"),
                    ToastLevel::Success => (BadgeTone::Success.colors(&palette).1, "[完成]"),
                    ToastLevel::Warning => (BadgeTone::Warning.colors(&palette).1, "[提示]"),
                    ToastLevel::Error => (BadgeTone::Danger.colors(&palette).1, "[错误]"),
                };
                egui::Frame::NONE
                    .fill(palette.bg_surface)
                    .stroke(egui::Stroke::new(1.0_f32, accent))
                    .corner_radius(egui::CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(316.0, 0.0),
                                egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(tag).size(11.5).strong().color(accent),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&toast.message)
                                                .size(12.5)
                                                .color(palette.text_primary),
                                        )
                                        .wrap(),
                                    );
                                },
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                                if ui.small_button("×").on_hover_text("关闭提示").clicked() {
                                    dismiss_id = Some(toast.id);
                                }
                                if ui
                                    .small_button("复制")
                                    .on_hover_text("复制提示内容")
                                    .clicked()
                                {
                                    copy_msg = Some(toast.message.clone());
                                }
                            });
                        });
                    });
                ui.add_space(4.0);
            }
        });

    if let Some(text) = copy_msg {
        copy_to_clipboard(ctx, &text);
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
        let shade = if self.state.theme.is_dark() {
            egui::Color32::from_rgba_unmultiplied(0, 0, 0, 130)
        } else {
            egui::Color32::from_rgba_unmultiplied(15, 23, 42, 70)
        };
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
        if self.is_owner_modal_open(owner) {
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
        let vp_id = egui::ViewportId::from_hash_of("shell_form_window");
        let title = if modal.is_edit {
            "ws-next — 编辑目标"
        } else {
            "ws-next — 新建目标"
        };
        let pos = self.cascade_position_for(root_ctx, vp_id, self.shell_form_cascade);
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([520.0, 610.0])
            .with_min_inner_size([480.0, 520.0])
            .with_resizable(true)
            .with_position(pos);
        if let Some(icon) = &self.window_icon {
            builder = builder.with_icon(icon.clone());
        }

        let mut keep_open = true;
        let mut submit_save = false;
        let mut submit_test = false;
        let mut enter_in_singleline = false;

        root_ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, vp_class| {
            let palette = self.state.palette();
            if vp_ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape))
            {
                keep_open = false;
                return;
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
                    egui::Window::new(title)
                        .id(egui::Id::new("embedded_shell_form_modal"))
                        .collapsible(false)
                        .resizable(true)
                        .default_size([520.0, 610.0])
                        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                        .frame(
                            egui::Frame::window(&vp_ctx.style())
                                .fill(palette.bg_surface)
                                .stroke(egui::Stroke::new(1.0_f32, palette.border_strong))
                                .shadow(modal_shadow),
                        )
                        .open(&mut win_open)
                        .show(vp_ctx, |ui| {
                            Self::render_shell_form_tabs(
                                ui,
                                &palette,
                                &self.state.c2_profiles,
                                &mut modal,
                                &mut enter_in_singleline,
                                470.0,
                            );
                            hline(ui, &palette);
                            Self::render_shell_form_footer(
                                ui,
                                &palette,
                                &mut modal,
                                &mut submit_save,
                                &mut submit_test,
                                enter_in_singleline,
                            );
                        });
                    if !win_open {
                        keep_open = false;
                    }
                }
                _ => {
                    egui::TopBottomPanel::bottom("shell_form_footer")
                        .frame(
                            egui::Frame::NONE
                                .fill(palette.bg_elevated)
                                .inner_margin(egui::Margin::symmetric(14, 9)),
                        )
                        .show(vp_ctx, |ui| {
                            let top_rect = ui.max_rect().expand2(egui::vec2(14.0, 9.0));
                            ui.painter().line_segment(
                                [top_rect.left_top(), top_rect.right_top()],
                                egui::Stroke::new(1.0_f32, palette.border),
                            );
                            Self::render_shell_form_footer(
                                ui,
                                &palette,
                                &mut modal,
                                &mut submit_save,
                                &mut submit_test,
                                enter_in_singleline,
                            );
                        });

                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::NONE
                                .fill(palette.bg_surface)
                                .inner_margin(egui::Margin::symmetric(14, 10)),
                        )
                        .show(vp_ctx, |ui| {
                            let body_h = ui.available_height().max(250.0);
                            Self::render_shell_form_tabs(
                                ui,
                                &palette,
                                &self.state.c2_profiles,
                                &mut modal,
                                &mut enter_in_singleline,
                                body_h,
                            );
                        });
                }
            }
        });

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
            root_ctx.request_repaint();
        }
    }

    fn render_shell_form_tabs(
        ui: &mut egui::Ui,
        palette: &crate::ui::theme::Palette,
        c2_profiles: &[String],
        modal: &mut ShellFormModal,
        enter_in_singleline: &mut bool,
        body_h: f32,
    ) {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (tab, label) in [
                    (ShellFormTab::Basic, "基础配置"),
                    (ShellFormTab::Request, "请求配置"),
                    (ShellFormTab::Other, "其他配置"),
                ] {
                    if underline_tab(ui, palette, label, modal.tab == tab).clicked() {
                        modal.tab = tab;
                    }
                }
            },
        );
        hline(ui, palette);
        ui.add_space(6.0);

        if let Some(err) = &modal.error {
            if error_banner(ui, palette, err) {
                modal.error = None;
            }
            ui.add_space(6.0);
        }

        let content_w = ui.available_width().max(440.0);
        let half_w = ((content_w - 14.0) * 0.5).floor();
        let scroll_h = ui.available_height().min(body_h).max(240.0);

        let field_label = |ui: &mut egui::Ui, text: &str| {
            ui.label(
                egui::RichText::new(text)
                    .size(12.0)
                    .color(palette.text_muted),
            );
        };

        egui::ScrollArea::vertical()
            .id_salt("shell_form_modal_scroll")
            .min_scrolled_height(scroll_h)
            .max_height(scroll_h)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                match modal.tab {
                    ShellFormTab::Basic => {
                        field_label(ui, "目标地址 *");
                        let url_edit = ui.add_sized(
                            egui::vec2(content_w, 26.0),
                            egui::TextEdit::singleline(&mut modal.url)
                                .hint_text("http://host:port/shell.jsp"),
                        );
                        if url_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            *enter_in_singleline = true;
                        }
                        if let Some(u_err) = &modal.url_error {
                            ui.label(
                                egui::RichText::new(u_err)
                                    .size(11.0)
                                    .color(BadgeTone::Danger.colors(palette).1),
                            );
                        }
                        ui.add_space(4.0);

                        field_label(ui, "流量配置 (C2 Profile) *");
                        let selected_label = if modal.c2_profile.is_empty() {
                            "请选择流量配置".to_string()
                        } else {
                            modal.c2_profile.clone()
                        };
                        egui::ComboBox::from_id_salt("sf_c2_profile")
                            .selected_text(selected_label)
                            .width(content_w)
                            .show_ui(ui, |ui| {
                                for name in c2_profiles {
                                    ui.selectable_value(&mut modal.c2_profile, name.clone(), name);
                                }
                            });
                        if let Some(c_err) = &modal.c2_error {
                            ui.label(
                                egui::RichText::new(c_err)
                                    .size(11.0)
                                    .color(BadgeTone::Danger.colors(palette).1),
                            );
                        }
                        ui.add_space(4.0);

                        field_label(ui, "错误重试（负载均衡重连尝试次数）");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut modal.err_retry_num)
                                    .range(0..=3000)
                                    .speed(1)
                                    .suffix(" 次"),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "总尝试次数：1=不重试；0=跟随流量配置 coreConfig（默认 5）",
                                )
                                .size(11.0)
                                .color(palette.text_muted),
                            );
                        });
                        ui.add_space(4.0);

                        // Row 2: 运行时 | 字符编码 (载荷/服务端模式/加密链统一由流量配置决定)
                        ui.allocate_ui_with_layout(
                            egui::vec2(content_w, 48.0),
                            egui::Layout::left_to_right(egui::Align::TOP),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 14.0;
                                ui.allocate_ui_with_layout(
                                    egui::vec2(half_w, 48.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        field_label(ui, "运行时");
                                        egui::ComboBox::from_id_salt("sf_runtime")
                                            .selected_text(modal.runtime.as_str())
                                            .width(half_w)
                                            .show_ui(ui, |ui| {
                                                for rt in [
                                                    RuntimeKind::Java,
                                                    RuntimeKind::NetFramework,
                                                    RuntimeKind::NetCore,
                                                    RuntimeKind::NodeJs,
                                                    RuntimeKind::Php,
                                                    RuntimeKind::Asp,
                                                    RuntimeKind::Aspx,
                                                ] {
                                                    ui.selectable_value(
                                                        &mut modal.runtime,
                                                        rt,
                                                        rt.as_str(),
                                                    );
                                                }
                                            });
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(half_w, 48.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        field_label(ui, "字符编码");
                                        egui::ComboBox::from_id_salt("sf_encoding")
                                            .selected_text(modal.encoding.as_str())
                                            .width(half_w)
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
                            },
                        );

                        // Row 4: 连接密码 | 通信密钥
                        ui.allocate_ui_with_layout(
                            egui::vec2(content_w, 48.0),
                            egui::Layout::left_to_right(egui::Align::TOP),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 14.0;
                                ui.allocate_ui_with_layout(
                                    egui::vec2(half_w, 48.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        field_label(ui, "连接密码");
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(half_w, 26.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                if ui
                                                    .add_sized(
                                                        egui::vec2(48.0, 26.0),
                                                        egui::Button::new("随机"),
                                                    )
                                                    .clicked()
                                                {
                                                    modal.password = random_token(12);
                                                }
                                                let pw_edit = ui.add_sized(
                                                    egui::vec2(ui.available_width(), 26.0),
                                                    egui::TextEdit::singleline(&mut modal.password)
                                                        .password(!modal.show_secrets)
                                                        .hint_text(if modal.has_password {
                                                            "已存储，留空保持"
                                                        } else {
                                                            "连接鉴权密码"
                                                        }),
                                                );
                                                if pw_edit.lost_focus()
                                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                                {
                                                    *enter_in_singleline = true;
                                                }
                                            },
                                        );
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(half_w, 48.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        field_label(ui, "通信密钥");
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(half_w, 26.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                if ui
                                                    .add_sized(
                                                        egui::vec2(48.0, 26.0),
                                                        egui::Button::new("随机"),
                                                    )
                                                    .clicked()
                                                {
                                                    modal.secret_key = random_token(16);
                                                }
                                                let sk_edit = ui.add_sized(
                                                    egui::vec2(ui.available_width(), 26.0),
                                                    egui::TextEdit::singleline(
                                                        &mut modal.secret_key,
                                                    )
                                                    .password(!modal.show_secrets)
                                                    .hint_text(if modal.has_secret_key {
                                                        "已存储，留空保持"
                                                    } else {
                                                        "16 字符密钥"
                                                    }),
                                                );
                                                if sk_edit.lost_focus()
                                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                                {
                                                    *enter_in_singleline = true;
                                                }
                                            },
                                        );
                                    },
                                );
                            },
                        );

                        ui.checkbox(&mut modal.show_secrets, "显示密钥明文");

                        field_label(ui, "备注名称");
                        let r_edit = ui.add_sized(
                            egui::vec2(content_w, 26.0),
                            egui::TextEdit::singleline(&mut modal.remark).hint_text("输入目标备注"),
                        );
                        if r_edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            *enter_in_singleline = true;
                        }
                    }
                    ShellFormTab::Request => {
                        let profile_label = if modal.c2_profile.is_empty() {
                            "未选择（请在基础配置中选择流量配置）".to_string()
                        } else {
                            modal.c2_profile.clone()
                        };
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("当前流量配置:")
                                    .size(12.0)
                                    .color(palette.text_muted),
                            );
                            ui.label(
                                egui::RichText::new(profile_label)
                                    .size(12.0)
                                    .monospace()
                                    .color(palette.text_primary),
                            );
                        });
                        ui.label(
                            egui::RichText::new(
                                "流量配置决定请求/响应加密链、密钥、HTTP 封装与通道格式；自定义请求头会合并进请求。",
                            )
                            .size(11.0)
                            .color(palette.text_muted),
                        );
                        ui.add_space(6.0);

                        field_label(ui, "自定义请求头");
                        ui.add(
                            egui::TextEdit::multiline(&mut modal.headers_text)
                                .desired_rows(10)
                                .desired_width(content_w)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("每行一条，格式: Header-Name: value"),
                        );
                    }
                    ShellFormTab::Other => {
                        field_label(ui, "代理配置");
                        ui.allocate_ui_with_layout(
                            egui::vec2(content_w, 26.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                egui::ComboBox::from_id_salt("sf_proxy_kind")
                                    .selected_text(&modal.proxy_kind)
                                    .width(96.0)
                                    .show_ui(ui, |ui| {
                                        for k in ["off", "http", "socks5"] {
                                            ui.selectable_value(
                                                &mut modal.proxy_kind,
                                                k.to_string(),
                                                k,
                                            );
                                        }
                                    });
                                let proxy_on = modal.proxy_kind != "off";
                                let host_w = (ui.available_width() - 108.0).max(140.0);
                                ui.add_enabled(
                                    proxy_on,
                                    egui::TextEdit::singleline(&mut modal.proxy_host)
                                        .desired_width(host_w)
                                        .hint_text("代理主机"),
                                );
                                ui.add_enabled(
                                    proxy_on,
                                    egui::DragValue::new(&mut modal.proxy_port)
                                        .range(0..=65535)
                                        .prefix("端口 "),
                                );
                            },
                        );
                        if let Some(p_err) = &modal.proxy_error {
                            ui.label(
                                egui::RichText::new(p_err)
                                    .size(11.0)
                                    .color(BadgeTone::Danger.colors(palette).1),
                            );
                        }

                        if modal.proxy_kind != "off" {
                            field_label(ui, "代理凭据");
                            ui.allocate_ui_with_layout(
                                egui::vec2(content_w, 26.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 14.0;
                                    ui.add_sized(
                                        egui::vec2(half_w, 26.0),
                                        egui::TextEdit::singleline(&mut modal.proxy_username)
                                            .hint_text("用户名"),
                                    );
                                    ui.add_sized(
                                        egui::vec2(half_w, 26.0),
                                        egui::TextEdit::singleline(&mut modal.proxy_password)
                                            .password(!modal.show_secrets)
                                            .hint_text(if modal.has_proxy_creds {
                                                "留空保持"
                                            } else {
                                                "密码"
                                            }),
                                    );
                                },
                            );
                        }
                        ui.add_space(4.0);

                        // Row 2: 超时设置 | 分块大小
                        ui.allocate_ui_with_layout(
                            egui::vec2(content_w, 48.0),
                            egui::Layout::left_to_right(egui::Align::TOP),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 14.0;
                                ui.allocate_ui_with_layout(
                                    egui::vec2(half_w, 48.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        field_label(ui, "超时设置 (ms)");
                                        ui.horizontal(|ui| {
                                            ui.label("连接");
                                            ui.add(
                                                egui::DragValue::new(&mut modal.connect_ms)
                                                    .speed(500)
                                                    .range(1000..=600_000)
                                                    .suffix("ms"),
                                            );
                                            ui.label("读取");
                                            ui.add(
                                                egui::DragValue::new(&mut modal.read_ms)
                                                    .speed(500)
                                                    .range(1000..=600_000)
                                                    .suffix("ms"),
                                            );
                                        });
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(half_w, 48.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        field_label(ui, "分块大小 (B)");
                                        ui.horizontal(|ui| {
                                            ui.label("上传");
                                            ui.add(
                                                egui::DragValue::new(&mut modal.upload_bytes)
                                                    .speed(4096)
                                                    .range(4096..=16_777_216)
                                                    .suffix("B"),
                                            );
                                            ui.label("下载");
                                            ui.add(
                                                egui::DragValue::new(&mut modal.download_bytes)
                                                    .speed(4096)
                                                    .range(4096..=16_777_216)
                                                    .suffix("B"),
                                            );
                                        });
                                    },
                                );
                            },
                        );
                        ui.add_space(4.0);

                        field_label(ui, "环境变量");
                        ui.add(
                            egui::TextEdit::multiline(&mut modal.env_text)
                                .desired_rows(4)
                                .desired_width(content_w)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("每行一条: KEY=VALUE"),
                        );
                        ui.add_space(4.0);

                        field_label(ui, "工作区笔记");
                        ui.add(
                            egui::TextEdit::multiline(&mut modal.note)
                                .desired_rows(4)
                                .desired_width(content_w),
                        );
                    }
                }
            });
    }

    fn render_shell_form_footer(
        ui: &mut egui::Ui,
        palette: &crate::ui::theme::Palette,
        modal: &mut ShellFormModal,
        submit_save: &mut bool,
        submit_test: &mut bool,
        enter_in_singleline: bool,
    ) {
        if modal.test_pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("正在测试连接（仅试连，不写入数据库）...");
            });
            ui.add_space(4.0);
        } else if let Some(ok_msg) = &modal.test_status {
            ui.label(
                egui::RichText::new(ok_msg)
                    .size(12.0)
                    .color(BadgeTone::Success.colors(palette).1),
            );
            ui.add_space(4.0);
        } else if let Some(err_msg) = &modal.test_error {
            let err_copy = err_msg.clone();
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("测试失败:")
                        .size(12.0)
                        .strong()
                        .color(BadgeTone::Danger.colors(palette).1),
                );
                egui::ScrollArea::horizontal()
                    .id_salt("sf_test_err_scroll")
                    .max_width(400.0)
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(&err_copy)
                                .size(12.0)
                                .color(BadgeTone::Danger.colors(palette).1),
                        );
                    });
                if ui.small_button("复制").clicked() {
                    copy_to_clipboard(ui.ctx(), &err_copy);
                }
            });
            ui.add_space(4.0);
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
                    .on_hover_text("测试草稿配置连通性，不会自动保存")
                    .clicked()
                {
                    *submit_test = true;
                }
                if modal.saving {
                    ui.spinner();
                    ui.label("保存中...");
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!modal.saving, |ui| primary_button(ui, palette, "保存"))
                        .inner
                        .on_hover_text("保存目标配置 (Ctrl+Enter)")
                        .clicked()
                        || (!modal.saving
                            && (enter_in_singleline
                                || ui.input(|i| {
                                    i.modifiers.ctrl && i.key_pressed(egui::Key::Enter)
                                })))
                    {
                        *submit_save = true;
                    }
                    if secondary_button(ui, palette, "取消").clicked() {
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
        let shell_url = self
            .state
            .find_shell(&modal.shell_id)
            .map(|s| s.url.clone())
            .unwrap_or_else(|| modal.shell_id.clone());

        let mut keep_open = true;
        let mut close_clicked = false;
        let mut open_wb = false;
        let mut retest = false;

        egui::Window::new("目标连通性测试")
            .id(egui::Id::new(("test_modal_win", owner_salt(owner))))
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
                            .monospace()
                            .color(palette.text_muted),
                    )
                    .wrap(),
                );
                hline(ui, &palette);
                ui.add_space(6.0);

                if modal.pending.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("正在探测目标运行时...");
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
                    elevated_frame(&palette).show(ui, |ui| {
                        egui::Grid::new("test_modal_info_grid")
                            .num_columns(2)
                            .striped(false)
                            .min_col_width(88.0)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new("操作系统").color(palette.text_muted));
                                ui.monospace(&res.info.os);
                                ui.end_row();
                                ui.label(egui::RichText::new("当前用户").color(palette.text_muted));
                                ui.monospace(&res.info.user);
                                ui.end_row();
                                ui.label(egui::RichText::new("系统架构").color(palette.text_muted));
                                ui.monospace(&res.info.arch);
                                ui.end_row();
                                ui.label(egui::RichText::new("主机名称").color(palette.text_muted));
                                ui.monospace(&res.info.hostname);
                                ui.end_row();
                            });
                    });
                }

                ui.add_space(10.0);
                hline(ui, &palette);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled_ui(modal.pending.is_none(), |ui| {
                            secondary_button(ui, &palette, "重新测试")
                        })
                        .inner
                        .clicked()
                    {
                        retest = true;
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
        let mut keep_open = true;
        let mut cancel = false;
        let mut confirm = false;

        egui::Window::new("确认删除目标")
            .id(egui::Id::new(("delete_modal_win", owner_salt(owner))))
            .collapsible(false)
            .resizable(false)
            .default_width(450.0)
            .min_width(420.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut keep_open)
            .show(ctx, |ui| {
                if let Some(err) = &modal.error {
                    let _ = error_banner(ui, &palette, err);
                    ui.add_space(4.0);
                }
                ui.label(
                    egui::RichText::new(format!("确定要删除目标 \"{}\" 吗？", modal.label))
                        .strong(),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&modal.url)
                            .size(12.0)
                            .monospace()
                            .color(palette.text_muted),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("此操作会从本地数据库永久移除该目标配置与密钥。")
                        .size(12.0)
                        .color(BadgeTone::Warning.colors(&palette).1),
                );
                ui.add_space(10.0);
                hline(ui, &palette);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if modal.deleting {
                        ui.spinner();
                        ui.label("删除中...");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !modal.deleting && danger_button(ui, &palette, "确认删除").clicked()
                        {
                            confirm = true;
                        }
                        if ui
                            .add_enabled_ui(!modal.deleting, |ui| {
                                secondary_button(ui, &palette, "取消")
                            })
                            .inner
                            .clicked()
                        {
                            cancel = true;
                        }
                    });
                });
            });

        if confirm {
            modal.deleting = true;
            modal.error = None;
            let rx = self.state.backend.delete_shell(&modal.shell_id);
            self.pending_delete_shell = Some((modal.shell_id.clone(), rx));
        }

        if keep_open && !cancel {
            self.delete_modal = Some(modal);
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

        egui::Window::new("压缩包管理")
            .id(egui::Id::new(("zip_modal_win", owner_salt(owner))))
            .collapsible(false)
            .resizable(true)
            .default_width(550.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut keep_open)
            .show(ctx, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 28.0),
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
                            egui::vec2(400.0, 24.0),
                            egui::TextEdit::singleline(&mut modal.archive_path),
                        );
                        ui.end_row();

                        if modal.mode == ZipModalMode::Compress {
                            ui.label("源路径");
                            ui.add_sized(
                                egui::vec2(400.0, 24.0),
                                egui::TextEdit::singleline(&mut modal.source_path),
                            );
                            ui.end_row();

                            ui.label("压缩级别");
                            ui.add(egui::Slider::new(&mut modal.compression_level, 0..=9));
                            ui.end_row();
                        } else if modal.mode == ZipModalMode::Extract {
                            ui.label("解压目标目录");
                            ui.add_sized(
                                egui::vec2(400.0, 24.0),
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
        egui::Window::new("快捷键说明")
            .id(egui::Id::new(("shortcuts_modal_win", owner_salt(owner))))
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                egui::Grid::new("shortcuts_help_grid")
                    .num_columns(2)
                    .striped(false)
                    .min_col_width(140.0)
                    .spacing([14.0, 7.0])
                    .show(ui, |ui| {
                        for (keys, desc) in [
                            ("Ctrl + N", "新建目标配置"),
                            ("Enter", "打开选中目标工作台"),
                            ("F2", "编辑选中目标配置"),
                            ("Delete", "删除选中目标配置"),
                            ("Ctrl + F", "定位工具栏目标过滤框"),
                            ("F5", "刷新目标列表与状态"),
                            ("Ctrl + W", "关闭当前目标工作台窗口"),
                            ("Ctrl + 1..6", "目标窗口直达 6 大核心工具"),
                            ("Ctrl + Tab", "目标窗口切换工作区模块"),
                            ("Ctrl + L", "展开 / 收起底部运行日志"),
                            ("Ctrl + Shift + T", "打开任务与传输独立窗口"),
                            ("Ctrl + Enter", "弹窗保存或工作台提交"),
                            ("Esc", "关闭当前弹窗或工具窗口"),
                        ] {
                            ui.monospace(keys);
                            ui.label(desc);
                            ui.end_row();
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
        self.shortcuts_modal_open = open && !close_clicked;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ShellFormTab {
    #[default]
    Basic,
    Request,
    Other,
}

struct ShellFormModal {
    tab: ShellFormTab,
    is_edit: bool,
    id: String,
    url: String,
    url_error: Option<String>,
    c2_error: Option<String>,
    runtime: RuntimeKind,
    encoding: TextEncoding,
    c2_profile: String,
    password: String,
    secret_key: String,
    has_password: bool,
    has_secret_key: bool,
    show_secrets: bool,
    proxy_kind: String,
    proxy_host: String,
    proxy_port: u16,
    proxy_username: String,
    proxy_password: String,
    proxy_error: Option<String>,
    has_proxy_creds: bool,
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
    fn new_create() -> Self {
        let def = ShellProfile::default();
        Self {
            tab: ShellFormTab::Basic,
            is_edit: false,
            id: String::new(),
            url: String::new(),
            url_error: None,
            c2_error: None,
            runtime: def.runtime,
            encoding: TextEncoding::Utf8,
            c2_profile: def.c2_profile,
            password: String::new(),
            secret_key: String::new(),
            has_password: false,
            has_secret_key: false,
            show_secrets: false,
            proxy_kind: def.proxy.kind,
            proxy_host: def.proxy.host,
            proxy_port: def.proxy.port,
            proxy_username: def.proxy.username,
            proxy_password: String::new(),
            proxy_error: None,
            has_proxy_creds: false,
            headers_text: String::new(),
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

    fn from_existing(p: &PublicShellProfile) -> Self {
        let headers_text = p
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("\n");
        let env_text = p
            .env
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            tab: ShellFormTab::Basic,
            is_edit: true,
            id: p.id.clone(),
            url: p.url.clone(),
            url_error: None,
            c2_error: None,
            runtime: p.runtime,
            encoding: p.encoding,
            c2_profile: p.c2_profile.clone(),
            password: String::new(),
            secret_key: String::new(),
            has_password: p.auth.has_password,
            has_secret_key: p.auth.has_secret_key,
            show_secrets: false,
            proxy_kind: p.proxy.kind.clone(),
            proxy_host: p.proxy.host.clone(),
            proxy_port: p.proxy.port,
            proxy_username: p.proxy.username.clone(),
            proxy_password: String::new(),
            proxy_error: None,
            has_proxy_creds: p.proxy.has_credentials,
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

    fn validate(&mut self) -> bool {
        self.url_error = None;
        self.c2_error = None;
        self.proxy_error = None;

        let u = self.url.trim();
        if u.is_empty() {
            self.url_error = Some("目标地址不能为空".to_string());
        } else if !(u.starts_with("http://") || u.starts_with("https://")) {
            self.url_error = Some("目标地址必须以 http:// 或 https:// 开头".to_string());
        }

        if self.c2_profile.trim().is_empty() {
            self.c2_error = Some("请选择流量配置 (C2 Profile)".to_string());
        }

        if self.proxy_kind != "off" && (self.proxy_host.trim().is_empty() || self.proxy_port == 0) {
            self.proxy_error = Some("启用代理时主机与端口均不能为空".to_string());
        }

        self.url_error.is_none() && self.c2_error.is_none() && self.proxy_error.is_none()
    }

    fn first_invalid_tab(&self) -> ShellFormTab {
        if self.url_error.is_some() || self.c2_error.is_some() {
            ShellFormTab::Basic
        } else if self.proxy_error.is_some() {
            ShellFormTab::Other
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

        ShellProfile {
            id: self.id.clone(),
            url: self.url.trim().to_string(),
            runtime: self.runtime,
            // 载荷、服务端模式与加密链全部由流量配置 (C2Profile) 决定；这两个字段仅保留历史兼容默认值。
            server_mode: ServerMode::Mini,
            payload: "wsnext".to_string(),
            cryption: "xor".to_string(),
            encoding: self.encoding,
            auth: ShellAuth {
                password: self.password.clone(),
                secret_key: self.secret_key.clone(),
                runtime_key: String::new(),
            },
            headers,
            req_left: String::new(),
            req_right: String::new(),
            c2_profile: self.c2_profile.trim().to_string(),
            proxy: ProxyConfig {
                kind: self.proxy_kind.clone(),
                host: self.proxy_host.trim().to_string(),
                port: self.proxy_port,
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
        modal.proxy_port = 1080;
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
}
