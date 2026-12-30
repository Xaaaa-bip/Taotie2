//! Shared cpui chrome components: buttons, badges, toolbar strips, separators.

use cpui::Ui;

use crate::ui::next::state::DesktopAppState;
use crate::ui::next::theme::{metrics, Palette};

/// Copies `text` to the system clipboard during a ui pass.
pub fn copy_to_clipboard(ui: &mut Ui<'_>, text: &str) {
    ui.copy_text(text);
}

/// Full-width toolbar strip on `bg_surface` with a bottom hairline.
pub fn toolbar_strip(ui: &mut Ui<'_>, palette: &Palette, add_contents: impl FnOnce(&mut Ui<'_>)) {
    ui.column()
        .w_fill()
        .h(metrics::TOOLBAR_H)
        .bg(palette.bg_surface)
        .bordered()
        .children(add_contents);
}

/// A small neutral (secondary) button.
pub fn secondary_button(ui: &mut Ui<'_>, text: impl std::fmt::Display) {
    ui.button(text).outline().small();
}

/// A compact status badge: colored text on a soft tinted pill.
pub fn status_badge(ui: &mut Ui<'_>, text: impl std::fmt::Display, tone: BadgeTone) {
    match tone {
        BadgeTone::Neutral => {
            ui.badge(text);
        }
        BadgeTone::Success => {
            ui.badge(text).success();
        }
        BadgeTone::Warning => {
            ui.badge(text).warning();
        }
        BadgeTone::Danger => {
            ui.badge(text).danger();
        }
        BadgeTone::Accent => {
            ui.badge(text).primary();
        }
    }
}

/// Badge tone mapping used across pages and the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Neutral,
    Success,
    Warning,
    Danger,
    Accent,
}

/// A 1px horizontal hairline divider.
pub fn hline(ui: &mut Ui<'_>, palette: &Palette) {
    ui.column().w_fill().h(1.0).bg(palette.divider);
}

/// A vertical divider between toolbar groups.
pub fn vline(ui: &mut Ui<'_>) {
    ui.vertical_separator();
}

/// Refresh state helper: is a backend shells refresh in flight?
pub fn shells_refreshing(state: &DesktopAppState) -> bool {
    state.pending_shells.is_some()
}
