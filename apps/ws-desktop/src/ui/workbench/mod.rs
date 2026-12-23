//! Target Workbench:
//! Slim `32px` target header bar + ONE `34px` top horizontal `border-card` tab strip
//! (`基础信息 | 命令执行 | 交互终端 | 文件管理 | 数据库 | 网络相关 | 进程管理 | 后渗透 | 审计与笔记`)
//! mapping all 20 `WorkbenchTab` routes cleanly with ZERO VSCode/IDEA left rail.

pub mod audit;
pub mod base_info;
pub mod cmd_exec;
pub mod code_runner;
pub mod common;
pub mod database;
pub mod file_manager;
pub mod interactive_shell;
pub mod network;
pub mod note;
pub mod port_forward;
pub mod post_ex;
pub mod repeater;
pub mod runtime_tools;
pub mod task_manager;
pub mod tunnels;

use egui::{
    Align, CornerRadius, FontId, Frame, Key, Layout, Margin, Rect, RichText, Stroke, Ui, Vec2,
};

use crate::ui::components::{
    danger_button, empty_state_with_action, hline, secondary_button, status_badge,
    target_status_dot, BadgeTone,
};
use crate::ui::state::{DesktopAppState, TargetConnState, UiEvent, WorkbenchTab};
use crate::ui::workbench::common::{wb_border_card_tab, wb_sub_tab_button};

#[cfg(test)]
mod tests;

/// 10 domain-native top horizontal tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopWorkbenchGroup {
    BaseInfo,
    CmdExec,
    InteractiveShell,
    FileManager,
    Database,
    NetworkSuite,
    TaskManager,
    PostExHub,
    AuditAndNote,
}

impl TopWorkbenchGroup {
    pub const ALL: &'static [TopWorkbenchGroup] = &[
        TopWorkbenchGroup::BaseInfo,
        TopWorkbenchGroup::CmdExec,
        TopWorkbenchGroup::InteractiveShell,
        TopWorkbenchGroup::FileManager,
        TopWorkbenchGroup::Database,
        TopWorkbenchGroup::NetworkSuite,
        TopWorkbenchGroup::TaskManager,
        TopWorkbenchGroup::PostExHub,
        TopWorkbenchGroup::AuditAndNote,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::BaseInfo => "基础信息",
            Self::CmdExec => "命令执行",
            Self::InteractiveShell => "交互终端",
            Self::FileManager => "文件管理",
            Self::Database => "数据库",
            Self::NetworkSuite => "网络相关",
            Self::TaskManager => "进程管理",
            Self::PostExHub => "后渗透",
            Self::AuditAndNote => "审计与笔记",
        }
    }

    pub fn shortcut_hint(self) -> Option<&'static str> {
        match self {
            Self::BaseInfo => Some("Ctrl+1"),
            Self::CmdExec => Some("Ctrl+2"),
            Self::InteractiveShell => Some("Ctrl+3"),
            Self::FileManager => Some("Ctrl+4"),
            Self::Database => Some("Ctrl+5"),
            Self::NetworkSuite => Some("Ctrl+6"),
            _ => None,
        }
    }

    /// Map every single one of the 21 `WorkbenchTab` routes cleanly to its top tab group.
    pub fn from_tab(tab: WorkbenchTab) -> Self {
        match tab {
            WorkbenchTab::BaseInfo => Self::BaseInfo,
            WorkbenchTab::CmdExec => Self::CmdExec,
            WorkbenchTab::InteractiveShell => Self::InteractiveShell,
            WorkbenchTab::FileManager => Self::FileManager,
            WorkbenchTab::Database => Self::Database,
            WorkbenchTab::Repeater
            | WorkbenchTab::Network
            | WorkbenchTab::PortForward
            | WorkbenchTab::Tunnels => Self::NetworkSuite,
            WorkbenchTab::TaskManager => Self::TaskManager,
            WorkbenchTab::CodeRunner
            | WorkbenchTab::JavaTools
            | WorkbenchTab::JvmChildProcess
            | WorkbenchTab::CSharpTools
            | WorkbenchTab::MemshellInjector
            | WorkbenchTab::MemorySpider
            | WorkbenchTab::BofLoader
            | WorkbenchTab::ReflectiveDll => Self::PostExHub,
            WorkbenchTab::Audit | WorkbenchTab::Note => Self::AuditAndNote,
        }
    }
}

