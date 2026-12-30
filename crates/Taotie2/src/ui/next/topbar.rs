//! Desktop top chrome: classic 26px menu bar + slim 30px quick command bar.
//!
//! Mirrors the egui layout: menu bar (目标/工具/视图/配置/窗口/帮助) above a
//! command bar (target CRUD, page tab shortcuts, right-aligned theme/refresh/
//! status filter/search).

use cpui::Ui;

use crate::ui::next::components::{vline, BadgeTone};
use crate::ui::next::state::{
    DesktopAppState, TargetConnState, ToolWindowKind, UiEvent, WorkbenchTab, WorkspaceTabKind,
};
use crate::ui::next::theme::metrics;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeStatusFilter {
    All,
    Online,
    Offline,
    Unknown,
}

impl HomeStatusFilter {
    pub const ALL: [HomeStatusFilter; 4] = [
        HomeStatusFilter::All,
        HomeStatusFilter::Online,
        HomeStatusFilter::Offline,
        HomeStatusFilter::Unknown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HomeStatusFilter::All => "全部状态",
            HomeStatusFilter::Online => "在线",
            HomeStatusFilter::Offline => "离线",
            HomeStatusFilter::Unknown => "未检测",
        }
    }

    pub fn matches(self, conn: &TargetConnState) -> bool {
        match self {
            HomeStatusFilter::All => true,
            HomeStatusFilter::Online => matches!(conn, TargetConnState::Online { .. }),
            HomeStatusFilter::Offline => matches!(conn, TargetConnState::Offline { .. }),
            HomeStatusFilter::Unknown => {
                matches!(conn, TargetConnState::Unknown | TargetConnState::Testing)
            }
        }
    }
}

/// Reads the command-bar status filter from the Home page state (same store as
/// the sidebar filter, so both stay in sync; `Opened` maps to `All`).
pub fn home_status_filter(state: &DesktopAppState) -> HomeStatusFilter {
    use crate::ui::next::pages::home::{HomePageState, HomeStatusFilter as PageFilter, STATE_KEY};
    match state
        .pages_store
        .get::<HomePageState>(STATE_KEY)
        .map(|p| p.status_filter)
    {
        Some(PageFilter::Online) => HomeStatusFilter::Online,
        Some(PageFilter::Offline) => HomeStatusFilter::Offline,
        Some(PageFilter::Unknown) => HomeStatusFilter::Unknown,
        _ => HomeStatusFilter::All,
    }
}

/// Writes the command-bar status filter back into the Home page state.
pub fn set_home_status_filter(state: &mut DesktopAppState, filter: HomeStatusFilter) {
    use crate::ui::next::pages::home::{HomePageState, HomeStatusFilter as PageFilter, STATE_KEY};
    let page_filter = match filter {
        HomeStatusFilter::All => PageFilter::All,
        HomeStatusFilter::Online => PageFilter::Online,
        HomeStatusFilter::Offline => PageFilter::Offline,
        HomeStatusFilter::Unknown => PageFilter::Unknown,
    };
    let page = state.pages_store.get_or_default::<HomePageState>(STATE_KEY);
    page.status_filter = page_filter;
}

