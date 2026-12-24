//! Desktop theme system (restrained dark & light palettes).

use std::sync::OnceLock;

use egui::{Color32, CornerRadius, Margin, Stroke, Style, TextStyle, Visuals};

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

    pub const RADIUS_INSET: u8 = 2;
    pub const RADIUS_CTRL: u8 = 3;
    pub const RADIUS_WIN: u8 = 6;

    pub const STROKE_UI: f32 = 1.0;
    pub const STROKE_ICON: f32 = 1.25;
}

/// Returns a `FontId` backed by the unconditionally registered `"semibold"` font family.
pub fn semibold_font(size: f32) -> egui::FontId {
    static SEMIBOLD_FAMILY: OnceLock<egui::FontFamily> = OnceLock::new();
    let family = SEMIBOLD_FAMILY.get_or_init(|| egui::FontFamily::Name("semibold".into()));
    egui::FontId::new(size, family.clone())
}

const SEMIBOLD_READY_KEY: &str = "ws_semibold_font_ready";

/// Marks `ctx` as having the `"semibold"` font family registered (called by `fonts::configure_fonts`).
pub fn mark_semibold_font_ready(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(SEMIBOLD_READY_KEY), true));
}

/// Returns `semibold_font(size)` when `fonts::configure_fonts` has registered `"semibold"` on `ctx`,
/// otherwise safely falls back to `FontId::proportional(size)` for minimal headless test contexts.
///
/// In non-test builds `fonts::configure_fonts` always runs at startup, so we return `semibold_font`
/// directly with zero `ContextImpl` lock acquisition (preventing any `RwLock` re-entrancy deadlock
/// if called near `ui.fonts(...)` / `ctx.memory(...)`).
pub fn semibold_font_ctx(_ctx: &egui::Context, size: f32) -> egui::FontId {
    #[cfg(test)]
    {
        if _ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new(SEMIBOLD_READY_KEY)))
            .unwrap_or(false)
        {
            semibold_font(size)
        } else {
            egui::FontId::proportional(size)
        }
    }
    #[cfg(not(test))]
    {
        semibold_font(size)
    }
}