const NETWORK_SUB_TABS: &[(WorkbenchTab, &str)] = &[
    (WorkbenchTab::Repeater, "HTTP 重放"),
    (WorkbenchTab::Network, "网络状态"),
    (WorkbenchTab::PortForward, "端口转发"),
    (WorkbenchTab::Tunnels, "隧道代理"),
];

const AUDIT_NOTE_SUB_TABS: &[(WorkbenchTab, &str)] = &[
    (WorkbenchTab::Audit, "操作审计"),
    (WorkbenchTab::Note, "目标笔记"),
];

const POSTEX_JAVA_ORDER: &[(WorkbenchTab, &str)] = &[
    (WorkbenchTab::CodeRunner, "代码执行"),
    (WorkbenchTab::JavaTools, "Java 工具"),
    (WorkbenchTab::JvmChildProcess, "JVM 子进程"),
    (WorkbenchTab::MemshellInjector, "内存马注入"),
    (WorkbenchTab::MemorySpider, "内存凭据"),
    (WorkbenchTab::CSharpTools, "C# 工具"),
    (WorkbenchTab::BofLoader, "BOF 加载"),
    (WorkbenchTab::ReflectiveDll, "反射 DLL"),
];

const POSTEX_DOTNET_ORDER: &[(WorkbenchTab, &str)] = &[
    (WorkbenchTab::CSharpTools, "C# 工具"),
    (WorkbenchTab::CodeRunner, "代码执行"),
    (WorkbenchTab::BofLoader, "BOF 加载"),
    (WorkbenchTab::ReflectiveDll, "反射 DLL"),
    (WorkbenchTab::MemorySpider, "内存凭据"),
    (WorkbenchTab::MemshellInjector, "内存马注入"),
    (WorkbenchTab::JavaTools, "Java 工具"),
    (WorkbenchTab::JvmChildProcess, "JVM 子进程"),
];

const POSTEX_DEFAULT_ORDER: &[(WorkbenchTab, &str)] = &[
    (WorkbenchTab::CodeRunner, "代码执行"),
    (WorkbenchTab::BofLoader, "BOF 加载"),
    (WorkbenchTab::ReflectiveDll, "反射 DLL"),
    (WorkbenchTab::MemshellInjector, "内存马注入"),
    (WorkbenchTab::MemorySpider, "内存凭据"),
    (WorkbenchTab::JavaTools, "Java 工具"),
    (WorkbenchTab::JvmChildProcess, "JVM 子进程"),
    (WorkbenchTab::CSharpTools, "C# 工具"),
];

fn postex_items_for_runtime(runtime_lower: &str) -> &'static [(WorkbenchTab, &'static str)] {
    if runtime_lower.contains("java") || runtime_lower.contains("jsp") {
        POSTEX_JAVA_ORDER
    } else if runtime_lower.contains("dotnet")
        || runtime_lower.contains("csharp")
        || runtime_lower.contains("aspx")
    {
        POSTEX_DOTNET_ORDER
    } else {
        POSTEX_DEFAULT_ORDER
    }
}

struct WorkbenchNavMemory {
    last_network: WorkbenchTab,
    last_postex: Option<WorkbenchTab>,
    last_audit_note: WorkbenchTab,
}

impl Default for WorkbenchNavMemory {
    fn default() -> Self {
        Self {
            last_network: WorkbenchTab::Repeater,
            last_postex: None,
            last_audit_note: WorkbenchTab::Audit,
        }
    }
}

impl WorkbenchNavMemory {
    fn record(&mut self, tab: WorkbenchTab) {
        match TopWorkbenchGroup::from_tab(tab) {
            TopWorkbenchGroup::NetworkSuite => self.last_network = tab,
            TopWorkbenchGroup::PostExHub => self.last_postex = Some(tab),
            TopWorkbenchGroup::AuditAndNote => self.last_audit_note = tab,
            _ => {}
        }
    }

    fn resolve_group(&self, group: TopWorkbenchGroup, runtime_lower: &str) -> WorkbenchTab {
        match group {
            TopWorkbenchGroup::BaseInfo => WorkbenchTab::BaseInfo,
            TopWorkbenchGroup::CmdExec => WorkbenchTab::CmdExec,
            TopWorkbenchGroup::InteractiveShell => WorkbenchTab::InteractiveShell,
            TopWorkbenchGroup::FileManager => WorkbenchTab::FileManager,
            TopWorkbenchGroup::Database => WorkbenchTab::Database,
            TopWorkbenchGroup::NetworkSuite => self.last_network,
            TopWorkbenchGroup::TaskManager => WorkbenchTab::TaskManager,
            TopWorkbenchGroup::PostExHub => self
                .last_postex
                .unwrap_or_else(|| postex_items_for_runtime(runtime_lower)[0].0),
            TopWorkbenchGroup::AuditAndNote => self.last_audit_note,
        }
    }
}

