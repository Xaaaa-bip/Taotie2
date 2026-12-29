//! Window 1 desktop MenuBar (`目标/工具/视图/配置/窗口/帮助`) + single slim `30px` quick command bar.

use egui::{Align, CornerRadius, Frame, Layout, Margin, Rect, RichText, Stroke, Vec2};

use crate::ui::components::{
    icon_button, icon_text_button, secondary_button, target_status_dot,
    truncate_middle, vline, IconKind,
};
use crate::ui::state::{
    DesktopAppState, TargetConnState, TasksDrawerTab, ToolWindowKind, UiEvent, WorkbenchTab,
};
use crate::ui::theme::{self, metrics, Palette};

/// Shared `pages_store` key synchronizing the quick status filter between the top command bar
/// and the Home table/sidebar without mutating `DesktopAppState` layout.
pub const HOME_STATUS_FILTER_KEY: &str = "home:status_filter";

const GLOBAL_SEARCH_ID: &str = "topbar_global_search";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeStatusFilter {
    #[default]
    All,
    Online,
    Offline,
    Unknown,
}

impl HomeStatusFilter {
    pub const ALL: &'static [HomeStatusFilter] = &[
        HomeStatusFilter::All,
        HomeStatusFilter::Online,
        HomeStatusFilter::Offline,
        HomeStatusFilter::Unknown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HomeStatusFilter::All => "全部",
            HomeStatusFilter::Online => "在线",
            HomeStatusFilter::Offline => "离线",
            HomeStatusFilter::Unknown => "未检测",
        }
    }

    pub fn matches(self, state: &TargetConnState) -> bool {
        match self {
            HomeStatusFilter::All => true,
            HomeStatusFilter::Online => matches!(state, TargetConnState::Online { .. }),
            HomeStatusFilter::Offline => matches!(state, TargetConnState::Offline { .. }),
            HomeStatusFilter::Unknown => {
                matches!(state, TargetConnState::Unknown | TargetConnState::Testing)
            }
        }
    }
}

pub fn home_status_filter(state: &DesktopAppState) -> HomeStatusFilter {
    use crate::ui::pages::home::{HomePageState, HomeStatusFilter as PageFilter, STATE_KEY};
    match state
        .pages_store
        .get::<HomePageState>(STATE_KEY)
        .map(|p| p.status_filter)
        .unwrap_or_default()
    {
        PageFilter::All | PageFilter::Opened => HomeStatusFilter::All,
        PageFilter::Online => HomeStatusFilter::Online,
        PageFilter::Offline => HomeStatusFilter::Offline,
        PageFilter::Unknown => HomeStatusFilter::Unknown,
    }
}

pub fn set_home_status_filter(state: &mut DesktopAppState, filter: HomeStatusFilter) {
    use crate::ui::pages::home::{HomePageState, HomeStatusFilter as PageFilter, STATE_KEY};
    let page_filter = match filter {
        HomeStatusFilter::All => PageFilter::All,
        HomeStatusFilter::Online => PageFilter::Online,
        HomeStatusFilter::Offline => PageFilter::Offline,
        HomeStatusFilter::Unknown => PageFilter::Unknown,
    };
    state
        .pages_store
        .get_or_default::<HomePageState>(STATE_KEY)
        .status_filter = page_filter;
}

fn menu_btn(label: &str, shortcut: Option<&str>) -> egui::Button<'static> {
    let mut btn = egui::Button::new(label);
    if let Some(sc) = shortcut {
        btn = btn.shortcut_text(sc);
    }
    btn
}

fn shell_display_name(state: &DesktopAppState, shell_id: &str) -> String {
    if let Some(shell) = state.find_shell(shell_id) {
        let remark = shell.remark.trim();
        if !remark.is_empty() {
            return remark.to_string();
        }
        return shell.url.clone();
    }
    if let Some(win) = state.open_target_windows.get(shell_id) {
        return win
            .title
            .strip_prefix("Genshin Impact — ")
            .unwrap_or(&win.title)
            .to_string();
    }
    let prefix: String = shell_id.chars().take(8).collect();
    format!("目标 {prefix}")
}

