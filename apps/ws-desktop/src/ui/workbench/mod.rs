//! Target Workbench:
//! Slim `30px` (`TOOLBAR_H`) target header bar + ONE `30px` (`TAB_H_PRIMARY`) top horizontal
//! `border-card` tab strip
//! (`基础信息 | 命令执行 | 交互终端 | 文件管理 | 数据库 | 网络相关 | 进程管理 | 后渗透 | 审计与笔记`)
//! mapping all 21 `WorkbenchTab` routes cleanly with ZERO nested `SidePanel` or left icon rail.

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
    Align, Color32, FontId, Frame, Key, Layout, Margin, Modifiers, RichText, Stroke, Ui, Vec2,
};

use crate::ui::components::{
    centered_empty_state, danger_button, hline, secondary_button, sidebar_nav_item, status_badge,
    target_status_dot, vline, BadgeTone, IconKind,
};
use crate::ui::state::{DesktopAppState, TargetConnState, UiEvent, WorkbenchTab};
use crate::ui::theme::{metrics, semibold_font_for, Palette};
use crate::ui::workbench::common::{
    split_two_panes_resizable, wb_border_card_tab, wb_sub_tab_button, SplitPaneSpec,
};

#[cfg(test)]
mod tests;

/// 9 domain-native top horizontal workbench groups.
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
            Self::TaskManager => Some("Ctrl+7"),
            Self::PostExHub => Some("Ctrl+8"),
            Self::AuditAndNote => Some("Ctrl+9"),
        }
    }

    fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let idx = Self::ALL.iter().position(|&g| g == self).unwrap_or(0) as isize;
        let next_idx = (idx + delta).rem_euclid(len) as usize;
        Self::ALL[next_idx]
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
            | WorkbenchTab::ReflectiveDll
            | WorkbenchTab::ShellcodeLoader
            | WorkbenchTab::PotatoTool
            | WorkbenchTab::Mimikatz
            | WorkbenchTab::NetRecon
            | WorkbenchTab::Useradd => Self::PostExHub,
            WorkbenchTab::Audit | WorkbenchTab::Note => Self::AuditAndNote,
        }
    }
}

const NETWORK_SUB_TABS: &[(WorkbenchTab, &str)] = &[
    (WorkbenchTab::Repeater, "HTTP 重放"),
    (WorkbenchTab::Network, "网络诊断"),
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
    (WorkbenchTab::ShellcodeLoader, "Shellcode 加载"),
    (WorkbenchTab::PotatoTool, "土豆提权"),
    (WorkbenchTab::Mimikatz, "Mimikatz"),
    (WorkbenchTab::NetRecon, "内网信息获取"),
    (WorkbenchTab::Useradd, "useradd"),
];

const POSTEX_DOTNET_ORDER: &[(WorkbenchTab, &str)] = &[
    (WorkbenchTab::CSharpTools, "C# 工具"),
    (WorkbenchTab::CodeRunner, "代码执行"),
    (WorkbenchTab::BofLoader, "BOF 加载"),
    (WorkbenchTab::ReflectiveDll, "反射 DLL"),
    (WorkbenchTab::ShellcodeLoader, "Shellcode 加载"),
    (WorkbenchTab::MemorySpider, "内存凭据"),
    (WorkbenchTab::MemshellInjector, "内存马注入"),
    (WorkbenchTab::JavaTools, "Java 工具"),
    (WorkbenchTab::JvmChildProcess, "JVM 子进程"),
    (WorkbenchTab::PotatoTool, "土豆提权"),
    (WorkbenchTab::Mimikatz, "Mimikatz"),
    (WorkbenchTab::NetRecon, "内网信息获取"),
    (WorkbenchTab::Useradd, "useradd"),
];