pub fn render(
    ui: &mut Ui,
    shell_id: &str,
    active_tab: &mut WorkbenchTab,
    state: &mut DesktopAppState,
) {
    let palette = state.palette();
    let shell_opt = state.find_shell(shell_id).cloned();

    let Some(shell) = shell_opt else {
        if empty_state_with_action(
            ui,
            &palette,
            "目标已不存在",
            "该目标可能已被删除，请关闭当前工作台窗口。",
            "关闭窗口",
        ) {
            state.emit_event(UiEvent::CloseShellSession(shell_id.to_string()));
        }
        return;
    };

    if let Some(target_tab) = common::take_tab_switch(state, shell_id) {
        *active_tab = target_tab;
    }

    let runtime_lower = format!("{:?}", shell.runtime).to_ascii_lowercase();

    // Keyboard shortcuts when text inputs are not focused
    if !ui.ctx().wants_keyboard_input() {
        let mut shortcut_group: Option<TopWorkbenchGroup> = None;
        let mut press_f5 = false;
        ui.input(|i| {
            if i.modifiers.command || i.modifiers.ctrl {
                if i.key_pressed(Key::Num1) {
                    shortcut_group = Some(TopWorkbenchGroup::BaseInfo);
                } else if i.key_pressed(Key::Num2) {
                    shortcut_group = Some(TopWorkbenchGroup::CmdExec);
                } else if i.key_pressed(Key::Num3) {
                    shortcut_group = Some(TopWorkbenchGroup::InteractiveShell);
                } else if i.key_pressed(Key::Num4) {
                    shortcut_group = Some(TopWorkbenchGroup::FileManager);
                } else if i.key_pressed(Key::Num5) {
                    shortcut_group = Some(TopWorkbenchGroup::Database);
                } else if i.key_pressed(Key::Num6) {
                    shortcut_group = Some(TopWorkbenchGroup::NetworkSuite);
                }
            }
            if i.key_pressed(Key::F5) {
                press_f5 = true;
            }
        });
        if let Some(grp) = shortcut_group {
            let nav = state
                .workbench_store
                .get_or_default::<WorkbenchNavMemory>(shell_id);
            *active_tab = nav.resolve_group(grp, &runtime_lower);
        }
        if press_f5 {
            common::request_tab_refresh(state, shell_id, *active_tab);
        }
    }

    {
        let nav = state
            .workbench_store
            .get_or_default::<WorkbenchNavMemory>(shell_id);
        nav.record(*active_tab);
    }
    state.record_domain_tab(shell_id, *active_tab);

    let active_group = TopWorkbenchGroup::from_tab(*active_tab);

    // Zero spacing on outer workbench frame so 1px hairlines sit flush edge-to-edge.
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    // 1. Slim 32px Target Header Bar
    render_target_header(ui, shell_id, &shell, &runtime_lower, active_tab, state);
    hline(ui, &palette);

    // 2. ONE 34px Top Horizontal border-card Tab Bar
    let mut clicked_group: Option<TopWorkbenchGroup> = None;
    Frame::NONE
        .fill(palette.bg_base)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_height(34.0);
            let strip_rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(strip_rect.left(), strip_rect.bottom() - 0.5),
                    egui::pos2(strip_rect.right(), strip_rect.bottom() - 0.5),
                ],
                Stroke::new(1.0_f32, palette.border),
            );
            egui::ScrollArea::horizontal()
                .id_salt(("wb_top_tabs_scroll", shell_id))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.horizontal(|ui| {
                        for &group in TopWorkbenchGroup::ALL {
                            if wb_border_card_tab(
                                ui,
                                &palette,
                                group.label(),
                                group == active_group,
                                group.shortcut_hint(),
                            )
                            .clicked()
                            {
                                clicked_group = Some(group);
                            }
                        }
                    });
                });
        });

    if let Some(group) = clicked_group {
        if group != active_group {
            let nav = state
                .workbench_store
                .get_or_default::<WorkbenchNavMemory>(shell_id);
            *active_tab = nav.resolve_group(group, &runtime_lower);
        }
    }

    let active_group = TopWorkbenchGroup::from_tab(*active_tab);

    // 3. Edge-to-Edge Main Workspace Body (with sub-tabs or PostExHub tree only for grouped tabs)
    egui::CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::ZERO),
        )
        .show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            match active_group {
                TopWorkbenchGroup::NetworkSuite => {
                    render_sub_tab_bar(ui, &palette, NETWORK_SUB_TABS, active_tab);
                    render_active_module(ui, shell_id, *active_tab, state);
                }
                TopWorkbenchGroup::AuditAndNote => {
                    render_sub_tab_bar(ui, &palette, AUDIT_NOTE_SUB_TABS, active_tab);
                    render_active_module(ui, shell_id, *active_tab, state);
                }
                TopWorkbenchGroup::PostExHub => {
                    render_postex_hub(ui, shell_id, &runtime_lower, active_tab, state);
                }
                _ => {
                    render_active_module(ui, shell_id, *active_tab, state);
                }
            }
        });
}

