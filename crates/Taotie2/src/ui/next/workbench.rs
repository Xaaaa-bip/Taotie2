//! Target workbench window (Window 2+): header bar, 9-group top tabs, module body.

use cpui::Ui;

use crate::backend::PublicShellProfile;
use crate::ui::next::state::{DesktopAppState, TargetConnState, UiEvent, WorkbenchTab};
use crate::ui::next::theme::{metrics, Palette};

/// 9 domain-native top horizontal workbench groups (copied 1:1 from the egui layout).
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

    pub fn shortcut_hint(self) -> &'static str {
        match self {
            Self::BaseInfo => "Ctrl+1",
            Self::CmdExec => "Ctrl+2",
            Self::InteractiveShell => "Ctrl+3",
            Self::FileManager => "Ctrl+4",
            Self::Database => "Ctrl+5",
            Self::NetworkSuite => "Ctrl+6",
            Self::TaskManager => "Ctrl+7",
            Self::PostExHub => "Ctrl+8",
            Self::AuditAndNote => "Ctrl+9",
        }
    }

    /// Map every `WorkbenchTab` route to its top tab group.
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
            | WorkbenchTab::Useradd
            | WorkbenchTab::ExternalTools => Self::PostExHub,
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

/// Per-shell navigation memory for group switching (last tab per grouped bar).
#[derive(Default)]
struct WorkbenchNavMemory {
    last_network: Option<WorkbenchTab>,
    last_postex: Option<WorkbenchTab>,
    last_audit_note: Option<WorkbenchTab>,
}

impl WorkbenchNavMemory {
    fn record(&mut self, tab: WorkbenchTab) {
        match TopWorkbenchGroup::from_tab(tab) {
            TopWorkbenchGroup::NetworkSuite => self.last_network = Some(tab),
            TopWorkbenchGroup::PostExHub => self.last_postex = Some(tab),
            TopWorkbenchGroup::AuditAndNote => self.last_audit_note = Some(tab),
            _ => {}
        }
    }

    fn resolve_group(&self, group: TopWorkbenchGroup) -> WorkbenchTab {
        match group {
            TopWorkbenchGroup::BaseInfo => WorkbenchTab::BaseInfo,
            TopWorkbenchGroup::CmdExec => WorkbenchTab::CmdExec,
            TopWorkbenchGroup::InteractiveShell => WorkbenchTab::InteractiveShell,
            TopWorkbenchGroup::FileManager => WorkbenchTab::FileManager,
            TopWorkbenchGroup::Database => WorkbenchTab::Database,
            TopWorkbenchGroup::NetworkSuite => self.last_network.unwrap_or(WorkbenchTab::Repeater),
            TopWorkbenchGroup::TaskManager => WorkbenchTab::TaskManager,
            TopWorkbenchGroup::PostExHub => self.last_postex.unwrap_or_else(default_postex_tab),
            TopWorkbenchGroup::AuditAndNote => self.last_audit_note.unwrap_or(WorkbenchTab::Audit),
        }
    }
}

fn default_postex_tab() -> WorkbenchTab {
    WorkbenchTab::POST_EX_TABS
        .first()
        .copied()
        .unwrap_or(WorkbenchTab::BaseInfo)
}

/// Entry used by the desktop app for every `target-{id}` OS window.
pub fn render_target_window(ui: &mut Ui<'_>, state: &mut DesktopAppState, shell_id: &str) {
    let palette = state.palette();
    let shell_opt = state.find_shell(shell_id).cloned();

    let Some(shell) = shell_opt else {
        ui.column().fill().p(24).children(|ui| {
            ui.card().children(|ui| {
                ui.heading("目标已不存在");
                ui.text("该目标可能已被删除，请关闭当前工作台窗口。")
                    .muted();
                if ui.button("关闭窗口").danger().small().clicked() {
                    state.emit_event(UiEvent::CloseShellSession(shell_id.to_string()));
                }
            });
        });
        return;
    };

    let mut active_tab = *state.active_workbench_tab(shell_id);
    {
        let nav = state
            .workbench_store
            .get_or_default::<WorkbenchNavMemory>(shell_id);
        nav.record(active_tab);
    }
    state.record_domain_tab(shell_id, active_tab);

    ui.column().fill().children(|ui| {
        // 1. Slim 30px target header bar.
        render_target_header(ui, &palette, state, shell_id, &shell, active_tab);
        ui.column().w_fill().h(1.0).bg(palette.divider);

        // 2. 30px top group tab bar.
        let active_group = TopWorkbenchGroup::from_tab(active_tab);
        let mut clicked_group: Option<TopWorkbenchGroup> = None;
        ui.column()
            .w_fill()
            .h(metrics::TAB_H_PRIMARY)
            .bg(palette.bg_base)
            .children(|ui| {
                ui.row().w_fill().h_fill().children(|ui| {
                    for &group in TopWorkbenchGroup::ALL {
                        let tab = group_tab_button(ui, &palette, group, group == active_group);
                        if tab.clicked() && group != active_group {
                            clicked_group = Some(group);
                        }
                    }
                });
            });
        ui.column().w_fill().h(1.0).bg(palette.border);

        if let Some(group) = clicked_group {
            let next = {
                let nav = state
                    .workbench_store
                    .get_or_default::<WorkbenchNavMemory>(shell_id);
                nav.resolve_group(group)
            };
            *state.active_workbench_tab(shell_id) = next;
            active_tab = next;
            let nav = state
                .workbench_store
                .get_or_default::<WorkbenchNavMemory>(shell_id);
            nav.record(next);
            state.record_domain_tab(shell_id, next);
        }

        // 3. Main workspace body.
        let active_group = TopWorkbenchGroup::from_tab(active_tab);
        ui.column()
            .fill()
            .bg(palette.bg_surface)
            .children(|ui| match active_group {
                TopWorkbenchGroup::NetworkSuite => {
                    render_sub_tab_bar(ui, &palette, NETWORK_SUB_TABS, &mut active_tab);
                    render_module_placeholder(ui, &palette, active_tab);
                }
                TopWorkbenchGroup::AuditAndNote => {
                    render_sub_tab_bar(ui, &palette, AUDIT_NOTE_SUB_TABS, &mut active_tab);
                    render_module_placeholder(ui, &palette, active_tab);
                }
                TopWorkbenchGroup::PostExHub => {
                    render_postex_hub(ui, &palette, &mut active_tab);
                }
                _ => {
                    render_module_placeholder(ui, &palette, active_tab);
                }
            });
    });

    // Persist any sub-tab switches.
    *state.active_workbench_tab(shell_id) = active_tab;
    let nav = state
        .workbench_store
        .get_or_default::<WorkbenchNavMemory>(shell_id);
    nav.record(active_tab);
    state.record_domain_tab(shell_id, active_tab);
}