/// Convenience wrapper for `semibold_font_ctx(ui.ctx(), size)`.
pub fn semibold_font_for(ui: &egui::Ui, size: f32) -> egui::FontId {
    semibold_font_ctx(ui.ctx(), size)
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

    /// Low-saturation added-line background tint for diff views.
    pub fn diff_add_bg(self) -> Color32 {
        if self.mode.is_dark() {
            Color32::from_rgba_unmultiplied(70, 153, 82, 34)
        } else {
            Color32::from_rgba_unmultiplied(34, 134, 58, 24)
        }
    }

    /// Low-saturation deleted-line background tint for diff views.
    pub fn diff_del_bg(self) -> Color32 {
        if self.mode.is_dark() {
            Color32::from_rgba_unmultiplied(217, 83, 79, 38)
        } else {
            Color32::from_rgba_unmultiplied(203, 36, 49, 24)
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
    pub accent_text: Color32,
}

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => Palette {
            mode,
            bg_base: Color32::from_rgb(0x18, 0x1a, 0x1f),
            bg_surface: Color32::from_rgb(0x1f, 0x22, 0x28),
            bg_elevated: Color32::from_rgb(0x27, 0x2b, 0x33),
            bg_hover: Color32::from_rgb(0x2e, 0x34, 0x40),
            bg_selected: Color32::from_rgb(0x22, 0x34, 0x4d),
            border: Color32::from_rgb(0x34, 0x39, 0x44),
            border_strong: Color32::from_rgb(0x4b, 0x52, 0x62),
            divider: Color32::from_rgb(0x2b, 0x2f, 0x38),
            text_primary: Color32::from_rgb(0xe1, 0xe5, 0xec),
            text_muted: Color32::from_rgb(0x8e, 0x96, 0xa4),
            text_disabled: Color32::from_rgb(0x73, 0x7c, 0x8c),
            text_on_accent: Color32::WHITE,
            folder_accent: Color32::from_rgb(0xcf, 0xa0, 0x52),
            accent: Color32::from_rgb(0x2f, 0x6c, 0xe5),
            accent_hover: Color32::from_rgb(0x3e, 0x7a, 0xf2),
            accent_soft: Color32::from_rgba_unmultiplied(0x2f, 0x6c, 0xe5, 40),
            success: Color32::from_rgb(0x64, 0xbe, 0x6e),
            success_soft: Color32::from_rgba_unmultiplied(0x64, 0xbe, 0x6e, 38),
            warning: Color32::from_rgb(0xd9, 0xa1, 0x3b),
            warning_soft: Color32::from_rgb(0x2a, 0x24, 0x18),
            danger: Color32::from_rgb(0xe2, 0x6a, 0x6a),
            danger_soft: Color32::from_rgb(0x2e, 0x1d, 0x20),
            terminal_bg: Color32::from_rgb(0x13, 0x15, 0x1a),
            terminal_fg: Color32::from_rgb(0xe2, 0xe5, 0xec),
            code_bg: Color32::from_rgb(0x13, 0x15, 0x1a),
            code_fg: Color32::from_rgb(0xdc, 0xe0, 0xe8),
            status_bg: Color32::from_rgb(0x14, 0x16, 0x1b),
            status_fg: Color32::from_rgb(0xa9, 0xb2, 0xc0),
            table_alt_row: Color32::from_rgb(0x23, 0x26, 0x2d),
            badge_neutral_bg: Color32::from_rgb(0x2d, 0x31, 0x3a),
            accent_text: Color32::from_rgb(0x6f, 0xa4, 0xff),
        },
        ThemeMode::Light => Palette {
            mode,
            bg_base: Color32::from_rgb(0xec, 0xef, 0xf4),
            bg_surface: Color32::from_rgb(0xff, 0xff, 0xff),
            bg_elevated: Color32::from_rgb(0xf4, 0xf6, 0xf9),
            bg_hover: Color32::from_rgb(0xe9, 0xee, 0xf5),
            bg_selected: Color32::from_rgb(0xdc, 0xe8, 0xfa),
            border: Color32::from_rgb(0xd4, 0xda, 0xe3),
            border_strong: Color32::from_rgb(0xb3, 0xbc, 0xcb),
            divider: Color32::from_rgb(0xe4, 0xe8, 0xef),
            text_primary: Color32::from_rgb(0x1c, 0x21, 0x28),
            text_muted: Color32::from_rgb(0x5b, 0x65, 0x74),
            text_disabled: Color32::from_rgb(0x94, 0x9e, 0xae),
            text_on_accent: Color32::WHITE,
            folder_accent: Color32::from_rgb(0xb7, 0x81, 0x2a),
            accent: Color32::from_rgb(0x2b, 0x6c, 0xe0),
            accent_hover: Color32::from_rgb(0x1f, 0x5b, 0xc7),
            accent_soft: Color32::from_rgba_unmultiplied(0x2b, 0x6c, 0xe0, 26),
            success: Color32::from_rgb(0x23, 0x7a, 0x32),
            success_soft: Color32::from_rgba_unmultiplied(0x23, 0x7a, 0x32, 24),
            warning: Color32::from_rgb(0xa6, 0x52, 0x08),
            warning_soft: Color32::from_rgb(0xfd, 0xf6, 0xe7),
            danger: Color32::from_rgb(0xc5, 0x29, 0x29),
            danger_soft: Color32::from_rgb(0xfd, 0xec, 0xec),
            terminal_bg: Color32::from_rgb(0xf3, 0xf5, 0xf8),
            terminal_fg: Color32::from_rgb(0x1c, 0x21, 0x28),
            code_bg: Color32::WHITE,
            code_fg: Color32::from_rgb(0x1c, 0x21, 0x28),
            status_bg: Color32::from_rgb(0xdf, 0xe4, 0xec),
            status_fg: Color32::from_rgb(0x2c, 0x35, 0x45),
            table_alt_row: Color32::from_rgb(0xf8, 0xfa, 0xfc),
            badge_neutral_bg: Color32::from_rgb(0xea, 0xef, 0xf5),
            accent_text: Color32::from_rgb(0x1e, 0x54, 0xb7),
        },
    }
}