/// A short shell display name for the window menu rows.
fn shell_display_name(state: &DesktopAppState, id: &str) -> String {
    let shell = state.find_shell(id);
    let remark = shell
        .map(|s| s.remark.trim())
        .filter(|r| !r.is_empty())
        .unwrap_or_default();
    let url = shell.map(|s| s.url.as_str()).unwrap_or("");
    if !remark.is_empty() {
        remark.to_string()
    } else {
        crate::ui::next::state::truncate_middle(url, 24)
    }
}

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    let selected_id = state.selected_shell_id.clone();
    let selected_url = selected_id
        .as_deref()
        .and_then(|id| state.find_shell(id))
        .map(|s| s.url.clone());

    // 1. Classic 26px desktop menu bar
    ui.column()
        .w_fill()
        .h(metrics::SUB_BAR_H)
        .bg(palette.bg_base)
        .px(8)
        .children(|ui| {
            ui.menu_bar().children(|ui| {
                ui.menu("目标").children(|ui| {
                    if ui.menu_item("新建目标...").clicked() {
                        state.emit_event(UiEvent::OpenCreateShellModal);
                    }
                    if ui.menu_item("新建数据库 Shell...").clicked() {
                        state.emit_event(UiEvent::OpenCreateDatabaseShellModal);
                    }
                    if ui
                        .menu_item("打开工作台")
                        .disabled(selected_id.is_none())
                        .clicked()
                    {
                        if let Some(id) = selected_id.clone() {
                            state.emit_event(UiEvent::OpenWorkbench {
                                shell_id: id,
                                tab: None,
                            });
                        }
                    }
                    if ui
                        .menu_item("测试连接")
                        .disabled(selected_id.is_none())
                        .clicked()
                    {
                        if let Some(id) = selected_id.clone() {
                            state.emit_event(UiEvent::TestShell(id));
                        }
                    }
                    if ui
                        .menu_item("连接诊断详情...")
                        .disabled(selected_id.is_none())
                        .clicked()
                    {
                        if let Some(id) = selected_id.clone() {
                            state.emit_event(UiEvent::OpenTestShellModal(id));
                        }
                    }
                    if ui
                        .menu_item("编辑目标...")
                        .disabled(selected_id.is_none())
                        .clicked()
                    {
                        if let Some(id) = selected_id.clone() {
                            state.emit_event(UiEvent::OpenEditShellModal(id));
                        }
                    }
                    if ui
                        .menu_item("复制地址")
                        .disabled(selected_url.is_none())
                        .clicked()
                    {
                        if let Some(url) = selected_url.clone() {
                            state.emit_event(UiEvent::CopyText(url));
                        }
                    }
                    if ui
                        .menu_item("断开会话")
                        .disabled(selected_id.is_none())
                        .clicked()
                    {
                        if let Some(id) = selected_id.clone() {
                            state.emit_event(UiEvent::CloseShellSession(id));
                        }
                    }
                    if ui
                        .menu_item("删除目标...")
                        .disabled(selected_id.is_none())
                        .clicked()
                    {
                        if let Some(id) = selected_id.clone() {
                            state.emit_event(UiEvent::ConfirmDeleteShell(id));
                        }
                    }
                    ui.menu_separator();
                    if ui.menu_item("导入目标配置...").clicked() {
                        state.emit_event(UiEvent::ImportShellsJson);
                    }
                    if ui
                        .menu_item("导出目标配置...")
                        .disabled(state.shells.is_empty())
                        .clicked()
                    {
                        state.emit_event(UiEvent::ExportShellsJson);
                    }
                    if ui.menu_item("刷新列表").clicked() {
                        state.emit_event(UiEvent::RefreshShells);
                        state.emit_event(UiEvent::RefreshTasks);
                        state.emit_event(UiEvent::RefreshHealth);
                    }
                    ui.menu_separator();
                    if ui.menu_item("退出").clicked() {
                        ui.quit();
                    }
                });

                ui.menu("工具").children(|ui| {
                    if ui.menu_item(ToolWindowKind::Generator.title()).clicked() {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Generator));
                    }
                    if ui.menu_item(ToolWindowKind::Profiles.title()).clicked() {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Profiles));
                    }
                    if ui.menu_item(ToolWindowKind::Mcp.title()).clicked() {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Mcp));
                    }
                    if ui.menu_item(ToolWindowKind::Plugins.title()).clicked() {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Plugins));
                    }
                    ui.menu_separator();
                    if ui.menu_item("任务与传输").clicked() {
                        state.emit_event(UiEvent::OpenTasksDrawer {
                            tab: crate::ui::next::state::TasksDrawerTab::Tasks,
                        });
                    }
                    if ui.menu_item("全局审计中心").clicked() {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::AuditTasks));
                    }
                    ui.menu_separator();
                    if ui
                        .menu_item("批量测活")
                        .disabled(state.shells.is_empty())
                        .clicked()
                    {
                        state.emit_event(UiEvent::BatchTestAllShells);
                    }
                });

                ui.menu("视图").children(|ui| {
                    let sidebar_label = if state.sidebar_open {
                        "隐藏筛选侧栏"
                    } else {
                        "显示筛选侧栏"
                    };
                    if ui.menu_item(sidebar_label).clicked() {
                        state.sidebar_open = !state.sidebar_open;
                    }
                    let log_label = if state.log_panel_open {
                        "收起运行日志"
                    } else {
                        "展开运行日志"
                    };
                    if ui.menu_item(log_label).clicked() {
                        if !state.log_panel_open {
                            state.unread_error_logs = 0;
                        }
                        state.log_panel_open = !state.log_panel_open;
                    }
                    if ui.menu_item("清空运行日志").clicked() {
                        state.logs.clear();
                        state.unread_error_logs = 0;
                        state.toast_info("已清空运行日志");
                    }
                    if ui.menu_item("聚焦过滤框").clicked() {
                        state.emit_event(UiEvent::FocusSearch);
                    }
                    ui.menu_separator();
                    let next_theme = state.theme.toggle();
                    if ui
                        .menu_item(format!("切换为{}主题", next_theme.label()))
                        .clicked()
                    {
                        state.emit_event(UiEvent::SetTheme(next_theme));
                    }
                });

                ui.menu("配置").children(|ui| {
                    if ui.menu_item("系统设置...").clicked() {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Settings));
                    }
                });

                let open_windows = state.open_window_total();
                ui.menu(format!("窗口 ({open_windows})")).children(|ui| {
                    if ui.menu_item("聚焦主窗口").clicked() {
                        state.emit_event(UiEvent::FocusMainWindow);
                    }
                    ui.menu_separator();

                    let tabs = state.tabs.clone();
                    ui.menu_label(format!("主窗口标签页 ({})", tabs.len()));
                    for tab in &tabs {
                        let marker = if state.active_tab_id == tab.id {
                            "● "
                        } else {
                            "   "
                        };
                        if ui
                            .menu_item(format!("{marker}{}", tab.title))
                            .clicked()
                        {
                            if let WorkspaceTabKind::Page(page) = tab.kind {
                                state.emit_event(UiEvent::OpenPage(page));
                            }
                        }
                    }

                    ui.menu_separator();

                    let open_target_ids = state.ordered_open_target_ids();
                    ui.menu_label("目标工作台子窗口");
                    if open_target_ids.is_empty() {
                        ui.menu_label("暂无已打开的目标窗口");
                    } else {
                        for id in &open_target_ids {
                            let display = shell_display_name(state, id);
                            let tab = state
                                .open_target_windows
                                .get(id)
                                .map(|w| w.active_tab)
                                .or_else(|| state.active_workbench_tabs.get(id).copied())
                                .unwrap_or(WorkbenchTab::BaseInfo);
                            if ui
                                .menu_item(format!("{display} · {}", tab.top_label()))
                                .clicked()
                            {
                                state.emit_event(UiEvent::FocusTargetWindow(id.clone()));
                            }
                        }
                    }

                    ui.menu_separator();
                    if ui
                        .menu_item("关闭全部目标窗口")
                        .disabled(open_target_ids.is_empty())
                        .clicked()
                    {
                        state.emit_event(UiEvent::CloseAllTargetWindows);
                    }
                    let has_closable_tab = state.tabs.iter().any(|t| t.closable);
                    if ui
                        .menu_item("关闭全部标签页")
                        .disabled(!has_closable_tab)
                        .clicked()
                    {
                        state.emit_event(UiEvent::CloseAllTabs);
                    }
                });

                ui.menu("帮助").children(|ui| {
                    if ui.menu_item("快捷键说明").clicked() {
                        state.emit_event(UiEvent::OpenShortcutsModal);
                    }
                    if ui.menu_item("关于 Genshin Impact").clicked() {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::About));
                    }
                });
            });
        });

    // 2. Single slim 30px desktop quick command bar
    ui.column()
        .w_fill()
        .h(metrics::TOOLBAR_H)
        .bg(palette.bg_surface)
        .px(8)
        .children(|ui| {
            ui.row().w_fill().h_fill().gap(5).children(|ui| {
                // 1. Target CRUD & connectivity actions
                if ui.button("+ 新建").primary().small().clicked() {
                    state.emit_event(UiEvent::OpenCreateShellModal);
                }
                if ui
                    .button("打开")
                    .outline()
                    .small()
                    .disabled(selected_id.is_none())
                    .clicked()
                {
                    if let Some(ref sid) = selected_id {
                        state.emit_event(UiEvent::OpenWorkbench {
                            shell_id: sid.clone(),
                            tab: None,
                        });
                    }
                }
                if ui
                    .button("编辑")
                    .outline()
                    .small()
                    .disabled(selected_id.is_none())
                    .clicked()
                {
                    if let Some(ref sid) = selected_id {
                        state.emit_event(UiEvent::OpenEditShellModal(sid.clone()));
                    }
                }
                if ui
                    .button("测试")
                    .outline()
                    .small()
                    .disabled(selected_id.is_none())
                    .clicked()
                {
                    if let Some(ref sid) = selected_id {
                        state.emit_event(UiEvent::TestShell(sid.clone()));
                    }
                }
                if ui
                    .button("批量测活")
                    .outline()
                    .small()
                    .disabled(state.shells.is_empty())
                    .clicked()
                {
                    state.emit_event(UiEvent::BatchTestAllShells);
                }

                vline(ui);

                // 2. Global tool windows
                tool_toggle(ui, state, ToolWindowKind::Generator, "生成");
                tool_toggle(ui, state, ToolWindowKind::Profiles, "流量配置");
                tool_toggle(ui, state, ToolWindowKind::Mcp, "MCP");
                tool_toggle(ui, state, ToolWindowKind::Plugins, "插件管理");
                tool_toggle(ui, state, ToolWindowKind::AuditTasks, "审计");

                // 3. Right cluster: theme toggle / refresh / clear / status filter / search
                ui.row().justify_end().gap(6).children(|ui| {
                    let next_theme = state.theme.toggle();
                    if ui
                        .button(if state.theme.is_dark() {
                            "切换浅色"
                        } else {
                            "切换深色"
                        })
                        .ghost()
                        .small()
                        .clicked()
                    {
                        state.emit_event(UiEvent::SetTheme(next_theme));
                    }
                    if ui.button("刷新").ghost().small().clicked() {
                        state.emit_event(UiEvent::RefreshShells);
                        state.emit_event(UiEvent::RefreshTasks);
                        state.emit_event(UiEvent::RefreshHealth);
                    }

                    let mut filter = home_status_filter(state);
                    let total_shells = state.shells.len();
                    let (mut online_count, mut offline_count, mut unknown_count) = (0, 0, 0);
                    for shell in &state.shells {
                        match state
                            .shell_states
                            .get(&shell.id)
                            .unwrap_or(&TargetConnState::Unknown)
                        {
                            TargetConnState::Online { .. } => online_count += 1,
                            TargetConnState::Offline { .. } => offline_count += 1,
                            TargetConnState::Unknown | TargetConnState::Testing => {
                                unknown_count += 1
                            }
                        }
                    }
                    let count_for = |opt: HomeStatusFilter| match opt {
                        HomeStatusFilter::All => total_shells,
                        HomeStatusFilter::Online => online_count,
                        HomeStatusFilter::Offline => offline_count,
                        HomeStatusFilter::Unknown => unknown_count,
                    };
                    let options: Vec<(HomeStatusFilter, String)> = HomeStatusFilter::ALL
                        .iter()
                        .map(|&opt| (opt, format!("{} ({})", opt.label(), count_for(opt))))
                        .collect();
                    ui.combobox(&mut filter, &options).w(96);
                    if filter != home_status_filter(state) {
                        set_home_status_filter(state, filter);
                    }

                    if !state.global_search.is_empty()
                        && ui.button("清空").ghost().small().clicked()
                    {
                        state.global_search.clear();
                    }

                    let focus_requested = std::mem::take(&mut state.focus_search_requested);
                    ui.text_input(&mut state.global_search)
                        .placeholder("过滤目标 (Ctrl+F)...")
                        .w(200)
                        .when(focus_requested, |input| input.autofocus());
                });
            });
        });
}

fn tool_toggle(ui: &mut Ui<'_>, state: &mut DesktopAppState, kind: ToolWindowKind, label: &str) {
    let is_active = kind
        .to_page()
        .is_some_and(|page| state.active_page() == page);
    let mut button = ui.button(label).small();
    if is_active {
        button = button.primary();
    } else {
        button = button.outline();
    }
    if button.clicked() {
        state.emit_event(UiEvent::OpenTool(kind));
    }
}

/// Status dot + text used by status bars and tables.
pub fn conn_badge_tone(conn: &TargetConnState) -> BadgeTone {
    match conn {
        TargetConnState::Online { .. } => BadgeTone::Success,
        TargetConnState::Offline { .. } => BadgeTone::Danger,
        TargetConnState::Testing => BadgeTone::Warning,
        TargetConnState::Unknown => BadgeTone::Neutral,
    }
}
