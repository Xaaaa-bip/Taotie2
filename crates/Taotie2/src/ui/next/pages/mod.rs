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

use crate::ui::next::state::{DesktopAppState, PageKind};
use crate::ui::next::tasks_drawer;

/// Render a global page into the main window's active tab.
pub fn render(ui: &mut Ui<'_>, page: PageKind, state: &mut DesktopAppState) {
    match page {
        PageKind::Home => home::render(ui, state),
        PageKind::Generator => generator::render(ui, state),
        PageKind::About => about::render(ui, state),
        PageKind::Mcp => mcp::render(ui, state),
        PageKind::Plugins => plugins::render(ui, state),
        PageKind::Profiles => profiles::render(ui, state),
        PageKind::AuditTasks => audit_tasks::render(ui, state),
        PageKind::Tasks => tasks_drawer::render(ui, state),
        PageKind::Settings => settings::render(ui, state),
    }
}

pub fn page_title(page: PageKind) -> &'static str {
    page.title()
}