// ---------------------------------------------------------------------------
// Target header
// ---------------------------------------------------------------------------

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

#[allow(clippy::too_many_arguments)]
fn render_target_header(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    shell_id: &str,
    shell: &PublicShellProfile,
    active_tab: WorkbenchTab,
) {
    let conn_state = state
        .shell_states
        .get(shell_id)
        .cloned()
        .unwrap_or_default();
    let is_online = matches!(conn_state, TargetConnState::Online { .. });

    let runtime_lower = format!("{:?}", shell.runtime).to_ascii_lowercase();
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
            let text = match latency_ms {
                Some(ms) if *ms > 0 => format!("在线 {ms} ms"),
                _ => "在线".to_string(),
            };
            (
                text,
                crate::ui::next::topbar::conn_badge_tone(&conn_state),
                host_part.clone(),
                None,
            )
        }
        TargetConnState::Testing => (
            "检测中...".to_string(),
            crate::ui::next::topbar::conn_badge_tone(&conn_state),
            None,
            None,
        ),
        TargetConnState::Offline { error, .. } => (
            "离线".to_string(),
            crate::ui::next::topbar::conn_badge_tone(&conn_state),
            None,
            Some(error.clone()),
        ),
        TargetConnState::Unknown => (
            "未检测".to_string(),
            crate::ui::next::topbar::conn_badge_tone(&conn_state),
            None,
            None,
        ),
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

    ui.column()
        .w_fill()
        .h(metrics::TOOLBAR_H)
        .bg(palette.bg_elevated)
        .px(10)
        .children(|ui| {
            ui.row().w_fill().h_fill().gap(6).children(|ui| {
                // Left: dot, title, switcher, host, meta, badge.
                ui.row().gap(6).items_center().children(|ui| {
                    status_dot(ui, palette, &conn_state);
                    ui.text(display_title)
                        .font_semibold()
                        .text_color(palette.text_primary)
                        .truncate()
                        .tooltip(full_hover.clone());

                    // Target switcher menu.
                    // Labels are snapshotted first so the loop can emit events
                    // (a mutable borrow) while iterating.
                    let switch_entries: Vec<(String, String, bool)> = state
                        .shells
                        .iter()
                        .map(|other| {
                            let lbl = if other.remark.trim().is_empty() {
                                other.url.clone()
                            } else {
                                format!("{} ({})", other.remark.trim(), other.url)
                            };
                            (other.id.clone(), lbl, other.id == shell_id)
                        })
                        .collect();
                    ui.menu_bar().children(|ui| {
                        ui.menu("▼").children(|ui| {
                            if ui.menu_item("返回主窗口 (Alt+0)").clicked() {
                                state.emit_event(UiEvent::FocusMainWindow);
                            }
                            ui.menu_separator();
                            ui.menu_label("切换目标");
                            for (other_id, lbl, is_cur) in switch_entries {
                                if ui.menu_item(lbl).disabled(is_cur).clicked() && !is_cur {
                                    state.emit_event(UiEvent::OpenWorkbench {
                                        shell_id: other_id,
                                        tab: Some(active_tab),
                                    });
                                }
                            }
                        });
                    });

                    if let Some(ident) = host_identity.as_deref() {
                        ui.text(ident).text_sm().text_color(palette.text_muted);
                    }
                    ui.text(tech_meta).text_sm().text_color(palette.text_muted);
                    {
                        let mut badge = ui.badge(badge_text);
                        badge = match badge_tone {
                            crate::ui::next::components::BadgeTone::Neutral => badge,
                            crate::ui::next::components::BadgeTone::Success => badge.success(),
                            crate::ui::next::components::BadgeTone::Warning => badge.warning(),
                            crate::ui::next::components::BadgeTone::Danger => badge.danger(),
                            crate::ui::next::components::BadgeTone::Accent => badge.primary(),
                        };
                        if let Some(err) = err_hover {
                            badge.tooltip(err);
                        }
                    }
                });

                // Right: actions.
                ui.row().justify_end().gap(6).children(|ui| {
                    if ui.button("测试").outline().small().clicked() {
                        state.emit_event(UiEvent::OpenTestShellModal(shell_id.to_string()));
                    }
                    if ui.button("刷新").outline().small().clicked() {
                        state.emit_event(UiEvent::RefreshShells);
                    }
                    if ui.button("编辑").outline().small().clicked() {
                        state.emit_event(UiEvent::OpenEditShellModal(shell_id.to_string()));
                    }
                    ui.vertical_separator();
                    if is_online {
                        if ui.button("断开").danger().small().clicked() {
                            state.emit_event(UiEvent::CloseShellSession(shell_id.to_string()));
                        }
                    } else if ui.button("关闭").ghost().small().clicked() {
                        state.emit_event(UiEvent::CloseShellSession(shell_id.to_string()));
                    }
                });
            });
        });
}