fn render_target_header(
    ui: &mut Ui,
    shell_id: &str,
    shell: &crate::backend::PublicShellProfile,
    runtime_lower: &str,
    active_tab: &mut WorkbenchTab,
    state: &mut DesktopAppState,
) {
    let palette = state.palette();
    let conn_state = state
        .shell_states
        .get(shell_id)
        .cloned()
        .unwrap_or_default();
    let is_online = matches!(conn_state, TargetConnState::Online { .. });

    let display_title = if shell.remark.trim().is_empty() {
        shell.url.clone()
    } else {
        format!("{} — {}", shell.remark.trim(), shell.url)
    };
    let tech_meta = format!(
        "[{} · {} · {}]",
        runtime_lower, shell.payload, shell.cryption
    );
    let full_hover = if shell.remark.trim().is_empty() {
        format!("{}\n{}", shell.url, tech_meta)
    } else {
        format!("{}\n{}\n{}", shell.remark.trim(), shell.url, tech_meta)
    };

    let (badge_text, badge_tone, err_hover) = match &conn_state {
        TargetConnState::Online {
            info, latency_ms, ..
        } => {
            let host_part = match (!info.user.is_empty(), !info.hostname.is_empty()) {
                (true, true) => Some(format!("{}@{}", info.user, info.hostname)),
                (true, false) => Some(info.user.clone()),
                (false, true) => Some(info.hostname.clone()),
                (false, false) => None,
            };
            let text = match *latency_ms {
                Some(ms) if ms > 0 => format!("在线 {ms} ms"),
                _ => "在线".to_string(),
            };
            (text, BadgeTone::Success, host_part)
        }
        TargetConnState::Testing => ("检测中...".to_string(), BadgeTone::Warning, None),
        TargetConnState::Offline { error, .. } => {
            ("离线".to_string(), BadgeTone::Danger, Some(error.clone()))
        }
        TargetConnState::Unknown => ("未检测".to_string(), BadgeTone::Neutral, None),
    };

    let mut switch_target_id: Option<String> = None;
    let mut open_main_win = false;

    Frame::NONE
        .fill(palette.bg_elevated)
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_height(26.0);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

            ui.horizontal(|ui| {
                let has_other_shells = state.shells.len() > 1;
                let right_actions_w = 216.0;
                let switcher_w = if has_other_shells { 22.0 } else { 0.0 };
                let left_budget = (ui.available_width() - right_actions_w - 8.0).max(160.0);
                let badge_w = (badge_text.chars().count() as f32 * 7.5 + 18.0).max(46.0);
                let meta_galley = ui.painter().layout_no_wrap(
                    tech_meta.clone(),
                    FontId::proportional(11.5),
                    palette.text_muted,
                );
                let show_meta = left_budget >= 360.0;
                let meta_w = if show_meta {
                    meta_galley.size().x + 10.0
                } else {
                    0.0
                };
                let name_max_w = (left_budget - badge_w - meta_w - switcher_w - 30.0).max(64.0);

                ui.allocate_ui_with_layout(
                    Vec2::new(left_budget, 26.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        target_status_dot(ui, &palette, &conn_state, 4.0);
                        ui.scope(|ui| {
                            ui.set_max_width(name_max_w);
                            let name_resp = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&display_title)
                                            .size(12.5)
                                            .strong()
                                            .color(palette.text_primary),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&full_hover);
                            name_resp.context_menu(|ui| {
                                if ui.button("复制目标地址").clicked() {
                                    state.emit_event(UiEvent::CopyText(shell.url.clone()));
                                    ui.close_menu();
                                }
                                if ui.button("返回目标列表").clicked() {
                                    open_main_win = true;
                                    ui.close_menu();
                                }
                            });
                        });
                        if has_other_shells {
                            ui.menu_button(
                                RichText::new("▼").size(11.0).color(palette.text_muted),
                                |ui| {
                                    ui.label(
                                        RichText::new("切换目标")
                                            .size(11.5)
                                            .strong()
                                            .color(palette.text_muted),
                                    );
                                    ui.separator();
                                    for other in &state.shells {
                                        let lbl = if other.remark.trim().is_empty() {
                                            other.url.clone()
                                        } else {
                                            format!("{} ({})", other.remark.trim(), other.url)
                                        };
                                        let is_cur = other.id == shell_id;
                                        if ui.selectable_label(is_cur, lbl).clicked() && !is_cur {
                                            switch_target_id = Some(other.id.clone());
                                            ui.close_menu();
                                        }
                                    }
                                },
                            )
                            .response
                            .on_hover_text("快速切换到其他目标工作台");
                        }
                        if show_meta {
                            ui.label(
                                RichText::new(&tech_meta)
                                    .size(11.5)
                                    .color(palette.text_muted),
                            );
                        }
                        let badge_scope = ui.scope(|ui| {
                            status_badge(ui, &palette, &badge_text, badge_tone);
                        });
                        if let Some(extra) = err_hover {
                            badge_scope
                                .response
                                .interact(egui::Sense::hover())
                                .on_hover_text(extra);
                        }
                    },
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if is_online {
                        if danger_button(ui, &palette, "断开")
                            .on_hover_text("断开当前目标会话并关闭工作台")
                            .clicked()
                        {
                            state.emit_event(UiEvent::CloseShellSession(shell_id.to_string()));
                        }
                    } else if secondary_button(ui, &palette, "关闭")
                        .on_hover_text("关闭当前目标工作台窗口")
                        .clicked()
                    {
                        state.emit_event(UiEvent::CloseShellSession(shell_id.to_string()));
                    }
                    if secondary_button(ui, &palette, "编辑")
                        .on_hover_text("编辑当前目标配置")
                        .clicked()
                    {
                        state.emit_event(UiEvent::OpenEditShellModal(shell_id.to_string()));
                    }
                    if secondary_button(ui, &palette, "刷新")
                        .on_hover_text("刷新当前模块 (F5)")
                        .clicked()
                    {
                        common::request_tab_refresh(state, shell_id, *active_tab);
                        state.emit_event(UiEvent::RefreshShells);
                    }
                    if secondary_button(ui, &palette, "测试")
                        .on_hover_text("测试当前目标连通性")
                        .clicked()
                    {
                        state.emit_event(UiEvent::OpenTestShellModal(shell_id.to_string()));
                    }
                });
            });
        });

    if let Some(other_id) = switch_target_id {
        state.emit_event(UiEvent::OpenWorkbench {
            shell_id: other_id,
            tab: Some(*active_tab),
        });
    }
    if open_main_win {
        state.emit_event(UiEvent::FocusMainWindow);
    }
}

