//! Global (non-target) pages for `crates/Taotie2` (cpui port).

pub mod about;
pub mod audit_tasks;
pub mod generator;
pub mod home;
pub mod mcp;
pub mod plugins;
pub mod profiles;
pub mod settings;

use cpui::Ui;

use crate::ui::next::state::{DesktopAppState, PageKind, ToolWindowKind};
use crate::ui::next::tasks_drawer;

/// Render a global page into the current ui (used by the main window and by
/// tool windows that still embed pages).
pub fn render(ui: &mut Ui<'_>, page: PageKind, state: &mut DesktopAppState) {
    match page {
        PageKind::Home => home::render(ui, state),
        PageKind::Generator => generator::render(ui, state),
        PageKind::About => about::render(ui, state),
        PageKind::Mcp => mcp::render(ui, state),
        PageKind::Plugins => plugins::render(ui, state),
        PageKind::Profiles => profiles::render(ui, state),
        PageKind::AuditTasks => audit_tasks::render(ui, state),
        PageKind::Settings => settings::render(ui, state),
    }
}

/// Render a singleton tool window by kind.
pub fn render_tool_window(ui: &mut Ui<'_>, state: &mut DesktopAppState, kind: ToolWindowKind) {
    if kind == ToolWindowKind::Tasks {
        tasks_drawer::render(ui, state);
        return;
    }
    if let Some(page) = kind.to_page() {
        render(ui, page, state);
        return;
    }
    migration_placeholder(ui, state, kind.title());
}

pub fn page_title(page: PageKind) -> &'static str {
    page.title()
}

/// Phase placeholder for pages yet to be ported: keeps the window chrome and
/// states migration status so navigation stays fully explorable.
fn migration_placeholder(ui: &mut Ui<'_>, state: &mut DesktopAppState, title: &str) {
    ui.column().fill().p(24).gap(12).children(|ui| {
        ui.heading(title);
        ui.card().children(|ui| {
            ui.text("该页面正在从 egui 迁移到 cpui（布局保持不变）")
                .muted();
            ui.text("当前批次已就绪：主窗口、目标列表、多窗口管理、批量测活、日志面板")
                .muted();
        });
        let _ = state;
    });
}