fn status_dot(ui: &mut Ui<'_>, palette: &Palette, conn: &TargetConnState) {
    let color = match conn {
        TargetConnState::Online { .. } => palette.success,
        TargetConnState::Testing => palette.warning,
        TargetConnState::Offline { .. } => palette.danger,
        TargetConnState::Unknown => palette.text_muted,
    };
    ui.row().size(8.0, 8.0).rounded_full().bg(color);
}

// ---------------------------------------------------------------------------
// Tab bars
// ---------------------------------------------------------------------------

fn group_tab_button<'u, 'a>(
    ui: &'u mut Ui<'a>,
    palette: &Palette,
    group: TopWorkbenchGroup,
    active: bool,
) -> cpui::Element<'u, 'a, cpui::Button> {
    let label = group.label();
    let button = ui.button(label).small();
    let button = if active {
        button.primary()
    } else {
        button.ghost()
    };
    let _ = palette;
    button.tooltip(group.shortcut_hint())
}

fn render_sub_tab_bar(
    ui: &mut Ui<'_>,
    palette: &Palette,
    items: &[(WorkbenchTab, &str)],
    active_tab: &mut WorkbenchTab,
) {
    ui.column()
        .w_fill()
        .h(metrics::TAB_H_SUB)
        .bg(palette.bg_base)
        .children(|ui| {
            ui.row().w_fill().h_fill().px(4).children(|ui| {
                for &(tab, label) in items {
                    let active = *active_tab == tab;
                    let mut button = ui.button(label).small();
                    if active {
                        button = button.primary();
                    } else {
                        button = button.ghost();
                    }
                    if button.clicked() {
                        *active_tab = tab;
                    }
                }
            });
        });
    ui.column().w_fill().h(1.0).bg(palette.border);
}

fn render_postex_hub(ui: &mut Ui<'_>, palette: &Palette, active_tab: &mut WorkbenchTab) {
    // Left rail: post-exploitation module list; right: module placeholder.
    ui.row().fill().children(|ui| {
        ui.column()
            .w(metrics::SIDEBAR_NAV_W)
            .h_fill()
            .bg(palette.bg_base)
            .children(|ui| {
                ui.column()
                    .w_fill()
                    .h(metrics::SUB_BAR_H)
                    .bg(palette.bg_elevated)
                    .px(10)
                    .children(|ui| {
                        ui.text("后渗透模块")
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_muted);
                    });
                ui.column().w_fill().h(1.0).bg(palette.divider);
                ui.column().fill().p(4).gap(2).children(|ui| {
                    for &tab in WorkbenchTab::POST_EX_TABS {
                        let active = *active_tab == tab;
                        let mut button = ui.button(tab.label()).small();
                        if active {
                            button = button.primary();
                        } else {
                            button = button.ghost();
                        }
                        if button.clicked() {
                            *active_tab = tab;
                        }
                    }
                });
            });
        ui.column().fill().bg(palette.bg_surface).children(|ui| {
            render_module_placeholder(ui, palette, *active_tab);
        });
    });
}

fn render_module_placeholder(ui: &mut Ui<'_>, palette: &Palette, active_tab: WorkbenchTab) {
    ui.column().fill().p(24).children(|ui| {
        ui.card().children(|ui| {
            ui.heading(active_tab.label());
            ui.text("该模块正在从 egui 迁移到 cpui（布局保持不变）")
                .muted();
            ui.text("当前批次已就绪：工作台窗口框架、目标头部、模块导航")
                .muted();
        });
    });
    let _ = palette;
}
