//! Desktop theme system (restrained dark & light palettes).
//!
//! Framework-agnostic palette shared with `ui::next::state`, plus a mapper onto
//! `cpui::Theme` so cpui widgets (buttons, inputs, menus, tables) follow the
//! same design tokens as the custom-drawn chrome.

use cpui::{Color, Theme};

/// Unified design-system metrics (integer font sizes, control/table heights, radii, and strokes).
pub mod metrics {
    pub const FONT_XS: f32 = 11.0;
    pub const FONT_SM: f32 = 12.0;
    pub const FONT_MD: f32 = 13.0;
    pub const FONT_LG: f32 = 14.0;

    pub const CONTROL_H: f32 = 24.0;
    pub const TOOLBAR_H: f32 = 30.0;
    pub const SUB_BAR_H: f32 = 26.0;
    pub const TAB_H_PRIMARY: f32 = 30.0;
    pub const TAB_H_SUB: f32 = 26.0;
    pub const TABLE_HEADER_H: f32 = 28.0;
    pub const TABLE_ROW_H: f32 = 26.0;
    pub const SIDEBAR_NAV_W: f32 = 164.0;

    pub const RADIUS_INSET: f32 = 2.0;
    pub const RADIUS_CTRL: f32 = 3.0;
    pub const RADIUS_WIN: f32 = 6.0;

    pub const STROKE_UI: f32 = 1.0;
    pub const STROKE_ICON: f32 = 1.25;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        matches!(self, ThemeMode::Dark)
    }

    pub fn toggle(self) -> Self {
        match self {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => ThemeMode::Light,
            _ => ThemeMode::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "暗色",
            ThemeMode::Light => "亮色",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub mode: ThemeMode,
    pub bg_base: Color,
    pub bg_surface: Color,
    pub bg_elevated: Color,
    pub bg_hover: Color,
    pub bg_selected: Color,
    pub border: Color,
    pub border_strong: Color,
    pub divider: Color,
    pub text_primary: Color,
    pub text_muted: Color,
    pub text_disabled: Color,
    pub text_on_accent: Color,
    pub folder_accent: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_soft: Color,
    pub success: Color,
    pub success_soft: Color,
    pub warning: Color,
    pub warning_soft: Color,
    pub danger: Color,
    pub danger_soft: Color,
    /// Terminal / log dark surface (kept neutral dark in dark mode, clean soft slate in light mode).
    pub terminal_bg: Color,
    pub terminal_fg: Color,
    /// Code / YAML / table preview surface adapted cleanly to active theme.
    pub code_bg: Color,
    pub code_fg: Color,
    pub status_bg: Color,
    pub status_fg: Color,
    pub table_alt_row: Color,
    pub badge_neutral_bg: Color,
    pub accent_text: Color,
}

fn rgb(hex: u32) -> Color {
    Color::hex(hex)
}

fn rgba(hex: u32, alpha: f32) -> Color {
    Color::hex(hex).alpha(alpha)
}

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => Palette {
            mode,
            bg_base: rgb(0x181a1f),
            bg_surface: rgb(0x1f2228),
            bg_elevated: rgb(0x272b33),
            bg_hover: rgb(0x2e3440),
            bg_selected: rgb(0x22344d),
            border: rgb(0x343944),
            border_strong: rgb(0x4b5262),
            divider: rgb(0x2b2f38),
            text_primary: rgb(0xe1e5ec),
            text_muted: rgb(0x8e96a4),
            text_disabled: rgb(0x737c8c),
            text_on_accent: rgb(0xffffff),
            folder_accent: rgb(0xcfa052),
            accent: rgb(0x2f6ce5),
            accent_hover: rgb(0x3e7af2),
            accent_soft: rgba(0x2f6ce5, 0.16),
            success: rgb(0x64be6e),
            success_soft: rgba(0x64be6e, 0.15),
            warning: rgb(0xd9a13b),
            warning_soft: rgb(0x2a2418),
            danger: rgb(0xe26a6a),
            danger_soft: rgb(0x2e1d20),
            terminal_bg: rgb(0x13151a),
            terminal_fg: rgb(0xe2e5ec),
            code_bg: rgb(0x13151a),
            code_fg: rgb(0xdce0e8),
            status_bg: rgb(0x14161b),
            status_fg: rgb(0xa9b2c0),
            table_alt_row: rgb(0x23262d),
            badge_neutral_bg: rgb(0x2d313a),
            accent_text: rgb(0x6fa4ff),
        },
        ThemeMode::Light => Palette {
            mode,
            bg_base: rgb(0xeceff4),
            bg_surface: rgb(0xffffff),
            bg_elevated: rgb(0xf4f6f9),
            bg_hover: rgb(0xe9eef5),
            bg_selected: rgb(0xdce8fa),
            border: rgb(0xd4dae3),
            border_strong: rgb(0xb3bccb),
            divider: rgb(0xe4e8ef),
            text_primary: rgb(0x1c2128),
            text_muted: rgb(0x5b6574),
            text_disabled: rgb(0x949eae),
            text_on_accent: rgb(0xffffff),
            folder_accent: rgb(0xb7812a),
            accent: rgb(0x2b6ce0),
            accent_hover: rgb(0x1f5bc7),
            accent_soft: rgba(0x2b6ce0, 0.10),
            success: rgb(0x237a32),
            success_soft: rgba(0x237a32, 0.10),
            warning: rgb(0xa65208),
            warning_soft: rgb(0xfdf6e7),
            danger: rgb(0xc52929),
            danger_soft: rgb(0xfdecec),
            terminal_bg: rgb(0xf3f5f8),
            terminal_fg: rgb(0x1c2128),
            code_bg: rgb(0xffffff),
            code_fg: rgb(0x1c2128),
            status_bg: rgb(0xdfe4ec),
            status_fg: rgb(0x2c3545),
            table_alt_row: rgb(0xf8fafc),
            badge_neutral_bg: rgb(0xea_eff5),
            accent_text: rgb(0x1e54b7),
        },
    }
}

/// Map the project `Palette` onto cpui's widget theme so built-in controls follow the
/// same design tokens.
pub fn cpui_theme(p: &Palette) -> Theme {
    let mut t = if p.mode.is_dark() {
        Theme::dark()
    } else {
        Theme::light()
    };
    t.background = p.bg_base;
    t.foreground = p.text_primary;
    t.surface = p.bg_surface;
    t.muted = p.bg_hover;
    t.muted_foreground = p.text_muted;
    t.border = p.border;
    t.border_strong = p.border_strong;
    t.accent = p.accent;
    t.accent_hover = p.accent_hover;
    t.accent_active = p.accent;
    t.accent_foreground = p.text_on_accent;
    t.secondary = p.badge_neutral_bg;
    t.secondary_foreground = p.text_primary;
    t.danger = p.danger;
    t.danger_hover = p.danger;
    t.danger_active = p.danger;
    t.danger_foreground = p.text_on_accent;
    t.success = p.success;
    t.success_foreground = p.text_on_accent;
    t.warning = p.warning;
    t.warning_foreground = p.text_on_accent;
    t.selection = p.bg_selected;
    t.tooltip = p.bg_elevated;
    t.tooltip_foreground = p.text_primary;
    t.font_size = metrics::FONT_MD;
    t
}

/// Map `ThemeMode` onto the OS titlebar chrome (dark / light).
pub fn is_dark_titlebar(mode: ThemeMode) -> bool {
    mode.is_dark()
}