/// Map `ThemeMode` to `egui::SystemTheme` for native window titlebar synchronization.
pub fn system_theme(mode: ThemeMode) -> egui::SystemTheme {
    if mode.is_dark() {
        egui::SystemTheme::Dark
    } else {
        egui::SystemTheme::Light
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
        Color32::from_rgb(0x13, 0x15, 0x1a)
    } else {
        Color32::WHITE
    };
    visuals.faint_bg_color = p.table_alt_row;
    visuals.code_bg_color = p.code_bg;
    visuals.window_corner_radius = CornerRadius::same(metrics::RADIUS_WIN);
    visuals.menu_corner_radius = CornerRadius::same(4);
    visuals.window_stroke = Stroke::new(metrics::STROKE_UI, p.border_strong);
    visuals.window_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if mode.is_dark() { 100 } else { 28 }),
    };
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 3],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(if mode.is_dark() { 90 } else { 24 }),
    };
    visuals.hyperlink_color = p.accent_text;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;

    visuals.selection.bg_fill = p.bg_selected;
    visuals.selection.stroke = Stroke::new(metrics::STROKE_UI, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(metrics::STROKE_UI, p.divider);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(metrics::STROKE_UI, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(metrics::RADIUS_CTRL);

    visuals.widgets.inactive.bg_fill = p.bg_elevated;
    visuals.widgets.inactive.weak_bg_fill = p.bg_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(
        metrics::STROKE_UI,
        if mode.is_dark() {
            p.border_strong
        } else {
            p.border
        },
    );
    visuals.widgets.inactive.fg_stroke = Stroke::new(metrics::STROKE_UI, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(metrics::RADIUS_CTRL);

    visuals.widgets.hovered.bg_fill = p.bg_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, p.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(metrics::STROKE_UI, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(metrics::RADIUS_CTRL);

    visuals.widgets.active.bg_fill = p.bg_selected;
    visuals.widgets.active.weak_bg_fill = p.bg_selected;
    visuals.widgets.active.bg_stroke = Stroke::new(metrics::STROKE_UI, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(metrics::STROKE_UI, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(metrics::RADIUS_CTRL);

    visuals.widgets.open.bg_fill = p.bg_elevated;
    visuals.widgets.open.weak_bg_fill = p.bg_elevated;
    visuals.widgets.open.bg_stroke = Stroke::new(metrics::STROKE_UI, p.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(metrics::STROKE_UI, p.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(metrics::RADIUS_CTRL);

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
    style.spacing.interact_size = egui::vec2(32.0, metrics::CONTROL_H);
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.handle_min_length = 24.0;

    style.text_styles.insert(
        TextStyle::Heading,
        egui::FontId::new(metrics::FONT_LG, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        egui::FontId::new(metrics::FONT_MD, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        egui::FontId::new(metrics::FONT_MD, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        egui::FontId::new(metrics::FONT_SM, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        egui::FontId::new(metrics::FONT_SM, egui::FontFamily::Monospace),
    );

    ctx.set_style(style);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(system_theme(mode)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(c: Color32) -> f64 {
        fn linearize(channel: u8) -> f64 {
            let s = f64::from(channel) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linearize(c.r()) + 0.7152 * linearize(c.g()) + 0.0722 * linearize(c.b())
    }

    fn contrast_ratio(a: Color32, b: Color32) -> f64 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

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

    #[test]
    fn palette_wcag_contrast_and_surface_hierarchy_invariants() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let p = palette(mode);
            let label = mode.as_str();

            let primary_cr = contrast_ratio(p.text_primary, p.bg_surface);
            assert!(
                primary_cr >= 10.0,
                "{label}: text_primary on bg_surface contrast {primary_cr:.2} < 10.0"
            );

            let muted_cr = contrast_ratio(p.text_muted, p.bg_surface);
            assert!(
                muted_cr >= 4.5,
                "{label}: text_muted on bg_surface contrast {muted_cr:.2} < 4.5"
            );

            let accent_btn_cr = contrast_ratio(Color32::WHITE, p.accent);
            assert!(
                accent_btn_cr >= 4.5,
                "{label}: white on accent contrast {accent_btn_cr:.2} < 4.5"
            );

            let accent_text_cr = contrast_ratio(p.accent_text, p.bg_surface);
            assert!(
                accent_text_cr >= 4.5,
                "{label}: accent_text on bg_surface contrast {accent_text_cr:.2} < 4.5"
            );

            let status_cr = contrast_ratio(p.status_fg, p.status_bg);
            assert!(
                status_cr >= 4.5,
                "{label}: status_fg on status_bg contrast {status_cr:.2} < 4.5"
            );

            let code_cr = contrast_ratio(p.code_fg, p.code_bg);
            assert!(
                code_cr >= 10.0,
                "{label}: code_fg on code_bg contrast {code_cr:.2} < 10.0"
            );

            let success_cr = contrast_ratio(p.success, p.bg_surface);
            assert!(
                success_cr >= 4.5,
                "{label}: success on bg_surface contrast {success_cr:.2} < 4.5"
            );

            let warning_soft_cr = contrast_ratio(p.warning, p.warning_soft);
            assert!(
                warning_soft_cr >= 4.5,
                "{label}: warning on warning_soft contrast {warning_soft_cr:.2} < 4.5"
            );

            let danger_soft_cr = contrast_ratio(p.danger, p.danger_soft);
            assert!(
                danger_soft_cr >= 4.5,
                "{label}: danger on danger_soft contrast {danger_soft_cr:.2} < 4.5"
            );
        }

        let dark = palette(ThemeMode::Dark);
        let dark_lums = [
            relative_luminance(dark.bg_base),
            relative_luminance(dark.bg_surface),
            relative_luminance(dark.bg_elevated),
            relative_luminance(dark.bg_hover),
        ];
        assert!(
            dark_lums.windows(2).all(|pair| pair[0] < pair[1]),
            "dark surface hierarchy must be strictly ascending: {dark_lums:?}"
        );

        let light = palette(ThemeMode::Light);
        assert_eq!(
            light.code_bg,
            Color32::WHITE,
            "light mode code_bg must stay pure white for figure-ground clarity"
        );
        let light_lums = [
            relative_luminance(light.bg_surface),
            relative_luminance(light.bg_elevated),
            relative_luminance(light.bg_base),
            relative_luminance(light.bg_hover),
        ];
        assert!(
            light_lums.windows(2).all(|pair| pair[0] > pair[1]),
            "light surface hierarchy must be strictly descending: {light_lums:?}"
        );
    }

    #[test]
    fn system_theme_and_dark_disabled_legibility() {
        assert_eq!(system_theme(ThemeMode::Dark), egui::SystemTheme::Dark);
        assert_eq!(system_theme(ThemeMode::Light), egui::SystemTheme::Light);

        let dark = palette(ThemeMode::Dark);
        let disabled_cr = contrast_ratio(dark.text_disabled, dark.bg_base);
        assert!(
            disabled_cr >= 3.5,
            "dark text_disabled on bg_base contrast {disabled_cr:.2} < 3.5"
        );
        assert!(
            relative_luminance(dark.text_disabled) < relative_luminance(dark.text_muted),
            "dark text_disabled must stay visually muted below text_muted"
        );
    }
}