const POSTEX_DEFAULT_ORDER: &[(WorkbenchTab, &str)] = &[
    (WorkbenchTab::CodeRunner, "代码执行"),
    (WorkbenchTab::BofLoader, "BOF 加载"),
    (WorkbenchTab::ReflectiveDll, "反射 DLL"),
    (WorkbenchTab::ShellcodeLoader, "Shellcode 加载"),
    (WorkbenchTab::MemshellInjector, "内存马注入"),
    (WorkbenchTab::MemorySpider, "内存凭据"),
    (WorkbenchTab::JavaTools, "Java 工具"),
    (WorkbenchTab::JvmChildProcess, "JVM 子进程"),
    (WorkbenchTab::CSharpTools, "C# 工具"),
    (WorkbenchTab::PotatoTool, "土豆提权"),
    (WorkbenchTab::Mimikatz, "Mimikatz"),
    (WorkbenchTab::NetRecon, "内网信息获取"),
    (WorkbenchTab::Useradd, "useradd"),
];

const GROUP_SHORTCUT_KEYS: [(Key, TopWorkbenchGroup); 9] = [
    (Key::Num1, TopWorkbenchGroup::BaseInfo),
    (Key::Num2, TopWorkbenchGroup::CmdExec),
    (Key::Num3, TopWorkbenchGroup::InteractiveShell),
    (Key::Num4, TopWorkbenchGroup::FileManager),
    (Key::Num5, TopWorkbenchGroup::Database),
    (Key::Num6, TopWorkbenchGroup::NetworkSuite),
    (Key::Num7, TopWorkbenchGroup::TaskManager),
    (Key::Num8, TopWorkbenchGroup::PostExHub),
    (Key::Num9, TopWorkbenchGroup::AuditAndNote),
];

fn postex_items_for_runtime(runtime_lower: &str) -> Vec<(WorkbenchTab, &'static str)> {
    if runtime_lower.contains("java") || runtime_lower.contains("jsp") {
        POSTEX_JAVA_ORDER.to_vec()
    } else if runtime_lower.contains("dotnet")
        || runtime_lower.contains("net_framework")
        || runtime_lower.contains("netframework")
        || runtime_lower.contains("csharp")
        || runtime_lower.contains("aspx")
    {
        // .NET targets use the C# runtime modules; JVM-only tools (classloader / jvm child
        // process) do not apply there. The memshell tab is runtime-aware (Java Filter vs .NET VPP).
        POSTEX_DOTNET_ORDER
            .iter()
            .copied()
            .filter(|(tab, _)| !matches!(tab, WorkbenchTab::JvmChildProcess))
            .map(|(tab, label)| {
                if tab == WorkbenchTab::JavaTools {
                    (tab, "屏幕/杀软")
                } else {
                    (tab, label)
                }
            })
            .collect()
    } else {
        POSTEX_DEFAULT_ORDER.to_vec()
    }
}

fn consume_primary_shortcut(input: &mut egui::InputState, with_shift: bool, key: Key) -> bool {
    let shift = if with_shift {
        Modifiers::SHIFT
    } else {
        Modifiers::NONE
    };
    input.consume_key(Modifiers::COMMAND | shift, key)
        || input.consume_key(Modifiers::CTRL | shift, key)
}

fn format_host_identity(user: &str, hostname: &str) -> Option<String> {
    let u = user.trim();
    let h = hostname.trim();
    match (!u.is_empty(), !h.is_empty()) {
        (true, true) => Some(format!("{u}@{h}")),
        (true, false) => Some(u.to_string()),
        (false, true) => Some(h.to_string()),
        (false, false) => None,
    }
}