fn render_sub_tab_bar(
    ui: &mut Ui,
    palette: &crate::ui::theme::Palette,
    items: &[(WorkbenchTab, &str)],
    active_tab: &mut WorkbenchTab,
) {
    Frame::NONE
        .fill(palette.bg_base)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_height(30.0);
            let rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left(), rect.bottom() - 0.5),
                    egui::pos2(rect.right(), rect.bottom() - 0.5),
                ],
                Stroke::new(1.0_f32, palette.border),
            );
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.horizontal(|ui| {
                for &(tab, label) in items {
                    if wb_sub_tab_button(ui, palette, label, *active_tab == tab).clicked() {
                        *active_tab = tab;
                    }
                }
            });
        });
}

fn render_postex_hub(
    ui: &mut Ui,
    shell_id: &str,
    runtime_lower: &str,
    active_tab: &mut WorkbenchTab,
    state: &mut DesktopAppState,
) {
    let palette = state.palette();
    let items = postex_items_for_runtime(runtime_lower);
    let mut picked: Option<WorkbenchTab> = None;

    egui::SidePanel::left(egui::Id::new(("wb_postex_hub_tree", shell_id)))
        .resizable(false)
        .exact_width(168.0)
        .show_separator_line(false)
        .frame(Frame::NONE.fill(palette.bg_base).inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            let panel_rect = ui.max_rect();
            ui.set_min_height(panel_rect.height().max(240.0));
            ui.spacing_mut().item_spacing = Vec2::ZERO;

            // Slim 30px header for the post-ex hub sidebar
            Frame::NONE
                .fill(palette.bg_elevated)
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new("后渗透模块")
                            .size(12.0)
                            .strong()
                            .color(palette.text_muted),
                    );
                });
            hline(ui, &palette);

            egui::ScrollArea::vertical()
                .id_salt(("wb_postex_hub_scroll", shell_id))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    for &(tab, label) in items {
                        let is_active = *active_tab == tab;
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(168.0, 28.0), egui::Sense::click());
                        if ui.is_rect_visible(rect) {
                            let p = ui.painter();
                            if is_active {
                                p.rect_filled(rect, CornerRadius::ZERO, palette.bg_selected);
                                p.rect_filled(
                                    Rect::from_min_max(
                                        rect.left_top(),
                                        egui::pos2(rect.left() + 2.5, rect.bottom()),
                                    ),
                                    CornerRadius::ZERO,
                                    palette.accent,
                                );
                            } else if resp.hovered() {
                                p.rect_filled(rect, CornerRadius::ZERO, palette.bg_hover);
                            }
                            let color = if is_active || resp.hovered() {
                                palette.text_primary
                            } else {
                                palette.text_muted
                            };
                            let font = FontId::proportional(if is_active { 12.5 } else { 12.0 });
                            let galley = p.layout_no_wrap(label.to_string(), font, color);
                            p.galley(
                                egui::pos2(
                                    rect.left() + 14.0,
                                    rect.center().y - galley.size().y * 0.5,
                                ),
                                galley,
                                color,
                            );
                        }
                        if resp.clicked() {
                            picked = Some(tab);
                        }
                    }
                });

            // Crisp 1px vertical hairline right border
            ui.painter().line_segment(
                [
                    egui::pos2(panel_rect.right() - 0.5, panel_rect.top()),
                    egui::pos2(panel_rect.right() - 0.5, panel_rect.bottom()),
                ],
                Stroke::new(1.0_f32, palette.border),
            );
        });

    if let Some(tab) = picked {
        *active_tab = tab;
    }

    egui::CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::ZERO),
        )
        .show_inside(ui, |ui| {
            render_active_module(ui, shell_id, *active_tab, state);
        });
}