fn target_window_menu_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    shell_id: &str,
    conn: &TargetConnState,
    name: &str,
    tab_label: &str,
) -> egui::Response {
    let row_w = ui.available_width().max(228.0);
    let row_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(row_w, metrics::CONTROL_H));
    if ui.is_rect_visible(row_rect) && ui.rect_contains_pointer(row_rect) {
        ui.painter().rect_filled(
            row_rect,
            CornerRadius::same(metrics::RADIUS_CTRL),
            palette.bg_hover,
        );
    }
    let inner = ui.allocate_ui_with_layout(
        Vec2::new(row_w, metrics::CONTROL_H),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tab_label)
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                )
                .selectable(false),
            );
            ui.add_space(8.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(6.0);
                ui.spacing_mut().item_spacing.x = 6.0;
                target_status_dot(ui, palette, conn, 3.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(name)
                            .size(metrics::FONT_SM)
                            .color(palette.text_primary),
                    )
                    .selectable(false)
                    .truncate(),
                );
            });
        },
    );
    ui.interact(
        inner.response.rect,
        ui.id().with(("topbar_win_target", shell_id)),
        egui::Sense::click(),
    )
}

pub fn render(ctx: &egui::Context, state: &mut DesktopAppState) {
    let palette = state.palette();
    let selected_id = state.selected_shell_id.clone();
    let selected_url = selected_id
        .as_deref()
        .and_then(|id| state.find_shell(id))
        .map(|s| s.url.clone());

    // 1. Classic 26px desktop menu bar
    egui::TopBottomPanel::top("desktop_menu_bar")
        .exact_height(metrics::SUB_BAR_H)
        .show_separator_line(false)
        .frame(
            Frame::NONE
                .fill(palette.bg_base)
                .inner_margin(Margin::symmetric(8, 2)),
        )
        .show(ctx, |ui| {
            let bottom = ui.max_rect().expand2(Vec2::new(8.0, 2.0));
            let y = bottom.bottom() - 0.5;
            ui.painter().line_segment(
                [egui::pos2(bottom.left(), y), egui::pos2(bottom.right(), y)],
                Stroke::new(metrics::STROKE_UI, palette.divider),
            );

            ui.spacing_mut().interact_size.y = 20.0;
            ui.spacing_mut().button_padding.y = 1.0;

            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), metrics::SUB_BAR_H - 4.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    egui::menu::bar(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        ui.menu_button(
                            RichText::new("目标")
                                .size(metrics::FONT_SM)
                                .color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(210.0);
                                if ui.add(menu_btn("新建目标...", Some("Ctrl+N"))).clicked() {
                                    state.emit_event(UiEvent::OpenCreateShellModal);
                                    ui.close_menu();
                                }
                                if ui.add(menu_btn("新建数据库 Shell...", None)).clicked() {
                                    state.emit_event(UiEvent::OpenCreateDatabaseShellModal);
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        menu_btn("打开工作台", Some("Enter")),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::OpenWorkbench {
                                            shell_id: id,
                                            tab: None,
                                        });
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        egui::Button::new("测试连接"),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::TestShell(id));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        egui::Button::new("连接诊断详情..."),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::OpenTestShellModal(id));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        menu_btn("编辑目标...", Some("F2")),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::OpenEditShellModal(id));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_url.is_some(),
                                        egui::Button::new("复制地址"),
                                    )
                                    .clicked()
                                {
                                    if let Some(url) = selected_url.clone() {
                                        state.emit_event(UiEvent::CopyText(url));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        egui::Button::new("断开会话"),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::CloseShellSession(id));
                                    }
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        selected_id.is_some(),
                                        menu_btn("删除目标...", Some("Del")),
                                    )
                                    .clicked()
                                {
                                    if let Some(id) = selected_id.clone() {
                                        state.emit_event(UiEvent::ConfirmDeleteShell(id));
                                    }
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("导入目标配置...").clicked() {
                                    state.emit_event(UiEvent::ImportShellsJson);
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        !state.shells.is_empty(),
                                        egui::Button::new("导出目标配置..."),
                                    )
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::ExportShellsJson);
                                    ui.close_menu();
                                }
                                if ui.add(menu_btn("刷新列表", Some("F5"))).clicked() {
                                    state.emit_event(UiEvent::RefreshShells);
                                    state.emit_event(UiEvent::RefreshTasks);
                                    state.emit_event(UiEvent::RefreshHealth);
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("退出").clicked() {
                                    ui.close_menu();
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            },
                        );

                        ui.menu_button(
                            RichText::new("工具")
                                .size(metrics::FONT_SM)
                                .color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(220.0);
                                if ui.button(ToolWindowKind::Generator.title()).clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Generator));
                                    ui.close_menu();
                                }
                                if ui.button(ToolWindowKind::Profiles.title()).clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Profiles));
                                    ui.close_menu();
                                }
                                if ui.button(ToolWindowKind::Mcp.title()).clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Mcp));
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .add(menu_btn("任务与传输", Some("Ctrl+Shift+T")))
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::OpenTasksDrawer {
                                        tab: TasksDrawerTab::Tasks,
                                    });
                                    ui.close_menu();
                                }
                                if ui.button("全局审计中心").clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::AuditTasks));
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .add_enabled(
                                        !state.shells.is_empty(),
                                        egui::Button::new("批量测活"),
                                    )
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::BatchTestAllShells);
                                    ui.close_menu();
                                }
                            },
                        );

                        ui.menu_button(
                            RichText::new("视图")
                                .size(metrics::FONT_SM)
                                .color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(210.0);
                                let sidebar_label = if state.sidebar_open {
                                    "隐藏筛选侧栏"
                                } else {
                                    "显示筛选侧栏"
                                };
                                if ui.add(menu_btn(sidebar_label, Some("Ctrl+B"))).clicked() {
                                    state.sidebar_open = !state.sidebar_open;
                                    ui.close_menu();
                                }
                                let log_label = if state.log_panel_open {
                                    "收起运行日志"
                                } else {
                                    "展开运行日志"
                                };
                                if ui.add(menu_btn(log_label, Some("Ctrl+L"))).clicked() {
                                    state.log_panel_open = !state.log_panel_open;
                                    if state.log_panel_open {
                                        state.unread_error_logs = 0;
                                    }
                                    ui.close_menu();
                                }
                                if ui.button("清空运行日志").clicked() {
                                    state.logs.clear();
                                    state.unread_error_logs = 0;
                                    state.toast_info("已清空运行日志");
                                    ui.close_menu();
                                }
                                if ui.add(menu_btn("聚焦过滤框", Some("Ctrl+F"))).clicked() {
                                    state.emit_event(UiEvent::FocusSearch);
                                    ui.close_menu();
                                }
                                ui.separator();
                                let next_theme = state.theme.toggle();
                                if ui
                                    .button(format!("切换为{}主题", next_theme.label()))
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::SetTheme(next_theme));
                                    ui.close_menu();
                                }
                            },
                        );

                        ui.menu_button(
                            RichText::new("配置")
                                .size(metrics::FONT_SM)
                                .color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(176.0);
                                if ui.button("系统设置...").clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Settings));
                                    ui.close_menu();
                                }
                            },
                        );

                        let open_windows = state.open_window_total();
                        ui.menu_button(
                            RichText::new(format!("窗口 ({open_windows})"))
                                .size(metrics::FONT_SM)
                                .color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(248.0);
                                if ui.add(menu_btn("聚焦主窗口", Some("Alt+0"))).clicked() {
                                    state.emit_event(UiEvent::FocusMainWindow);
                                    ui.close_menu();
                                }
                                ui.separator();

                                let open_target_ids = state.ordered_open_target_ids();
                                if open_target_ids.is_empty() {
                                    ui.label(
                                        RichText::new("暂无已打开的目标窗口")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    );
                                } else {
                                    let target_rows = open_target_ids
                                        .iter()
                                        .map(|id| {
                                            let conn = state
                                                .shell_states
                                                .get(id)
                                                .cloned()
                                                .unwrap_or_default();
                                            let full_name = shell_display_name(state, id);
                                            let display = truncate_middle(&full_name, 24);
                                            let tab = state
                                                .open_target_windows
                                                .get(id)
                                                .map(|w| w.active_tab)
                                                .or_else(|| {
                                                    state.active_workbench_tabs.get(id).copied()
                                                })
                                                .unwrap_or(WorkbenchTab::BaseInfo);
                                            (id.clone(), conn, display, tab.top_label(), full_name)
                                        })
                                        .collect::<Vec<_>>();

                                    for (id, conn, display, tab_short, full_name) in target_rows {
                                        let resp = target_window_menu_row(
                                            ui, &palette, &id, &conn, &display, tab_short,
                                        )
                                        .on_hover_text(format!("{full_name} · {tab_short}"));
                                        if resp.clicked() {
                                            state.emit_event(UiEvent::FocusTargetWindow(id));
                                            ui.close_menu();
                                        }
                                    }
                                }

                                ui.separator();

                                let mut open_tools: Vec<(usize, ToolWindowKind)> = state
                                    .open_tool_windows
                                    .iter()
                                    .map(|(kind, win)| (win.cascade_index, *kind))
                                    .collect();
                                open_tools.sort_unstable_by_key(|(idx, _)| *idx);
                                let has_open_tools = !open_tools.is_empty();
                                if open_tools.is_empty() {
                                    ui.label(
                                        RichText::new("暂无已打开的工具窗口")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    );
                                } else {
                                    for (_, kind) in open_tools {
                                        let title = match kind {
                                            ToolWindowKind::AuditTasks => "全局审计中心",
                                            other => other.title(),
                                        };
                                        if ui.button(title).clicked() {
                                            state.emit_event(UiEvent::OpenTool(kind));
                                            ui.close_menu();
                                        }
                                    }
                                }

                                ui.separator();
                                if ui
                                    .add_enabled(
                                        !open_target_ids.is_empty(),
                                        egui::Button::new("关闭全部目标窗口"),
                                    )
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::CloseAllTargetWindows);
                                    ui.close_menu();
                                }
                                if ui
                                    .add_enabled(
                                        has_open_tools,
                                        egui::Button::new("关闭全部工具窗口"),
                                    )
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::CloseAllToolWindows);
                                    ui.close_menu();
                                }
                            },
                        );

                        ui.menu_button(
                            RichText::new("帮助")
                                .size(metrics::FONT_SM)
                                .color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(176.0);
                                if ui.add(menu_btn("快捷键说明", Some("F1"))).clicked() {
                                    state.emit_event(UiEvent::OpenShortcutsModal);
                                    ui.close_menu();
                                }
                                if ui.button("关于 Genshin Impact").clicked() {
                                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::About));
                                    ui.close_menu();
                                }
                            },
                        );
                    });
                },
            );
        });

    // 2. Single slim 30px desktop quick command bar
    egui::TopBottomPanel::top("desktop_command_bar")
        .exact_height(metrics::TOOLBAR_H)
        .show_separator_line(false)
        .frame(
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::symmetric(8, 3)),
        )
        .show(ctx, |ui| {
            let bottom = ui.max_rect().expand2(Vec2::new(8.0, 3.0));
            let y = bottom.bottom() - 0.5;
            ui.painter().line_segment(
                [egui::pos2(bottom.left(), y), egui::pos2(bottom.right(), y)],
                Stroke::new(metrics::STROKE_UI, palette.divider),
            );

            let avail_w = ui.available_width();
            let narrow = avail_w < 1080.0;
            ui.allocate_ui_with_layout(
                Vec2::new(avail_w, metrics::CONTROL_H),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = if narrow { 4.0 } else { 5.0 };
                    ui.style_mut().spacing.button_padding =
                        Vec2::new(if narrow { 6.0 } else { 7.0 }, 2.0);

                    // 1. Target CRUD & connectivity actions
                    ui.menu_button(
                        RichText::new("+ 新建")
                            .size(metrics::FONT_SM)
                            .color(palette.accent_text),
                        |ui| {
                            ui.set_min_width(180.0);
                            if ui.button("普通 WebShell 目标...").clicked() {
                                state.emit_event(UiEvent::OpenCreateShellModal);
                                ui.close_menu();
                            }
                            if ui.button("数据库 Shell (SQL Server)...").clicked() {
                                state.emit_event(UiEvent::OpenCreateDatabaseShellModal);
                                ui.close_menu();
                            }
                        },
                    )
                    .response
                    .on_hover_text("新建目标 / 数据库 Shell (Ctrl+N)");

                    ui.add_enabled_ui(selected_id.is_some(), |ui| {
                        if secondary_button(ui, &palette, "打开")
                            .on_hover_text("打开选中目标工作台 (Enter)")
                            .clicked()
                        {
                            if let Some(ref sid) = selected_id {
                                state.emit_event(UiEvent::OpenWorkbench {
                                    shell_id: sid.clone(),
                                    tab: None,
                                });
                            }
                        }
                    });

                    ui.add_enabled_ui(selected_id.is_some(), |ui| {
                        if secondary_button(ui, &palette, "编辑")
                            .on_hover_text("编辑选中目标配置")
                            .clicked()
                        {
                            if let Some(ref sid) = selected_id {
                                state.emit_event(UiEvent::OpenEditShellModal(sid.clone()));
                            }
                        }
                    });

                    ui.add_enabled_ui(selected_id.is_some(), |ui| {
                        if secondary_button(ui, &palette, "测试")
                            .on_hover_text("测试选中目标连通性")
                            .clicked()
                        {
                            if let Some(ref sid) = selected_id {
                                state.emit_event(UiEvent::TestShell(sid.clone()));
                            }
                        }
                    });

                    ui.add_enabled_ui(!state.shells.is_empty(), |ui| {
                        if secondary_button(ui, &palette, if narrow { "批测" } else { "批量测活" })
                            .on_hover_text("批量测试全部目标连通性")
                            .clicked()
                        {
                            state.emit_event(UiEvent::BatchTestAllShells);
                        }
                    });

                    vline(ui, &palette);

                    // 2. Global tool windows
                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Code,
                        "生成",
                        state.is_tool_window_open(ToolWindowKind::Generator),
                    )
                    .on_hover_text("打开载荷生成窗口")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Generator));
                    }

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Shield,
                        if narrow { "流量" } else { "流量配置" },
                        state.is_tool_window_open(ToolWindowKind::Profiles),
                    )
                    .on_hover_text("管理 C2Profile 流量配置")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Profiles));
                    }

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Plugin,
                        "MCP",
                        state.is_tool_window_open(ToolWindowKind::Mcp),
                    )
                    .on_hover_text("管理 MCP 工具与只读策略")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Mcp));
                    }

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Layers,
                        if narrow { "插件" } else { "插件管理" },
                        state.is_tool_window_open(ToolWindowKind::Plugins),
                    )
                    .on_hover_text("管理运行时族插件与热加载外部插件")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::Plugins));
                    }

                    if icon_text_button(
                        ui,
                        &palette,
                        IconKind::Audit,
                        "审计",
                        state.is_tool_window_open(ToolWindowKind::AuditTasks),
                    )
                    .on_hover_text("打开全局审计中心")
                    .clicked()
                    {
                        state.emit_event(UiEvent::OpenTool(ToolWindowKind::AuditTasks));
                    }

                    let total_shells = state.shells.len();
                    let mut online_count = 0usize;
                    let mut offline_count = 0usize;
                    let mut unknown_count = 0usize;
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

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let next_theme = state.theme.toggle();
                        let (theme_icon, theme_tip) = if state.theme.is_dark() {
                            (IconKind::Sun, "切换浅色主题")
                        } else {
                            (IconKind::Moon, "切换深色主题")
                        };
                        if icon_button(ui, &palette, theme_icon, 14.0, theme_tip).clicked() {
                            state.emit_event(UiEvent::SetTheme(next_theme));
                        }

                        if icon_button(ui, &palette, IconKind::Refresh, 14.0, "刷新目标列表 (F5)")
                            .clicked()
                        {
                            state.emit_event(UiEvent::RefreshShells);
                            state.emit_event(UiEvent::RefreshTasks);
                            state.emit_event(UiEvent::RefreshHealth);
                        }

                        if !state.global_search.is_empty()
                            && icon_button(ui, &palette, IconKind::Close, 12.0, "清空过滤 (Esc)")
                                .clicked()
                        {
                            state.global_search.clear();
                        }

                        let active_filter = home_status_filter(state);
                        let combo_w = match active_filter {
                            HomeStatusFilter::All => 84.0,
                            HomeStatusFilter::Unknown => 76.0,
                            HomeStatusFilter::Online | HomeStatusFilter::Offline => 66.0,
                        };
                        let target_search_w = (avail_w * 0.22).clamp(150.0, 240.0);
                        let search_w =
                            target_search_w.min((ui.available_width() - combo_w - 8.0).max(88.0));

                        let search_id = egui::Id::new(GLOBAL_SEARCH_ID);
                        let had_focus_before = ui.memory(|m| m.has_focus(search_id));

                        let search_edit = ui.add_sized(
                            Vec2::new(search_w, metrics::CONTROL_H),
                            egui::TextEdit::singleline(&mut state.global_search)
                                .id(search_id)
                                .vertical_align(Align::Center)
                                .hint_text("过滤目标 (Ctrl+F)..."),
                        );
                        let mut esc_handled = false;
                        if (had_focus_before || search_edit.lost_focus())
                            && ui.input_mut(|i| {
                                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                            })
                        {
                            state.global_search.clear();
                            ui.memory_mut(|m| m.surrender_focus(search_id));
                            esc_handled = true;
                        }
                        if state.focus_search_requested {
                            search_edit.request_focus();
                            state.focus_search_requested = false;
                        }
                        if !esc_handled
                            && had_focus_before
                            && (search_edit.lost_focus() || search_edit.has_focus())
                            && ui.input_mut(|i| {
                                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            })
                        {
                            let q = state.global_search.trim().to_ascii_lowercase();
                            if !q.is_empty() {
                                if let Some(shell) = state.shells.iter().find(|s| {
                                    let conn = state
                                        .shell_states
                                        .get(&s.id)
                                        .unwrap_or(&TargetConnState::Unknown);
                                    active_filter.matches(conn)
                                        && (s.remark.to_ascii_lowercase().contains(&q)
                                            || s.url.to_ascii_lowercase().contains(&q)
                                            || s.runtime.as_str().contains(&q))
                                }) {
                                    state.emit_event(UiEvent::OpenWorkbench {
                                        shell_id: shell.id.clone(),
                                        tab: None,
                                    });
                                }
                            }
                        }

                        let mut next_filter = active_filter;
                        let filter_tip = match active_filter {
                            HomeStatusFilter::All => "按连通状态快速筛选目标".to_string(),
                            other => format!("当前状态筛选: {}（点击切换）", other.label()),
                        };
                        ui.allocate_ui_with_layout(
                            Vec2::new(combo_w, metrics::CONTROL_H),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                let selected_label = match active_filter {
                                    HomeStatusFilter::All => RichText::new("全部状态")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_primary),
                                    HomeStatusFilter::Online => RichText::new("在线")
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.success),
                                    HomeStatusFilter::Offline => RichText::new("离线")
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.danger),
                                    HomeStatusFilter::Unknown => RichText::new("未检测")
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.accent_text),
                                };
                                let combo = egui::ComboBox::from_id_salt("topbar_status_filter")
                                    .width(combo_w)
                                    .selected_text(selected_label)
                                    .show_ui(ui, |ui| {
                                        ui.set_min_width(116.0);
                                        for &opt in HomeStatusFilter::ALL {
                                            let count = match opt {
                                                HomeStatusFilter::All => total_shells,
                                                HomeStatusFilter::Online => online_count,
                                                HomeStatusFilter::Offline => offline_count,
                                                HomeStatusFilter::Unknown => unknown_count,
                                            };
                                            ui.selectable_value(
                                                &mut next_filter,
                                                opt,
                                                RichText::new(format!("{} ({count})", opt.label()))
                                                    .size(metrics::FONT_SM),
                                            );
                                        }
                                    });
                                combo.response.on_hover_text(filter_tip);
                            },
                        );
                        if next_filter != active_filter {
                            set_home_status_filter(state, next_filter);
                        }
                    });
                },
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendHandle, BasicInfo, PublicShellProfile, ShellProfile};

    #[test]
    fn home_status_filter_roundtrip_and_matching() {
        let backend = BackendHandle::new_in_memory().expect("in-memory");
        let mut state = DesktopAppState::new(backend);
        assert_eq!(home_status_filter(&state), HomeStatusFilter::All);

        set_home_status_filter(&mut state, HomeStatusFilter::Online);
        assert_eq!(home_status_filter(&state), HomeStatusFilter::Online);

        let online = TargetConnState::Online {
            info: BasicInfo {
                os: String::new(),
                user: String::new(),
                arch: String::new(),
                hostname: String::new(),
            },
            latency_ms: Some(12),
            checked_at_ms: 1,
        };
        let offline = TargetConnState::Offline {
            error: "timeout".to_string(),
            checked_at_ms: 2,
        };
        assert!(HomeStatusFilter::All.matches(&online));
        assert!(HomeStatusFilter::All.matches(&offline));
        assert!(HomeStatusFilter::All.matches(&TargetConnState::Unknown));
        assert!(HomeStatusFilter::Online.matches(&online));
        assert!(!HomeStatusFilter::Online.matches(&offline));
        assert!(HomeStatusFilter::Offline.matches(&offline));
        assert!(!HomeStatusFilter::Offline.matches(&online));
        assert!(HomeStatusFilter::Unknown.matches(&TargetConnState::Unknown));
        assert!(HomeStatusFilter::Unknown.matches(&TargetConnState::Testing));
        assert!(!HomeStatusFilter::Unknown.matches(&online));
    }

    #[test]
    fn search_enter_requires_focus_and_esc_clears_and_surrenders_focus() {
        let backend = BackendHandle::new_in_memory().expect("in-memory");
        let mut state = DesktopAppState::new(backend);
        let profile = ShellProfile {
            id: "s1".to_string(),
            remark: "prod-api".to_string(),
            url: "http://127.0.0.1:8080/api.jsp".to_string(),
            ..ShellProfile::default()
        };
        state
            .shells
            .push(PublicShellProfile::from_profile(&profile));
        state.global_search = "prod".to_string();

        let ctx = egui::Context::default();
        let enter_input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };

        // Stray Enter while search input is unfocused must NOT open any target.
        let _ = ctx.run(enter_input.clone(), |ctx| {
            render(ctx, &mut state);
            egui::CentralPanel::default().show(ctx, |_| {});
        });
        assert!(state.drain_events().is_empty());

        // Focus search input on frame 1, then hit Enter on frame 2 -> opens matched target once.
        state.focus_search_requested = true;
        let _ = ctx.run(Default::default(), |ctx| {
            render(ctx, &mut state);
            egui::CentralPanel::default().show(ctx, |_| {});
        });
        let _ = ctx.run(enter_input, |ctx| {
            render(ctx, &mut state);
            egui::CentralPanel::default().show(ctx, |_| {});
        });
        let events = state.drain_events();
        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0],
            UiEvent::OpenWorkbench { shell_id, tab: None } if shell_id == "s1"
        ));

        // Re-focus search input and press Esc -> clears search text and surrenders focus.
        state.global_search = "prod".to_string();
        state.focus_search_requested = true;
        let _ = ctx.run(Default::default(), |ctx| {
            render(ctx, &mut state);
            egui::CentralPanel::default().show(ctx, |_| {});
        });
        let esc_input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = ctx.run(esc_input, |ctx| {
            render(ctx, &mut state);
            egui::CentralPanel::default().show(ctx, |_| {});
        });
        assert!(state.global_search.is_empty());
        assert!(!ctx.memory(|m| m.has_focus(egui::Id::new(GLOBAL_SEARCH_ID))));
    }
}