fn measure_button_width(ui: &Ui, text: &str, font: FontId, color: Color32) -> f32 {
    let text_w = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, color).size().x);
    text_w + ui.spacing().button_padding.x * 2.0 + metrics::STROKE_UI * 2.0 + 2.0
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
        if centered_empty_state(
            ui,
            &palette,
            Some(IconKind::Alert),
            "目标已不存在",
            "该目标可能已被删除，请关闭当前工作台窗口。",
            Some("关闭窗口"),
        ) {
            state.emit_event(UiEvent::CloseShellSession(shell_id.to_string()));
        }
        return;
    };

    if let Some(target_tab) = common::take_tab_switch(state, shell_id) {
        *active_tab = target_tab;
        let nav = state
            .workbench_store
            .get_or_default::<WorkbenchNavMemory>(shell_id);
        nav.record(target_tab);
    }

    let runtime_lower = format!("{:?}", shell.runtime).to_ascii_lowercase();

    // Single source of truth for Window 2 workbench shortcuts (Ctrl+1..=9, Ctrl+Tab, Ctrl+Shift+Tab, F5).
    let popup_open = ui.ctx().memory(|m| m.any_popup_open());
    if !popup_open {
        let current_group = TopWorkbenchGroup::from_tab(*active_tab);
        let (shortcut_group, press_f5) = ui.ctx().input_mut(|i| {
            let mut target_group = None;
            for (key, group) in GROUP_SHORTCUT_KEYS {
                if consume_primary_shortcut(i, false, key) {
                    target_group = Some(group);
                    break;
                }
            }
            if target_group.is_none() {
                if consume_primary_shortcut(i, true, Key::Tab) {
                    target_group = Some(current_group.step(-1));
                } else if consume_primary_shortcut(i, false, Key::Tab) {
                    target_group = Some(current_group.step(1));
                }
            }
            let f5 = i.consume_key(Modifiers::NONE, Key::F5);
            (target_group, f5)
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

    // 1. Slim 30px (TOOLBAR_H) Target Header Bar
    render_target_header(ui, shell_id, &shell, &runtime_lower, active_tab, state);
    hline(ui, &palette);

    // 2. ONE 30px (TAB_H_PRIMARY) Top Horizontal border-card Tab Bar
    let mut clicked_group: Option<TopWorkbenchGroup> = None;
    Frame::NONE
        .fill(palette.bg_base)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_height(metrics::TAB_H_PRIMARY);
            let strip_rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(strip_rect.left(), strip_rect.bottom() - 0.5),
                    egui::pos2(strip_rect.right(), strip_rect.bottom() - 0.5),
                ],
                Stroke::new(metrics::STROKE_UI, palette.border),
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

    if let Some(group) = clicked_group.filter(|&g| g != active_group) {
        let nav = state
            .workbench_store
            .get_or_default::<WorkbenchNavMemory>(shell_id);
        *active_tab = nav.resolve_group(group, &runtime_lower);
        nav.record(*active_tab);
        state.record_domain_tab(shell_id, *active_tab);
    }

    let active_group = TopWorkbenchGroup::from_tab(*active_tab);

    // 3. Edge-to-Edge Main Workspace Body (with sub-tabs or minimal PostExHub sidebar for grouped tabs)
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

    if let Some(target_tab) = common::take_tab_switch(state, shell_id) {
        *active_tab = target_tab;
        ui.ctx().request_repaint();
    }
    {
        let nav = state
            .workbench_store
            .get_or_default::<WorkbenchNavMemory>(shell_id);
        nav.record(*active_tab);
    }
    state.record_domain_tab(shell_id, *active_tab);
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
    let tech_meta = if !shell.c2_profile.trim().is_empty() {
        format!("[{} · {}]", runtime_lower, shell.c2_profile.trim())
    } else {
        format!(
            "[{} · {} · {}]",
            runtime_lower, shell.payload, shell.cryption
        )
    };

    let (badge_text, badge_tone, host_identity, err_hover) = match &conn_state {
        TargetConnState::Online {
            info, latency_ms, ..
        } => {
            let host_part = format_host_identity(&info.user, &info.hostname);
            let text = match *latency_ms {
                Some(ms) if ms > 0 => format!("在线 {ms} ms"),
                _ => "在线".to_string(),
            };
            (text, BadgeTone::Success, host_part.clone(), host_part)
        }
        TargetConnState::Testing => ("检测中...".to_string(), BadgeTone::Warning, None, None),
        TargetConnState::Offline { error, .. } => (
            "离线".to_string(),
            BadgeTone::Danger,
            None,
            Some(error.clone()),
        ),
        TargetConnState::Unknown => ("未检测".to_string(), BadgeTone::Neutral, None, None),
    };

    let mut hover_lines = Vec::new();
    if !shell.remark.trim().is_empty() {
        hover_lines.push(shell.remark.trim().to_string());
    }
    hover_lines.push(shell.url.clone());
    if let Some(ident) = &host_identity {
        hover_lines.push(ident.clone());
    }
    hover_lines.push(tech_meta.clone());
    let full_hover = hover_lines.join("\n");

    let mut switch_target_id: Option<String> = None;
    let mut open_main_win = false;

    Frame::NONE
        .fill(palette.bg_elevated)
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_height(metrics::CONTROL_H);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

            ui.horizontal(|ui| {
                let spacing_x = ui.spacing().item_spacing.x;
                let avail_w = ui.available_width();
                let total_w = if avail_w.is_finite() {
                    avail_w.max(160.0)
                } else {
                    920.0
                };

                let regular_md = FontId::proportional(metrics::FONT_MD);
                let bold_md = semibold_font_for(ui, metrics::FONT_MD);
                let regular_sm = FontId::proportional(metrics::FONT_SM);
                let badge_font = semibold_font_for(ui, metrics::FONT_XS);

                let close_label = if is_online { "断开" } else { "关闭" };
                let close_font = if is_online {
                    bold_md
                } else {
                    regular_md.clone()
                };
                let right_actions_w =
                    measure_button_width(ui, "测试", regular_md.clone(), palette.text_primary)
                        + measure_button_width(
                            ui,
                            "刷新",
                            regular_md.clone(),
                            palette.text_primary,
                        )
                        + measure_button_width(ui, "编辑", regular_md, palette.text_primary)
                        + measure_button_width(ui, close_label, close_font, palette.text_primary)
                        + metrics::STROKE_UI
                        + spacing_x * 4.0
                        + 8.0;

                let left_budget = (total_w - right_actions_w - spacing_x).max(80.0);

                let badge_text_w = ui.fonts(|f| {
                    f.layout_no_wrap(badge_text.clone(), badge_font, palette.text_primary)
                        .size()
                        .x
                });
                let badge_w = badge_text_w + 10.0 + metrics::STROKE_UI * 2.0 + 4.0;

                let switcher_w = (ui.fonts(|f| {
                    f.layout_no_wrap("▼".to_string(), regular_sm.clone(), palette.text_muted)
                        .size()
                        .x
                }) + ui.spacing().button_padding.x * 2.0
                    + 4.0)
                    .max(24.0);

                let host_w = host_identity.as_ref().map_or(0.0, |ident| {
                    ui.fonts(|f| {
                        f.layout_no_wrap(ident.clone(), regular_sm.clone(), palette.text_muted)
                            .size()
                            .x
                    }) + spacing_x
                });

                let meta_w = ui.fonts(|f| {
                    f.layout_no_wrap(tech_meta.clone(), regular_sm, palette.text_muted)
                        .size()
                        .x
                }) + spacing_x;

                let dot_w = 10.0;
                let fixed_left_w = dot_w + switcher_w + badge_w + spacing_x * 3.0 + 4.0;
                let min_name_w = 110.0;
                let remaining_for_extras = (left_budget - fixed_left_w - min_name_w).max(0.0);

                let show_host =
                    host_identity.is_some() && host_w > 0.0 && host_w <= remaining_for_extras;
                let used_host_w = if show_host { host_w } else { 0.0 };
                let show_meta = meta_w <= (remaining_for_extras - used_host_w);
                let used_meta_w = if show_meta { meta_w } else { 0.0 };

                let name_max_w = (left_budget - fixed_left_w - used_host_w - used_meta_w).max(48.0);

                ui.allocate_ui_with_layout(
                    Vec2::new(left_budget, metrics::CONTROL_H),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                        target_status_dot(ui, &palette, &conn_state, 4.0);
                        ui.scope(|ui| {
                            ui.set_max_width(name_max_w);
                            let name_resp = ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&display_title)
                                            .font(semibold_font_for(ui, metrics::FONT_MD))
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
                        ui.menu_button(
                            RichText::new("▼")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                            |ui| {
                                ui.set_min_width(220.0);
                                if ui
                                    .button(
                                        RichText::new("返回主窗口 (Alt+0)")
                                            .font(semibold_font_for(ui, metrics::FONT_SM))
                                            .color(palette.text_primary),
                                    )
                                    .clicked()
                                {
                                    open_main_win = true;
                                    ui.close_menu();
                                }
                                ui.separator();
                                ui.label(
                                    RichText::new("切换目标")
                                        .font(semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.text_muted),
                                );
                                for other in &state.shells {
                                    let other_conn = state
                                        .shell_states
                                        .get(&other.id)
                                        .cloned()
                                        .unwrap_or_default();
                                    let lbl = if other.remark.trim().is_empty() {
                                        other.url.clone()
                                    } else {
                                        format!("{} ({})", other.remark.trim(), other.url)
                                    };
                                    let is_cur = other.id == shell_id;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                        target_status_dot(ui, &palette, &other_conn, 3.5);
                                        if ui.selectable_label(is_cur, lbl).clicked() {
                                            if !is_cur {
                                                switch_target_id = Some(other.id.clone());
                                            }
                                            ui.close_menu();
                                        }
                                    });
                                }
                            },
                        )
                        .response
                        .on_hover_text("切换目标或返回主窗口 (Alt+0)");
                        if let Some(ident) = host_identity.as_deref().filter(|_| show_host) {
                            ui.label(
                                RichText::new(ident)
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                        if show_meta {
                            ui.label(
                                RichText::new(&tech_meta)
                                    .size(metrics::FONT_SM)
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
                    ui.allocate_ui_with_layout(
                        Vec2::new(metrics::STROKE_UI, 16.0),
                        Layout::top_down(Align::Center),
                        |ui| {
                            vline(ui, &palette);
                        },
                    );
                    if secondary_button(ui, &palette, "编辑")
                        .on_hover_text("编辑当前目标配置")
                        .clicked()
                    {
                        state.emit_event(UiEvent::OpenEditShellModal(shell_id.to_string()));
                    }
                    if secondary_button(ui, &palette, "刷新")
                        .on_hover_text("刷新目标状态与当前视图数据 (F5)")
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
    palette: &Palette,
    items: &[(WorkbenchTab, &str)],
    active_tab: &mut WorkbenchTab,
) {
    Frame::NONE
        .fill(palette.bg_base)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_height(metrics::TAB_H_SUB);
            let rect = ui.max_rect();
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left(), rect.bottom() - 0.5),
                    egui::pos2(rect.right(), rect.bottom() - 0.5),
                ],
                Stroke::new(metrics::STROKE_UI, palette.border),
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
    let primary_count = 6usize.min(items.len());

    let avail_w = ui.available_width();
    let total_w = if avail_w.is_finite() {
        avail_w.max(16.0)
    } else {
        480.0
    };
    let usable_w = (total_w - 4.0).max(2.0);
    let min_left = 136.0_f32;
    let max_left = (usable_w - 240.0).clamp(min_left, 220.0);
    let min_right = (usable_w - max_left).max(120.0);
    let default_ratio = (metrics::SIDEBAR_NAV_W / usable_w).clamp(0.05, 0.95);

    let mut pane_state = (state, active_tab);
    split_two_panes_resizable(
        ui,
        &palette,
        SplitPaneSpec::new(
            egui::Id::new(("wb_postex_hub_split", shell_id)),
            default_ratio,
            min_left,
            min_right,
        ),
        &mut pane_state,
        |ui, (_state, active_tab), body_h| {
            Frame::NONE
                .fill(palette.bg_base)
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    let left_w = ui.available_width().max(1.0);
                    ui.set_min_size(Vec2::new(left_w, body_h));
                    ui.spacing_mut().item_spacing = Vec2::ZERO;

                    Frame::NONE
                        .fill(palette.bg_elevated)
                        .inner_margin(Margin::symmetric(10, 0))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width().max(1.0));
                            ui.set_height(metrics::SUB_BAR_H);
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.label(
                                    RichText::new("后渗透模块")
                                        .font(semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.text_muted),
                                );
                            });
                        });
                    hline(ui, &palette);

                    egui::ScrollArea::vertical()
                        .id_salt(("wb_postex_hub_scroll", shell_id))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            Frame::NONE
                                .inner_margin(Margin::symmetric(4, 4))
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                    for (idx, &(tab, label)) in items.iter().enumerate() {
                                        if idx == primary_count
                                            && primary_count > 0
                                            && primary_count < items.len()
                                        {
                                            ui.add_space(2.0);
                                            hline(ui, &palette);
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.add_space(10.0);
                                                ui.label(
                                                    RichText::new("其他运行时")
                                                        .size(metrics::FONT_XS)
                                                        .color(palette.text_muted),
                                                );
                                            });
                                            ui.add_space(2.0);
                                        }
                                        if sidebar_nav_item(
                                            ui,
                                            &palette,
                                            label,
                                            None,
                                            **active_tab == tab,
                                        )
                                        .clicked()
                                        {
                                            **active_tab = tab;
                                        }
                                    }
                                });
                        });
                });
        },
        |ui, (state, active_tab), body_h| {
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    let right_w = ui.available_width().max(1.0);
                    ui.set_min_size(Vec2::new(right_w, body_h));
                    render_active_module(ui, shell_id, **active_tab, state);
                });
        },
    );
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
        WorkbenchTab::ShellcodeLoader => post_ex::render_shellcode(ui, shell_id, state),
        WorkbenchTab::MemshellInjector => post_ex::render_memshell_injector(ui, shell_id, state),
        WorkbenchTab::MemorySpider => post_ex::render_memory_spider(ui, shell_id, state),
        WorkbenchTab::PotatoTool => post_ex::render_potato(ui, shell_id, state),
        WorkbenchTab::Mimikatz => post_ex::render_mimikatz(ui, shell_id, state),
        WorkbenchTab::NetRecon => post_ex::render_netrecon(ui, shell_id, state),
        WorkbenchTab::Useradd => post_ex::render_useradd(ui, shell_id, state),
        WorkbenchTab::Audit => audit::render(ui, shell_id, state),
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;
    use crate::backend::{BackendHandle, PublicShellProfile, ShellProfile};
    use crate::ui::theme::ThemeMode;

    fn collect_visible_texts(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        out: &mut Vec<(String, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                let rect = t.visual_bounding_rect().intersect(clip);
                if rect.width() > 0.0 && rect.height() > 0.0 {
                    out.push((t.galley.text().to_string(), rect));
                }
            }
            egui::epaint::Shape::Vec(items) => {
                for s in items {
                    collect_visible_texts(s, clip, out);
                }
            }
            _ => {}
        }
    }

    fn run_workbench_frame(
        ctx: &egui::Context,
        size: Vec2,
        key_event: Option<(Key, Modifiers)>,
        shell_id: &str,
        active: &mut WorkbenchTab,
        state: &mut DesktopAppState,
    ) -> Vec<(String, egui::Rect)> {
        let events = key_event
            .map(|(key, modifiers)| {
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }]
            })
            .unwrap_or_default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render(ui, shell_id, active, state);
                });
            },
        );
        let mut texts = Vec::new();
        for clipped in &full.shapes {
            collect_visible_texts(&clipped.shape, clipped.clip_rect, &mut texts);
        }
        texts
    }

    #[test]
    fn workbench_ctrl_7_to_9_and_narrow_800px_show_all_9_tabs() {
        assert_eq!(
            format_host_identity("root", "web-01").as_deref(),
            Some("root@web-01")
        );
        assert_eq!(format_host_identity("root", "").as_deref(), Some("root"));
        assert_eq!(
            format_host_identity("", "web-01").as_deref(),
            Some("web-01")
        );
        assert_eq!(format_host_identity("", ""), None);
        assert_eq!(format_host_identity("  ", " "), None);

        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        let shell_id = "wb-phase3-shell";
        let profile = ShellProfile {
            id: shell_id.to_string(),
            remark: "核心目标".to_string(),
            url: "http://127.0.0.1:8080/app/index.jsp".to_string(),
            ..ShellProfile::default()
        };
        state
            .shells
            .push(PublicShellProfile::from_profile(&profile));
        state.mark_shell_online(shell_id, None, Some(33));

        let ctx = egui::Context::default();
        let mut active = WorkbenchTab::BaseInfo;

        let _ = run_workbench_frame(
            &ctx,
            egui::vec2(1280.0, 800.0),
            Some((Key::Num7, Modifiers::CTRL)),
            shell_id,
            &mut active,
            &mut state,
        );
        assert_eq!(
            TopWorkbenchGroup::from_tab(active),
            TopWorkbenchGroup::TaskManager
        );

        let _ = run_workbench_frame(
            &ctx,
            egui::vec2(1280.0, 800.0),
            Some((Key::Num8, Modifiers::CTRL)),
            shell_id,
            &mut active,
            &mut state,
        );
        assert_eq!(
            TopWorkbenchGroup::from_tab(active),
            TopWorkbenchGroup::PostExHub
        );

        let _ = run_workbench_frame(
            &ctx,
            egui::vec2(1280.0, 800.0),
            Some((Key::Num9, Modifiers::CTRL)),
            shell_id,
            &mut active,
            &mut state,
        );
        assert_eq!(
            TopWorkbenchGroup::from_tab(active),
            TopWorkbenchGroup::AuditAndNote
        );

        // Ctrl+Tab cycles forward cleanly through all 9 groups (AuditAndNote -> BaseInfo -> ... -> AuditAndNote).
        for &expected in TopWorkbenchGroup::ALL {
            let _ = run_workbench_frame(
                &ctx,
                egui::vec2(1280.0, 800.0),
                Some((Key::Tab, Modifiers::CTRL)),
                shell_id,
                &mut active,
                &mut state,
            );
            assert_eq!(
                TopWorkbenchGroup::from_tab(active),
                expected,
                "Ctrl+Tab should advance to {expected:?}"
            );
        }

        // Ctrl+Shift+Tab cycles backward cleanly through all 9 groups.
        let mut rev_expected: Vec<TopWorkbenchGroup> = TopWorkbenchGroup::ALL
            .iter()
            .copied()
            .rev()
            .skip(1)
            .collect();
        rev_expected.push(TopWorkbenchGroup::AuditAndNote);
        for expected in rev_expected {
            let _ = run_workbench_frame(
                &ctx,
                egui::vec2(1280.0, 800.0),
                Some((Key::Tab, Modifiers::CTRL | Modifiers::SHIFT)),
                shell_id,
                &mut active,
                &mut state,
            );
            assert_eq!(
                TopWorkbenchGroup::from_tab(active),
                expected,
                "Ctrl+Shift+Tab should step back to {expected:?}"
            );
        }

        // Verify WorkbenchRefreshFlag.switch_tab switches tab and syncs WorkbenchNavMemory.
        common::request_tab_switch(&mut state, shell_id, WorkbenchTab::PortForward);
        let _ = run_workbench_frame(
            &ctx,
            egui::vec2(1280.0, 800.0),
            None,
            shell_id,
            &mut active,
            &mut state,
        );
        assert_eq!(active, WorkbenchTab::PortForward);
        let _ = run_workbench_frame(
            &ctx,
            egui::vec2(1280.0, 800.0),
            Some((Key::Num1, Modifiers::CTRL)),
            shell_id,
            &mut active,
            &mut state,
        );
        assert_eq!(active, WorkbenchTab::BaseInfo);
        let _ = run_workbench_frame(
            &ctx,
            egui::vec2(1280.0, 800.0),
            Some((Key::Num6, Modifiers::CTRL)),
            shell_id,
            &mut active,
            &mut state,
        );
        assert_eq!(active, WorkbenchTab::PortForward);

        // Narrow 800x600 Dark & Light render all 9 top-bar labels and PostExHub without panic.
        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            state.theme = theme;
            active = WorkbenchTab::BofLoader;
            let texts = run_workbench_frame(
                &ctx,
                egui::vec2(800.0, 600.0),
                None,
                shell_id,
                &mut active,
                &mut state,
            );
            for group in TopWorkbenchGroup::ALL {
                assert!(
                    texts.iter().any(|(t, _)| t == group.label()),
                    "800x600 {theme:?} must render top tab {:?}",
                    group.label()
                );
            }
            assert!(
                texts.iter().any(|(t, _)| t == "后渗透模块"),
                "800x600 {theme:?} PostExHub must render heading"
            );
            assert!(
                texts.iter().any(|(t, _)| t == "BOF 加载"),
                "800x600 {theme:?} PostExHub must render BOF 加载"
            );
            assert!(
                texts.iter().any(|(t, _)| t == "Shellcode 加载"),
                "800x600 {theme:?} PostExHub must render Shellcode 加载"
            );
        }
    }
}
