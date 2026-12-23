//! Desktop theme system (restrained dark & light palettes).

use egui::{Color32, CornerRadius, Margin, Stroke, Style, TextStyle, Visuals};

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

impl Palette {
    /// Pre-compensated foreground color so disabled widgets after `egui` fade-out land near
    /// `#7E8590` in dark mode instead of disappearing into `#2B2D30`.
    pub fn disabled_fg_for_faded_ui(self) -> Color32 {
        if self.mode.is_dark() {
            Color32::from_rgb(0xd8, 0xdf, 0xe9)
        } else {
            Color32::from_rgb(0x28, 0x30, 0x3d)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub mode: ThemeMode,
    pub bg_base: Color32,
    pub bg_surface: Color32,
    pub bg_elevated: Color32,
    pub bg_hover: Color32,
    pub bg_selected: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub divider: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub text_disabled: Color32,
    pub text_on_accent: Color32,
    pub folder_accent: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    /// Terminal / log dark surface (kept neutral dark in dark mode, clean soft slate in light mode).
    pub terminal_bg: Color32,
    pub terminal_fg: Color32,
    /// Code / YAML / table preview surface adapted cleanly to active theme.
    pub code_bg: Color32,
    pub code_fg: Color32,
    pub status_bg: Color32,
    pub status_fg: Color32,
    pub table_alt_row: Color32,
    pub badge_neutral_bg: Color32,
}

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => Palette {
            mode,
            bg_base: Color32::from_rgb(0x1e, 0x1e, 0x1e),
            bg_surface: Color32::from_rgb(0x1f, 0x1f, 0x1f),
            bg_elevated: Color32::from_rgb(0x27, 0x27, 0x27),
            bg_hover: Color32::from_rgb(0x26, 0x2f, 0x37),
            bg_selected: Color32::from_rgb(0x21, 0x30, 0x3d),
            border: Color32::from_rgb(0x3a, 0x3a, 0x3a),
            border_strong: Color32::from_rgb(0x58, 0x58, 0x58),
            divider: Color32::from_rgb(0x30, 0x30, 0x30),
            text_primary: Color32::from_rgb(0xf3, 0xf3, 0xf3),
            text_muted: Color32::from_rgb(0x9b, 0x9b, 0x9b),
            text_disabled: Color32::from_rgb(0x70, 0x70, 0x70),
            text_on_accent: Color32::WHITE,
            folder_accent: Color32::from_rgb(0x63, 0x97, 0xea),
            accent: Color32::from_rgb(0x55, 0x69, 0x7d),
            accent_hover: Color32::from_rgb(0x60, 0x75, 0x89),
            accent_soft: Color32::from_rgba_unmultiplied(0x55, 0x69, 0x7d, 56),
            success: Color32::from_rgb(0x5b, 0xa3, 0x61),
            success_soft: Color32::from_rgba_unmultiplied(0x5b, 0xa3, 0x61, 44),
            warning: Color32::from_rgb(0xd6, 0x9e, 0x36),
            warning_soft: Color32::from_rgba_unmultiplied(0xd6, 0x9e, 0x36, 44),
            danger: Color32::from_rgb(0xd2, 0x5d, 0x5d),
            danger_soft: Color32::from_rgba_unmultiplied(0xd2, 0x5d, 0x5d, 44),
            terminal_bg: Color32::from_rgb(0x17, 0x17, 0x17),
            terminal_fg: Color32::from_rgb(0xf3, 0xf3, 0xf3),
            code_bg: Color32::from_rgb(0x17, 0x17, 0x17),
            code_fg: Color32::from_rgb(0xf3, 0xf3, 0xf3),
            status_bg: Color32::from_rgb(0x23, 0x25, 0x2a),
            status_fg: Color32::from_rgb(0xd4, 0xd8, 0xdf),
            table_alt_row: Color32::from_rgb(0x24, 0x26, 0x2a),
            badge_neutral_bg: Color32::from_rgb(0x2f, 0x32, 0x38),
        },
        ThemeMode::Light => Palette {
            mode,
            bg_base: Color32::from_rgb(0xf3, 0xf3, 0xf3),
            bg_surface: Color32::from_rgb(0xff, 0xff, 0xff),
            bg_elevated: Color32::from_rgb(0xf0, 0xf0, 0xf0),
            bg_hover: Color32::from_rgb(0xe8, 0xec, 0xf0),
            bg_selected: Color32::from_rgb(0xd6, 0xe3, 0xf0),
            border: Color32::from_rgb(0xd4, 0xd4, 0xd8),
            border_strong: Color32::from_rgb(0xb9, 0xb9, 0xb9),
            divider: Color32::from_rgb(0xe2, 0xe4, 0xe9),
            text_primary: Color32::from_rgb(0x22, 0x22, 0x22),
            text_muted: Color32::from_rgb(0x66, 0x6e, 0x7a),
            text_disabled: Color32::from_rgb(0x99, 0x99, 0x99),
            text_on_accent: Color32::WHITE,
            folder_accent: Color32::from_rgb(0x36, 0x70, 0xd4),
            accent: Color32::from_rgb(0x3b, 0x82, 0xf6),
            accent_hover: Color32::from_rgb(0x25, 0x63, 0xeb),
            accent_soft: Color32::from_rgba_unmultiplied(0x3b, 0x82, 0xf6, 30),
            success: Color32::from_rgb(0x25, 0x7a, 0x2e),
            success_soft: Color32::from_rgba_unmultiplied(0x25, 0x7a, 0x2e, 28),
            warning: Color32::from_rgb(0xb4, 0x53, 0x09),
            warning_soft: Color32::from_rgba_unmultiplied(0xb4, 0x53, 0x09, 28),
            danger: Color32::from_rgb(0xc6, 0x28, 0x28),
            danger_soft: Color32::from_rgba_unmultiplied(0xc6, 0x28, 0x28, 28),
            terminal_bg: Color32::from_rgb(0xfa, 0xfa, 0xfa),
            terminal_fg: Color32::from_rgb(0x22, 0x22, 0x22),
            code_bg: Color32::from_rgb(0xfa, 0xfa, 0xfa),
            code_fg: Color32::from_rgb(0x22, 0x22, 0x22),
            status_bg: Color32::from_rgb(0x1e, 0x29, 0x3b),
            status_fg: Color32::from_rgb(0xf8, 0xfa, 0xfc),
            table_alt_row: Color32::from_rgb(0xf8, 0xfa, 0xfc),
            badge_neutral_bg: Color32::from_rgb(0xe8, 0xec, 0xf0),
        },
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    let p = palette(mode);
    let mut visuals = if mode.is_dark() {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = mode.is_dark();
    visuals.override_text_color = None;
    visuals.panel_fill = p.bg_base;
    visuals.window_fill = p.bg_surface;
    visuals.extreme_bg_color = if mode.is_dark() {
        Color32::from_rgb(0x17, 0x17, 0x17)
    } else {
        Color32::WHITE
    };
    visuals.faint_bg_color = p.table_alt_row;
    visuals.code_bg_color = p.code_bg;
    visuals.window_corner_radius = CornerRadius::same(5);
    visuals.menu_corner_radius = CornerRadius::same(4);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.window_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 1,
        color: Color32::from_black_alpha(if mode.is_dark() { 110 } else { 32 }),
    };
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 3],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(if mode.is_dark() { 95 } else { 28 }),
    };
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;

    visuals.selection.bg_fill = p.bg_selected;
    visuals.selection.stroke = Stroke::new(1.25_f32, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.divider);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(3);

    visuals.widgets.inactive.bg_fill = p.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = p.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(3);

    visuals.widgets.hovered.bg_fill = p.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(3);

    visuals.widgets.active.bg_fill = p.bg_selected;
    visuals.widgets.active.weak_bg_fill = p.bg_selected;
    visuals.widgets.active.bg_stroke = Stroke::new(1.25_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(3);

    visuals.widgets.open.bg_fill = p.bg_elevated;
    visuals.widgets.open.weak_bg_fill = p.bg_elevated;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(3);

    // Form `egui::Grid` widgets should stay unstriped; data tables opt in explicitly via `TableBuilder::striped(true)`.
    visuals.striped = false;

    let mut style = Style {
        visuals,
        ..Style::default()
    };
    style.spacing.item_spacing = egui::vec2(6.0, 4.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.window_margin = Margin::same(10);
    style.spacing.menu_margin = Margin::same(4);
    style.spacing.indent = 14.0;
    style.spacing.interact_size = egui::vec2(32.0, 22.0);
    style.spacing.scroll.bar_width = 8.0;

    style.text_styles.insert(
        TextStyle::Heading,
        egui::FontId::new(14.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        egui::FontId::new(13.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        egui::FontId::new(12.5, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        egui::FontId::new(11.5, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        egui::FontId::new(12.5, egui::FontFamily::Monospace),
    );

    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_roundtrip_and_palettes() {
        assert_eq!(ThemeMode::Dark.toggle(), ThemeMode::Light);
        assert_eq!(ThemeMode::Light.toggle(), ThemeMode::Dark);
        assert_eq!(ThemeMode::from_str_lossy("LIGHT"), ThemeMode::Light);
        assert_eq!(ThemeMode::from_str_lossy("unknown"), ThemeMode::Dark);

        let dark = palette(ThemeMode::Dark);
        let light = palette(ThemeMode::Light);
        assert_ne!(dark.bg_base, light.bg_base);
        assert_ne!(dark.text_primary, light.text_primary);
        assert_ne!(dark.status_bg, light.status_bg);
        assert_ne!(dark.code_bg, light.code_bg);
    }
}