fn render_active_module(
    ui: &mut Ui,
    shell_id: &str,
    active_tab: WorkbenchTab,
    state: &mut DesktopAppState,
) {
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
    match active_tab {
        WorkbenchTab::BaseInfo => base_info::render(ui, shell_id, state),
        WorkbenchTab::CmdExec => cmd_exec::render(ui, shell_id, state),
        WorkbenchTab::InteractiveShell => interactive_shell::render(ui, shell_id, state),
        WorkbenchTab::TaskManager => task_manager::render(ui, shell_id, state),
        WorkbenchTab::Note => note::render(ui, shell_id, state),
        WorkbenchTab::FileManager => file_manager::render(ui, shell_id, state),
        WorkbenchTab::Database => database::render(ui, shell_id, state),
        WorkbenchTab::Network => network::render(ui, shell_id, state),
        WorkbenchTab::Tunnels => tunnels::render(ui, shell_id, state),
        WorkbenchTab::PortForward => port_forward::render(ui, shell_id, state),
        WorkbenchTab::Repeater => repeater::render(ui, shell_id, state),
        WorkbenchTab::CodeRunner => code_runner::render(ui, shell_id, state),
        WorkbenchTab::JavaTools => runtime_tools::render_java(ui, shell_id, state),
        WorkbenchTab::JvmChildProcess => runtime_tools::render_jvm_process(ui, shell_id, state),
        WorkbenchTab::CSharpTools => runtime_tools::render_csharp(ui, shell_id, state),
        WorkbenchTab::BofLoader => post_ex::render_bof(ui, shell_id, state),
        WorkbenchTab::ReflectiveDll => post_ex::render_reflective_dll(ui, shell_id, state),
        WorkbenchTab::MemshellInjector => post_ex::render_memshell_injector(ui, shell_id, state),
        WorkbenchTab::MemorySpider => post_ex::render_memory_spider(ui, shell_id, state),
        WorkbenchTab::Audit => audit::render(ui, shell_id, state),
    }
}
