//! Reusable desktop UI widgets (high-contrast badges, buttons, table headers, code blocks, banners).

use egui::{
    epaint::PathShape, pos2, text::LayoutJob, vec2, Align, Align2, Color32, CornerRadius, FontId,
    Frame, Id, Layout, Margin, Order, Pos2, Rect, RichText, Stroke, TextFormat, Ui, Vec2,
};

use crate::ui::state::{TargetConnState, WorkbenchTab};
use crate::ui::theme::{self, metrics, Palette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}

impl BadgeTone {
    pub fn colors(self, palette: &Palette) -> (Color32, Color32) {
        match self {
            BadgeTone::Neutral => (palette.badge_neutral_bg, palette.text_muted),
            BadgeTone::Info => (palette.accent_soft, palette.accent_text),
            BadgeTone::Success => (palette.success_soft, palette.success),
            BadgeTone::Warning => (palette.warning_soft, palette.warning),
            BadgeTone::Danger => (palette.danger_soft, palette.danger),
        }
    }
}

pub fn status_badge(ui: &mut Ui, palette: &Palette, text: &str, tone: BadgeTone) {
    let (bg, fg) = tone.colors(palette);
    let font = theme::semibold_font_for(ui, metrics::FONT_XS);
    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg));
    let (rect, _) =
        ui.allocate_exact_size(vec2(galley.size().x + 10.0, 18.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let rounding = CornerRadius::same(metrics::RADIUS_INSET);
        ui.painter().rect_filled(rect, rounding, bg);
        ui.painter().rect_stroke(
            rect,
            rounding,
            Stroke::new(metrics::STROKE_UI, fg.linear_multiply(0.42)),
            egui::StrokeKind::Inside,
        );
        let text_pos = pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, fg);
    }
}

pub fn target_status_dot(ui: &mut Ui, palette: &Palette, state: &TargetConnState, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(radius * 2.2), egui::Sense::hover());
    match state {
        TargetConnState::Online { .. } => {
            ui.painter()
                .circle_filled(rect.center(), radius, palette.success);
        }
        TargetConnState::Testing => {
            ui.painter()
                .circle_filled(rect.center(), radius, palette.warning);
        }
        TargetConnState::Offline { .. } => {
            ui.painter()
                .circle_filled(rect.center(), radius, palette.danger);
        }
        TargetConnState::Unknown => {
            let ring_r = (radius - metrics::STROKE_ICON * 0.35).max(1.0);
            ui.painter().circle_stroke(
                rect.center(),
                ring_r,
                Stroke::new(metrics::STROKE_ICON, palette.text_muted),
            );
        }
    }
}

pub fn framed_container(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin::same(8))
}

/// Bordered inset frame for terminal output areas (`terminal_bg` + `1px` `border`).
pub fn terminal_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.terminal_bg)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin::same(6))
}

/// Bordered inset frame for code/log preview areas (`code_bg` + `1px` `border`).
pub fn code_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.code_bg)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin::same(6))
}

/// Paint consistent `bg_elevated` fill and `1px` bottom border for a `TableBuilder` header row.
pub fn paint_table_header_bg(ui: &mut Ui, palette: &Palette) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, palette.bg_elevated);
    let bottom_y = rect.bottom() - 0.5;
    let right_x = rect.right() - 0.5;
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), bottom_y),
            egui::pos2(rect.right(), bottom_y),
        ],
        Stroke::new(metrics::STROKE_UI, palette.border_strong),
    );
    ui.painter().line_segment(
        [
            egui::pos2(right_x, rect.top() + 3.0),
            egui::pos2(right_x, rect.bottom() - 3.0),
        ],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

/// Read the previously hovered row index for a table keyed by `table_id`.
pub fn table_hovered_row(ui: &Ui, table_id: &str) -> Option<usize> {
    ui.ctx()
        .data(|d| d.get_temp::<Option<usize>>(Id::new(("tbl_hover", table_id))))
        .flatten()
}

/// Persist the hovered row index for a table keyed by `table_id` and repaint on transitions.
pub fn set_table_hovered_row(ui: &Ui, table_id: &str, row: Option<usize>) {
    let id = Id::new(("tbl_hover", table_id));
    let prev = ui.ctx().data(|d| d.get_temp::<Option<usize>>(id)).flatten();
    if prev != row {
        ui.ctx().data_mut(|d| d.insert_temp(id, row));
        ui.ctx().request_repaint();
    }
}

/// Paint crisp zebra stripe, full-row hover/selection highlight, left accent indicator,
/// and subtle horizontal/vertical grid hairlines inside a `TableBuilder` cell.
pub fn paint_table_cell_bg(
    ui: &mut Ui,
    palette: &Palette,
    row_idx: usize,
    is_sel: bool,
    is_hovered: bool,
    is_first_col: bool,
    is_last_col: bool,
) {
    let rect = ui.max_rect().expand2(vec2(4.0, 0.0));
    let bg = if is_sel {
        Some(palette.bg_selected)
    } else if is_hovered {
        Some(palette.bg_hover)
    } else if row_idx % 2 == 1 {
        Some(palette.table_alt_row)
    } else {
        None
    };
    if let Some(fill) = bg {
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    if is_sel && is_first_col {
        let bar = Rect::from_min_max(rect.min, pos2(rect.min.x + 2.5, rect.max.y));
        ui.painter().rect_filled(bar, 0.0, palette.accent);
    }
    let bottom_y = rect.bottom() - 0.5;
    ui.painter().line_segment(
        [pos2(rect.left(), bottom_y), pos2(rect.right(), bottom_y)],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
    if !is_last_col {
        let right_x = rect.right() - 0.5;
        ui.painter().line_segment(
            [pos2(right_x, rect.top()), pos2(right_x, rect.bottom())],
            Stroke::new(metrics::STROKE_UI, palette.divider),
        );
    }
}

/// Sortable table header button with a painted vector triangle indicator.
pub fn sort_header_button<C: PartialEq + Copy>(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    col: C,
    active_col: C,
    ascending: bool,
) -> bool {
    let active = col == active_col;
    let font = theme::semibold_font_for(ui, metrics::FONT_SM);
    let fg = if active {
        palette.accent_text
    } else {
        palette.text_primary
    };
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font, fg));
    let text_size = galley.size();
    let tri_slot = if active { 11.0 } else { 0.0 };
    let pad_x = 3.0;
    let desired = vec2(text_size.x + tri_slot + pad_x * 2.0, metrics::CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
        }
        let text_pos = pos2(rect.left() + pad_x, rect.center().y - text_size.y * 0.5);
        ui.painter().galley(text_pos, galley, fg);
        if active {
            let cx = rect.left() + pad_x + text_size.x + 6.0;
            let cy = rect.center().y;
            let pts = if ascending {
                vec![
                    pos2(cx, cy - 2.5),
                    pos2(cx + 3.5, cy + 2.0),
                    pos2(cx - 3.5, cy + 2.0),
                ]
            } else {
                vec![
                    pos2(cx - 3.5, cy - 2.0),
                    pos2(cx + 3.5, cy - 2.0),
                    pos2(cx, cy + 2.5),
                ]
            };
            ui.painter().add(PathShape::convex_polygon(
                pts,
                palette.accent_text,
                Stroke::NONE,
            ));
        }
    }
    resp.clicked()
}

/// Paint consistent zebra / hover / selected row fill with `2px` left accent bar and `1px` bottom hairline.
pub fn paint_table_row_bg(
    ui: &mut Ui,
    palette: &Palette,
    selected: bool,
    hovered: bool,
    row_idx: usize,
) {
    let rect = ui.max_rect();
    let fill = if selected {
        palette.bg_selected
    } else if hovered {
        palette.bg_hover
    } else if row_idx % 2 == 1 {
        palette.table_alt_row
    } else {
        palette.bg_surface
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    if selected {
        let bar = Rect::from_min_max(rect.left_top(), pos2(rect.left() + 2.5, rect.bottom()));
        ui.painter().rect_filled(bar, 0.0, palette.accent);
    }
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.bottom()),
            pos2(rect.right(), rect.bottom()),
        ],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

/// Frame for custom table header strips (`bg_elevated` + `1px` border).
pub fn table_header_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .inner_margin(Margin::symmetric(8, 4))
}

pub fn section_header(ui: &mut Ui, palette: &Palette, title: &str, subtitle: Option<&str>) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(title)
                .font(theme::semibold_font_for(ui, metrics::FONT_LG))
                .color(palette.text_primary),
        );
        if let Some(sub) = subtitle {
            if !sub.is_empty() {
                ui.label(
                    RichText::new(sub)
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
        }
    });
}

/// Compact flat section heading with a subtle `1px` bottom structural divider (no card wrapper).
pub fn flat_section_header(ui: &mut Ui, palette: &Palette, title: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(
            RichText::new(title)
                .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                .color(palette.text_primary),
        );
        hline(ui, palette);
    });
}

/// Flat edge-to-edge `bg_surface` toolbar strip with exact minimum height and `1px` bottom divider.
pub fn toolbar_strip(
    ui: &mut Ui,
    palette: &Palette,
    height: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let h = height.max(metrics::CONTROL_H);
    let pad_y = ((h - metrics::CONTROL_H) * 0.5).round().clamp(1.0, 6.0) as i8;
    let inner_min_h = (h - f32::from(pad_y) * 2.0).max(metrics::CONTROL_H);
    let resp = Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(8, pad_y))
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            if avail_w.is_finite() && avail_w > 0.0 {
                ui.set_min_width(avail_w);
            }
            ui.set_min_height(inner_min_h);
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            add_contents(ui);
        });
    let r = resp.response.rect;
    ui.painter().line_segment(
        [pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

/// Vertically and horizontally centered flat empty-state panel with optional restrained icon and action button.
pub fn centered_empty_state(
    ui: &mut Ui,
    palette: &Palette,
    icon: Option<IconKind>,
    title: &str,
    description: &str,
    action_label: Option<&str>,
) -> bool {
    let mut clicked = false;
    let avail_h = ui.available_height();
    let content_h = if action_label.is_some() { 88.0 } else { 58.0 };
    let top_pad = ((avail_h - content_h) * 0.38).clamp(8.0, 140.0);
    ui.vertical_centered(|ui| {
        ui.add_space(top_pad);
        if let Some(kind) = icon {
            paint_icon(ui, kind, 18.0, palette.text_muted);
            ui.add_space(4.0);
        }
        ui.label(
            RichText::new(title)
                .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                .color(palette.text_primary),
        );
        if !description.is_empty() {
            ui.add_space(2.0);
            ui.label(
                RichText::new(description)
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
        }
        if let Some(label) = action_label {
            ui.add_space(8.0);
            if secondary_button(ui, palette, label).clicked() {
                clicked = true;
            }
        }
    });
    clicked
}

/// Crisp desktop underline tab button (used in drawers, modals, and multi-tab panels).
pub fn underline_tab(ui: &mut Ui, palette: &Palette, text: &str, active: bool) -> egui::Response {
    let bold_font = theme::semibold_font_for(ui, metrics::FONT_MD);
    let regular_font = FontId::proportional(metrics::FONT_MD);
    let reserved_w = ui.fonts(|f| {
        f.layout_no_wrap(text.to_string(), bold_font.clone(), palette.text_primary)
            .size()
            .x
    });
    let pad_x = 10.0;
    let desired = vec2(reserved_w + pad_x * 2.0, metrics::TAB_H_SUB);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if !active && resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
        }
        let (font, fg) = if active {
            (bold_font, palette.text_primary)
        } else if resp.hovered() {
            (regular_font, palette.text_primary)
        } else {
            (regular_font, palette.text_muted)
        };
        let galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg));
        let text_pos = pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, fg);
        if active {
            ui.painter().line_segment(
                [
                    pos2(rect.left() + 4.0, rect.bottom() - 1.0),
                    pos2(rect.right() - 4.0, rect.bottom() - 1.0),
                ],
                Stroke::new(2.0_f32, palette.accent),
            );
        }
    }
    resp
}

/// Flat desktop sidebar navigation item with active accent bar and optional right count badge.
pub fn sidebar_nav_item(
    ui: &mut Ui,
    palette: &Palette,
    text: &str,
    count: Option<usize>,
    active: bool,
) -> egui::Response {
    let width = ui.available_width().max(80.0);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(width, metrics::TAB_H_SUB), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if active {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_selected,
            );
            let bar = Rect::from_min_max(rect.left_top(), pos2(rect.left() + 2.5, rect.bottom()));
            ui.painter().rect_filled(bar, 0.0, palette.accent);
        } else if resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
        }

        let fg = palette.text_primary;
        let font = if active {
            theme::semibold_font_for(ui, metrics::FONT_MD)
        } else {
            FontId::proportional(metrics::FONT_MD)
        };
        let title_galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg));
        let text_y = rect.center().y - title_galley.size().y * 0.5;
        ui.painter()
            .galley(pos2(rect.left() + 10.0, text_y), title_galley, fg);

        if let Some(n) = count {
            let count_fg = if active {
                palette.text_primary
            } else {
                palette.text_muted
            };
            let count_galley = ui.fonts(|f| {
                f.layout_no_wrap(
                    format!("{n}"),
                    FontId::monospace(metrics::FONT_XS),
                    count_fg,
                )
            });
            let cx = rect.right() - 8.0 - count_galley.size().x;
            let cy = rect.center().y - count_galley.size().y * 0.5;
            ui.painter().galley(pos2(cx, cy), count_galley, count_fg);
        }
    }
    resp
}

/// Compact desktop toolbar button combining a `13px` vector icon and label.
pub fn icon_text_button(
    ui: &mut Ui,
    palette: &Palette,
    kind: IconKind,
    text: &str,
    active: bool,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let font = FontId::proportional(metrics::FONT_MD);
    let fg = if !enabled {
        palette.disabled_fg_for_faded_ui()
    } else {
        palette.text_primary
    };
    let galley = if text.is_empty() {
        None
    } else {
        Some(ui.fonts(|f| f.layout_no_wrap(text.to_string(), font, fg)))
    };
    let icon_sz = 13.0_f32;
    let pad_x = if galley.is_some() { 8.0_f32 } else { 6.0_f32 };
    let gap = if galley.is_some() { 5.0_f32 } else { 0.0_f32 };
    let text_w = galley.as_ref().map(|g| g.size().x).unwrap_or(0.0);
    let w = pad_x * 2.0 + icon_sz + gap + text_w;
    let h = metrics::CONTROL_H;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if active && enabled {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_selected,
            );
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                Stroke::new(metrics::STROKE_UI, palette.accent),
                egui::StrokeKind::Middle,
            );
        } else if enabled && resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                Stroke::new(metrics::STROKE_UI, palette.border),
                egui::StrokeKind::Middle,
            );
        }
        let icon_color = if !enabled {
            palette.disabled_fg_for_faded_ui()
        } else if active {
            palette.accent_text
        } else {
            palette.text_muted
        };
        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + pad_x, rect.center().y - icon_sz * 0.5),
            Vec2::splat(icon_sz),
        );
        paint_icon_in_rect(ui.painter(), icon_rect, kind, icon_color);
        if let Some(galley) = galley {
            let text_pos = pos2(
                icon_rect.right() + gap,
                rect.center().y - galley.size().y * 0.5,
            );
            ui.painter().galley(text_pos, galley, fg);
        }
    }
    resp
}

fn hover_shade(color: Color32, is_dark: bool) -> Color32 {
    if is_dark {
        Color32::from_rgba_unmultiplied(
            color.r().saturating_add(16),
            color.g().saturating_add(14),
            color.b().saturating_add(14),
            color.a(),
        )
    } else {
        Color32::from_rgba_unmultiplied(
            color.r().saturating_sub(18),
            color.g().saturating_sub(14),
            color.b().saturating_sub(14),
            color.a(),
        )
    }
}

pub fn primary_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let fg = if enabled {
        palette.text_on_accent
    } else {
        palette.disabled_fg_for_faded_ui()
    };
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        if enabled {
            w.inactive.weak_bg_fill = palette.accent;
            w.inactive.bg_fill = palette.accent;
            w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
            w.hovered.weak_bg_fill = palette.accent_hover;
            w.hovered.bg_fill = palette.accent_hover;
            w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent_hover);
            w.active.weak_bg_fill = palette.accent_hover;
            w.active.bg_fill = palette.accent_hover;
            w.active.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent_hover);
        } else {
            w.inactive.weak_bg_fill = palette.bg_elevated;
            w.inactive.bg_fill = palette.bg_elevated;
            w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        }
        let btn = egui::Button::new(
            RichText::new(text)
                .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                .color(fg),
        )
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .min_size(Vec2::new(0.0, metrics::CONTROL_H));
        ui.add(btn)
    })
    .inner
}

pub fn secondary_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let fg = if enabled {
        palette.text_primary
    } else {
        palette.disabled_fg_for_faded_ui()
    };
    let (rest_fill, rest_stroke) = if !palette.mode.is_dark() && enabled {
        (palette.bg_surface, palette.border_strong)
    } else {
        (palette.bg_elevated, palette.border)
    };
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = rest_fill;
        w.inactive.bg_fill = rest_fill;
        w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, rest_stroke);
        w.hovered.weak_bg_fill = palette.bg_hover;
        w.hovered.bg_fill = palette.bg_hover;
        w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border_strong);
        w.active.weak_bg_fill = palette.bg_selected;
        w.active.bg_fill = palette.bg_selected;
        w.active.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        let btn = egui::Button::new(RichText::new(text).size(metrics::FONT_MD).color(fg))
            .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
            .min_size(Vec2::new(0.0, metrics::CONTROL_H));
        ui.add(btn)
    })
    .inner
}

pub fn ghost_button(ui: &mut Ui, palette: &Palette, text: &str, active: bool) -> egui::Response {
    let enabled = ui.is_enabled();
    let fg = if enabled {
        palette.text_primary
    } else {
        palette.disabled_fg_for_faded_ui()
    };
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        if active && enabled {
            w.inactive.weak_bg_fill = palette.bg_selected;
            w.inactive.bg_fill = palette.bg_selected;
            w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        } else {
            w.inactive.weak_bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_stroke = Stroke::NONE;
        }
        w.hovered.weak_bg_fill = palette.bg_hover;
        w.hovered.bg_fill = palette.bg_hover;
        w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        w.active.weak_bg_fill = palette.bg_selected;
        w.active.bg_fill = palette.bg_selected;
        w.active.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        let btn = egui::Button::new(RichText::new(text).size(metrics::FONT_MD).color(fg))
            .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
            .min_size(Vec2::new(0.0, metrics::CONTROL_H));
        ui.add(btn)
    })
    .inner
}

/// L2 destructive action button: transparent at rest with `1px` soft danger stroke & danger text;
/// fills `danger_soft` on hover.
pub fn danger_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let fg = if enabled {
        palette.danger
    } else {
        palette.disabled_fg_for_faded_ui()
    };
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        if enabled {
            let soft_stroke = Stroke::new(metrics::STROKE_UI, palette.danger.linear_multiply(0.65));
            let strong_stroke = Stroke::new(metrics::STROKE_UI, palette.danger);
            w.inactive.weak_bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_stroke = soft_stroke;
            w.hovered.weak_bg_fill = palette.danger_soft;
            w.hovered.bg_fill = palette.danger_soft;
            w.hovered.bg_stroke = strong_stroke;
            w.active.weak_bg_fill = palette.danger_soft;
            w.active.bg_fill = palette.danger_soft;
            w.active.bg_stroke = strong_stroke;
        } else {
            w.inactive.weak_bg_fill = palette.bg_elevated;
            w.inactive.bg_fill = palette.bg_elevated;
            w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        }
        let btn = egui::Button::new(
            RichText::new(text)
                .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                .color(fg),
        )
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .min_size(Vec2::new(0.0, metrics::CONTROL_H));
        ui.add(btn)
    })
    .inner
}

/// L3 final-confirmation destructive button (solid `palette.danger` fill + white text).
/// Strictly reserved for `confirm_dialog_window` and inline kill/uninstall confirmation bars.
pub fn danger_primary_button(ui: &mut Ui, palette: &Palette, label: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let fg = if enabled {
        palette.text_on_accent
    } else {
        palette.disabled_fg_for_faded_ui()
    };
    let hover_bg = hover_shade(palette.danger, palette.mode.is_dark());
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        if enabled {
            w.inactive.weak_bg_fill = palette.danger;
            w.inactive.bg_fill = palette.danger;
            w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.danger);
            w.hovered.weak_bg_fill = hover_bg;
            w.hovered.bg_fill = hover_bg;
            w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, hover_bg);
            w.active.weak_bg_fill = hover_bg;
            w.active.bg_fill = hover_bg;
            w.active.bg_stroke = Stroke::new(metrics::STROKE_UI, hover_bg);
        } else {
            w.inactive.weak_bg_fill = palette.bg_elevated;
            w.inactive.bg_fill = palette.bg_elevated;
            w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        }
        let btn = egui::Button::new(
            RichText::new(label)
                .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                .color(fg),
        )
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .min_size(Vec2::new(0.0, metrics::CONTROL_H));
        ui.add(btn)
    })
    .inner
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmTone {
    Primary,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmDialogOutcome {
    Open,
    Confirmed,
    Cancelled,
}

pub struct ConfirmDialogSpec<'a> {
    pub id: Id,
    pub title: &'a str,
    pub confirm_label: &'a str,
    pub cancel_label: &'a str,
    pub tone: ConfirmTone,
    pub busy: bool,
    pub busy_label: Option<&'a str>,
    pub error: Option<&'a str>,
}

/// Modal confirmation dialog in `Order::Middle` with backdrop + per-frame `move_to_top`.
/// - Never elevates to `Order::Foreground`, preserving `ComboBox`/popup Z-order.
/// - `ConfirmTone::Danger` disables bare `Enter` confirm and renders `danger_primary_button`.
/// - `busy == true` disables `Esc` cancel and disables action buttons with an inline spinner.
pub fn confirm_dialog_window(
    ctx: &egui::Context,
    palette: &Palette,
    spec: &ConfirmDialogSpec<'_>,
    add_body: impl FnOnce(&mut Ui),
) -> ConfirmDialogOutcome {
    let screen = ctx.screen_rect();
    let shade = Color32::from_black_alpha(if palette.mode.is_dark() { 108 } else { 56 });
    egui::Area::new(spec.id.with("backdrop"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click());
            ui.painter().rect_filled(screen, 0.0, shade);
        });

    let win_w = (screen.width() - 24.0).clamp(280.0, 430.0);
    let mut keep_open = true;
    let mut confirm = false;
    let mut cancel = false;

    let mut win = egui::Window::new(spec.title)
        .id(spec.id)
        .order(Order::Middle)
        .collapsible(false)
        .resizable(false)
        .default_width(win_w)
        .min_width(win_w)
        .max_width(win_w)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO);
    if !spec.busy {
        win = win.open(&mut keep_open);
    }

    let win_resp = win.show(ctx, |ui| {
        if let Some(err) = spec.error {
            let _ = error_banner(ui, palette, err);
            ui.add_space(6.0);
        }
        add_body(ui);
        ui.add_space(10.0);
        hline(ui, palette);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if spec.busy {
                ui.spinner();
                ui.label(
                    RichText::new(spec.busy_label.unwrap_or("处理中..."))
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let confirm_resp = ui
                    .add_enabled_ui(!spec.busy, |ui| match spec.tone {
                        ConfirmTone::Danger => {
                            danger_primary_button(ui, palette, spec.confirm_label)
                        }
                        ConfirmTone::Primary => primary_button(ui, palette, spec.confirm_label),
                    })
                    .inner;
                if confirm_resp.clicked() {
                    confirm = true;
                }
                let cancel_resp = ui
                    .add_enabled_ui(!spec.busy, |ui| {
                        secondary_button(ui, palette, spec.cancel_label)
                    })
                    .inner;
                if cancel_resp.clicked() {
                    cancel = true;
                }
            });
        });
    });

    if let Some(inner) = win_resp {
        ctx.move_to_top(inner.response.layer_id);
    }

    if !spec.busy {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            cancel = true;
        } else if spec.tone != ConfirmTone::Danger
            && !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            confirm = true;
        }
    }

    if confirm {
        ConfirmDialogOutcome::Confirmed
    } else if cancel || !keep_open {
        ConfirmDialogOutcome::Cancelled
    } else {
        ConfirmDialogOutcome::Open
    }
}

pub use crate::ui::state::truncate_middle;

pub fn code_block(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    title: Option<&str>,
    text: &str,
    max_height: f32,
) {
    code_block_highlighted(
        ui, palette, id_salt, title, text, "plain", max_height, false,
    );
}

/// Syntax-highlighted read-only scrollable code/YAML/JSON preview block adapted to dark & light themes.
#[allow(clippy::too_many_arguments)]
pub fn code_block_highlighted(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    title: Option<&str>,
    text: &str,
    lang: &str,
    max_height: f32,
    wrap: bool,
) {
    let target_h = max_height.max(80.0);
    Frame::NONE
        .fill(palette.code_bg)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            Frame::NONE
                .fill(palette.bg_elevated)
                .inner_margin(Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(t) = title {
                            ui.label(
                                RichText::new(t)
                                    .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                    .color(palette.text_primary),
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("复制").clicked() {
                                copy_to_clipboard(ui.ctx(), text);
                            }
                        });
                    });
                });
            hline(ui, palette);
            let inner_h = (target_h - 32.0).max(54.0);
            Frame::NONE
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    egui::ScrollArea::both()
                        .id_salt(id_salt)
                        .min_scrolled_height(inner_h)
                        .max_height(inner_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let pal = *palette;
                            let lang_owned = lang.to_ascii_lowercase();
                            let desired_w = if wrap {
                                ui.available_width().max(120.0)
                            } else {
                                f32::INFINITY
                            };
                            let mut layouter = move |ui: &Ui, buf: &str, wrap_width: f32| {
                                let effective_w = if wrap { wrap_width } else { f32::INFINITY };
                                let job = highlight_code_layout_job(
                                    &pal,
                                    buf,
                                    &lang_owned,
                                    effective_w,
                                    metrics::FONT_SM,
                                );
                                ui.fonts(|f| f.layout_job(job))
                            };
                            let mut buf = text;
                            ui.add(
                                egui::TextEdit::multiline(&mut buf)
                                    .layouter(&mut layouter)
                                    .frame(false)
                                    .desired_width(desired_w),
                            );
                        });
                });
        });
}

/// Maximum byte length eligible for token-level syntax highlighting before falling back to plain monospace.
pub const SYNTAX_HIGHLIGHT_MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodeLang {
    #[default]
    Auto,
    Yaml,
    Json,
    CStyle,
    Plain,
}

pub fn detect_code_lang(hint: &str) -> CodeLang {
    let lower = hint.trim().to_ascii_lowercase();
    if lower.ends_with(".yaml") || lower.ends_with(".yml") || lower.ends_with(".profile") {
        CodeLang::Yaml
    } else if lower.ends_with(".json") {
        CodeLang::Json
    } else if lower.ends_with(".jsp")
        || lower.ends_with(".jspx")
        || lower.ends_with(".java")
        || lower.ends_with(".php")
        || lower.ends_with(".cs")
        || lower.ends_with(".ashx")
        || lower.ends_with(".aspx")
        || lower.ends_with(".cshtml")
        || lower.ends_with(".asmx")
        || lower.ends_with(".soap")
        || lower.ends_with(".asp")
        || lower.ends_with(".js")
        || lower.ends_with(".mjs")
        || lower.ends_with(".template")
        || lower.ends_with(".tpl")
    {
        CodeLang::CStyle
    } else if lower.ends_with(".txt") {
        CodeLang::Plain
    } else {
        CodeLang::Auto
    }
}

struct SyntaxColors {
    normal: Color32,
    keyword: Color32,
    ty: Color32,
    string: Color32,
    comment: Color32,
    tag: Color32,
    number: Color32,
    key: Color32,
}

impl SyntaxColors {
    fn from_palette(palette: &Palette) -> Self {
        if palette.mode.is_dark() {
            Self {
                normal: palette.code_fg,
                keyword: Color32::from_rgb(0xcf, 0x8e, 0x6d),
                ty: Color32::from_rgb(0x6f, 0xaf, 0xbd),
                string: Color32::from_rgb(0x6a, 0xab, 0x73),
                comment: Color32::from_rgb(0x7a, 0x7e, 0x85),
                tag: Color32::from_rgb(0xd5, 0xb7, 0x78),
                number: Color32::from_rgb(0x2a, 0xac, 0xb8),
                key: Color32::from_rgb(0x56, 0xa8, 0xf5),
            }
        } else {
            Self {
                normal: palette.code_fg,
                keyword: Color32::from_rgb(0x00, 0x33, 0xb3),
                ty: Color32::from_rgb(0x00, 0x62, 0x7a),
                string: Color32::from_rgb(0x06, 0x7d, 0x17),
                comment: Color32::from_rgb(0x6e, 0x76, 0x81),
                tag: Color32::from_rgb(0x9e, 0x6a, 0x03),
                number: Color32::from_rgb(0x17, 0x50, 0xeb),
                key: Color32::from_rgb(0x87, 0x10, 0x94),
            }
        }
    }
}

fn push_span(job: &mut LayoutJob, text: &str, font: &FontId, color: Color32) {
    if !text.is_empty() {
        job.append(text, 0.0, TextFormat::simple(font.clone(), color));
    }
}

fn is_cstyle_keyword(w: &str) -> bool {
    matches!(
        w,
        "try"
            | "catch"
            | "finally"
            | "if"
            | "else"
            | "return"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "break"
            | "continue"
            | "new"
            | "class"
            | "public"
            | "private"
            | "protected"
            | "static"
            | "final"
            | "void"
            | "var"
            | "let"
            | "const"
            | "function"
            | "async"
            | "await"
            | "echo"
            | "eval"
            | "using"
            | "namespace"
            | "import"
            | "package"
            | "extends"
            | "implements"
            | "throw"
            | "throws"
            | "true"
            | "false"
            | "null"
            | "nil"
            | "this"
            | "byte"
            | "int"
            | "long"
            | "boolean"
            | "bool"
            | "string"
            | "object"
            | "foreach"
            | "in"
            | "require"
            | "module"
            | "exports"
    )
}

fn is_cstyle_builtin_type(w: &str) -> bool {
    matches!(
        w,
        "String"
            | "Object"
            | "Class"
            | "Thread"
            | "Throwable"
            | "Exception"
            | "Integer"
            | "ClassLoader"
            | "ByteArrayOutputStream"
            | "InputStream"
            | "Method"
            | "System"
            | "Convert"
            | "Encoding"
            | "Assembly"
            | "HttpContext"
            | "Buffer"
            | "require"
            | "request"
            | "response"
            | "application"
            | "pageContext"
            | "session"
            | "out"
            | "Request"
            | "Response"
            | "Server"
    )
}

fn highlight_yaml_line(job: &mut LayoutJob, line: &str, font: &FontId, c: &SyntaxColors) {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        push_span(job, line, font, c.comment);
        return;
    }
    if let Some(colon_idx) = line.find(':') {
        let before = &line[..colon_idx];
        let is_key = !before.trim().is_empty()
            && !before.trim_start().starts_with('"')
            && !before.trim_start().starts_with('\'');
        if is_key {
            let lead_ws_len = before.len() - before.trim_start().len();
            if lead_ws_len > 0 {
                push_span(job, &before[..lead_ws_len], font, c.normal);
            }
            let key_part = &before[lead_ws_len..];
            if let Some(rest_after_dash) = key_part.strip_prefix("- ") {
                push_span(job, "- ", font, c.tag);
                push_span(job, rest_after_dash, font, c.key);
            } else {
                push_span(job, key_part, font, c.key);
            }
            push_span(job, ":", font, c.normal);
            highlight_yaml_value(job, &line[colon_idx + 1..], font, c);
            return;
        }
    }
    if let Some(idx) = line.find("- ") {
        if line[..idx].chars().all(char::is_whitespace) {
            push_span(job, &line[..idx], font, c.normal);
            push_span(job, "- ", font, c.tag);
            highlight_yaml_value(job, &line[idx + 2..], font, c);
            return;
        }
    }
    highlight_yaml_value(job, line, font, c);
}

fn highlight_yaml_value(job: &mut LayoutJob, val: &str, font: &FontId, c: &SyntaxColors) {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        push_span(job, val, font, c.normal);
        return;
    }
    if val.contains("@@@CHANNEL") {
        let mut rest = val;
        while let Some(pos) = rest.find("@@@CHANNEL") {
            push_span(job, &rest[..pos], font, c.string);
            push_span(job, "@@@CHANNEL", font, c.tag);
            rest = &rest[pos + "@@@CHANNEL".len()..];
        }
        push_span(job, rest, font, c.string);
        return;
    }
    if (trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('\'') && trimmed.ends_with('\''))
    {
        push_span(job, val, font, c.string);
    } else if matches!(trimmed, "true" | "false" | "null" | "~")
        || trimmed.chars().all(|ch| ch.is_ascii_digit())
    {
        push_span(job, val, font, c.number);
    } else if val.contains("->") {
        let mut rest = val;
        while let Some(pos) = rest.find("->") {
            push_span(job, &rest[..pos], font, c.ty);
            push_span(job, "->", font, c.keyword);
            rest = &rest[pos + 2..];
        }
        push_span(job, rest, font, c.ty);
    } else {
        push_span(job, val, font, c.string);
    }
}

fn highlight_json_line(job: &mut LayoutJob, line: &str, font: &FontId, c: &SyntaxColors) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let after = line[i..].trim_start();
            let color = if after.starts_with(':') {
                c.key
            } else {
                c.string
            };
            push_span(job, &line[start..i], font, color);
        } else if b.is_ascii_digit()
            || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            push_span(job, &line[start..i], font, c.number);
        } else if line[i..].starts_with("true")
            || line[i..].starts_with("false")
            || line[i..].starts_with("null")
        {
            let kw = if line[i..].starts_with("false") { 5 } else { 4 };
            push_span(job, &line[i..i + kw], font, c.keyword);
            i += kw;
        } else {
            let ch = line[i..].chars().next().unwrap_or(' ');
            let next = i + ch.len_utf8();
            let color = if matches!(ch, '{' | '}' | '[' | ']') {
                c.tag
            } else {
                c.normal
            };
            push_span(job, &line[i..next], font, color);
            i = next;
        }
    }
}

fn highlight_cstyle_line(job: &mut LayoutJob, line: &str, font: &FontId, c: &SyntaxColors) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &line[i..];
        if rest.starts_with("//") {
            push_span(job, rest, font, c.comment);
            return;
        }
        if let Some(after_open) = rest.strip_prefix("/*") {
            if let Some(end) = after_open.find("*/") {
                let stop = i + 2 + end + 2;
                push_span(job, &line[i..stop], font, c.comment);
                i = stop;
            } else {
                push_span(job, rest, font, c.comment);
                return;
            }
            continue;
        }
        let mut matched_tag = false;
        for tag in ["<%@", "<%=", "<%", "%>", "<?php", "<?=", "?>"] {
            if rest.starts_with(tag) {
                push_span(job, tag, font, c.tag);
                i += tag.len();
                matched_tag = true;
                break;
            }
        }
        if matched_tag {
            continue;
        }
        if let Some(after_open) = rest.strip_prefix("{{") {
            if let Some(end) = after_open.find("}}") {
                let stop = i + 2 + end + 2;
                push_span(job, &line[i..stop], font, c.tag);
                i = stop;
                continue;
            }
        }
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let quote = b;
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_span(job, &line[start..i], font, c.string);
        } else if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            let word = &line[start..i];
            let color = if is_cstyle_keyword(word) {
                c.keyword
            } else if is_cstyle_builtin_type(word) {
                c.ty
            } else {
                c.normal
            };
            push_span(job, word, font, color);
        } else if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_hexdigit() || matches!(bytes[i], b'x' | b'X' | b'.' | b'L'))
            {
                i += 1;
            }
            push_span(job, &line[start..i], font, c.number);
        } else {
            let ch = rest.chars().next().unwrap_or(' ');
            let next = i + ch.len_utf8();
            push_span(job, &line[i..next], font, c.normal);
            i = next;
        }
    }
}

/// Build a JetBrains-palette syntax-highlighted `LayoutJob`.
/// Automatically falls back to plain monospace when `text.len() > SYNTAX_HIGHLIGHT_MAX_BYTES` (64KB).
pub fn build_syntax_layout_job(
    text: &str,
    lang: CodeLang,
    font: FontId,
    palette: &Palette,
    wrap_width: f32,
) -> LayoutJob {
    if text.len() > SYNTAX_HIGHLIGHT_MAX_BYTES {
        let mut job = LayoutJob::simple(text.to_owned(), font, palette.code_fg, wrap_width);
        job.wrap.max_width = wrap_width;
        return job;
    }

    let resolved = match lang {
        CodeLang::Auto => {
            let trimmed = text.trim_start();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                CodeLang::Json
            } else if trimmed.starts_with("supportPayload:")
                || trimmed.starts_with("name:")
                || trimmed.starts_with("request:")
            {
                CodeLang::Yaml
            } else {
                CodeLang::CStyle
            }
        }
        other => other,
    };

    if resolved == CodeLang::Plain {
        let mut job = LayoutJob::simple(text.to_owned(), font, palette.code_fg, wrap_width);
        job.wrap.max_width = wrap_width;
        return job;
    }

    let colors = SyntaxColors::from_palette(palette);
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let lines: Vec<&str> = text.split('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
        match resolved {
            CodeLang::Yaml => highlight_yaml_line(&mut job, line, &font, &colors),
            CodeLang::Json => highlight_json_line(&mut job, line, &font, &colors),
            CodeLang::CStyle | CodeLang::Auto => {
                highlight_cstyle_line(&mut job, line, &font, &colors)
            }
            CodeLang::Plain => push_span(&mut job, line, &font, colors.normal),
        }
        if idx + 1 < lines.len() {
            push_span(&mut job, "\n", &font, colors.normal);
        }
    }
    job
}

/// Thin compatibility wrapper delegating to `build_syntax_layout_job`.
pub fn highlight_code_layout_job(
    palette: &Palette,
    text: &str,
    lang: &str,
    wrap_width: f32,
    font_size: f32,
) -> LayoutJob {
    let code_lang = match lang.trim().to_ascii_lowercase().as_str() {
        "plain" | "text" | "txt" | "log" => CodeLang::Plain,
        "yaml" | "yml" | "profile" => CodeLang::Yaml,
        "json" => CodeLang::Json,
        "java" | "jsp" | "jspx" | "php" | "cs" | "csharp" | "c#" | "ashx" | "aspx" | "asp"
        | "cshtml" | "js" | "mjs" | "ts" | "c" | "cpp" | "cstyle" | "template" | "tpl" | "sql" => {
            CodeLang::CStyle
        }
        "" | "auto" => CodeLang::Auto,
        other => detect_code_lang(other),
    };
    build_syntax_layout_job(
        text,
        code_lang,
        FontId::monospace(font_size),
        palette,
        wrap_width,
    )
}

pub fn key_value_row(ui: &mut Ui, palette: &Palette, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{key}:"))
                .size(metrics::FONT_SM)
                .color(palette.text_muted),
        );
        ui.label(
            RichText::new(value)
                .size(metrics::FONT_SM)
                .monospace()
                .color(palette.text_primary),
        );
    });
}

/// Compact semantic error banner with left `3px` danger bar, wrapped text, copy button, and icon close.
/// Returns `true` if dismissed.
pub fn error_banner(ui: &mut Ui, palette: &Palette, message: &str) -> bool {
    let mut dismissed = false;
    let avail_w = ui.available_width().max(120.0);
    let frame_resp = Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border_strong))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin {
            left: 11,
            right: 6,
            top: 5,
            bottom: 5,
        })
        .show(ui, |ui| {
            let inner_w = (avail_w - 17.0).max(80.0);
            ui.set_max_width(inner_w);
            ui.set_min_width(inner_w);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if icon_button(ui, palette, IconKind::Close, 12.0, "关闭").clicked() {
                    dismissed = true;
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("复制")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        )
                        .frame(false)
                        .min_size(vec2(0.0, metrics::CONTROL_H)),
                    )
                    .on_hover_text("复制错误信息")
                    .clicked()
                {
                    copy_to_clipboard(ui.ctx(), message);
                }
                let msg_w = ui.available_width().max(40.0);
                ui.allocate_ui_with_layout(
                    vec2(msg_w, metrics::CONTROL_H),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        ui.set_max_width(msg_w);
                        ui.vertical(|ui| {
                            ui.add_space(5.0);
                            paint_icon(ui, IconKind::Alert, 13.0, palette.danger);
                        });
                        ui.vertical(|ui| {
                            ui.set_max_width((msg_w - 20.0).max(24.0));
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(message)
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_primary),
                                )
                                .wrap(),
                            );
                        });
                    },
                );
            });
        });

    let r = frame_resp.response.rect;
    let bar = Rect::from_min_max(
        pos2(r.left() + 0.5, r.top() + 0.5),
        pos2(r.left() + 3.5, r.bottom() - 0.5),
    );
    ui.painter().rect_filled(
        bar,
        CornerRadius {
            nw: metrics::RADIUS_CTRL,
            sw: metrics::RADIUS_CTRL,
            ne: 0,
            se: 0,
        },
        palette.danger,
    );
    dismissed
}

pub fn copy_to_clipboard(ctx: &egui::Context, text: &str) {
    ctx.copy_text(text.to_string());
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    format!("{val:.1} {}", UNITS[idx])
}

pub fn format_ts_hms(ts_ms: u64) -> String {
    let secs = (ts_ms / 1000) as i64;
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "00:00:00".to_string())
}

pub fn format_ts_datetime(ts_ms: u64) -> String {
    let secs = (ts_ms / 1000) as i64;
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "-".to_string())
}

/// Crisp 1.25px linear vector icons painted directly on `egui::Painter` (IDEA New UI style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconKind {
    Info,
    Terminal,
    Console,
    Folder,
    File,
    Database,
    Network,
    Tunnel,
    Forward,
    Repeater,
    Plugin,
    Code,
    Shield,
    Process,
    Audit,
    Note,
    Refresh,
    Upload,
    Download,
    Plus,
    Play,
    Stop,
    Copy,
    Trash,
    ChevronRight,
    ChevronDown,
    Search,
    SidebarToggle,
    Menu,
    Edit,
    ArrowUp,
    Zap,
    Sun,
    Moon,
    Settings,
    Close,
    Check,
    Target,
    Cpu,
    Layers,
    Alert,
}

impl IconKind {
    pub const ALL: &'static [IconKind] = &[
        IconKind::Info,
        IconKind::Terminal,
        IconKind::Console,
        IconKind::Folder,
        IconKind::File,
        IconKind::Database,
        IconKind::Network,
        IconKind::Tunnel,
        IconKind::Forward,
        IconKind::Repeater,
        IconKind::Plugin,
        IconKind::Code,
        IconKind::Shield,
        IconKind::Process,
        IconKind::Audit,
        IconKind::Note,
        IconKind::Refresh,
        IconKind::Upload,
        IconKind::Download,
        IconKind::Plus,
        IconKind::Play,
        IconKind::Stop,
        IconKind::Copy,
        IconKind::Trash,
        IconKind::ChevronRight,
        IconKind::ChevronDown,
        IconKind::Search,
        IconKind::SidebarToggle,
        IconKind::Menu,
        IconKind::Edit,
        IconKind::ArrowUp,
        IconKind::Zap,
        IconKind::Sun,
        IconKind::Moon,
        IconKind::Settings,
        IconKind::Close,
        IconKind::Check,
        IconKind::Target,
        IconKind::Cpu,
        IconKind::Layers,
        IconKind::Alert,
    ];
}

pub fn tab_icon(tab: WorkbenchTab) -> IconKind {
    match tab {
        WorkbenchTab::BaseInfo => IconKind::Info,
        WorkbenchTab::CmdExec => IconKind::Console,
        WorkbenchTab::InteractiveShell => IconKind::Terminal,
        WorkbenchTab::FileManager => IconKind::Folder,
        WorkbenchTab::Database => IconKind::Database,
        WorkbenchTab::Repeater => IconKind::Repeater,
        WorkbenchTab::Network => IconKind::Network,
        WorkbenchTab::Tunnels => IconKind::Tunnel,
        WorkbenchTab::PortForward => IconKind::Forward,
        WorkbenchTab::TaskManager => IconKind::Process,
        WorkbenchTab::CodeRunner => IconKind::Code,
        WorkbenchTab::JavaTools | WorkbenchTab::CSharpTools => IconKind::Layers,
        WorkbenchTab::JvmChildProcess
        | WorkbenchTab::BofLoader
        | WorkbenchTab::ReflectiveDll
        | WorkbenchTab::ShellcodeLoader => IconKind::Cpu,
        WorkbenchTab::MemshellInjector => IconKind::Shield,
        WorkbenchTab::MemorySpider => IconKind::Target,
        WorkbenchTab::PotatoTool => IconKind::Zap,
        WorkbenchTab::Mimikatz => IconKind::Target,
        WorkbenchTab::NetRecon => IconKind::Network,
        WorkbenchTab::Useradd => IconKind::Layers,
        WorkbenchTab::ExternalTools => IconKind::Plugin,
        WorkbenchTab::Audit => IconKind::Audit,
        WorkbenchTab::Note => IconKind::Note,
    }
}

/// Draw a `1px` full-width horizontal structural divider (`palette.divider`).
pub fn hline(ui: &mut Ui, palette: &Palette) {
    let w = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 1.0), egui::Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.center().y),
            pos2(rect.right(), rect.center().y),
        ],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

/// Draw a `1px` vertical structural divider (`palette.divider`).
pub fn vline(ui: &mut Ui, palette: &Palette) {
    let h = ui.available_height().max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, h), egui::Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.center().x, rect.top()),
            pos2(rect.center().x, rect.bottom()),
        ],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

/// Flat edge-to-edge bar frame without outer rounded card borders.
pub fn flat_bar_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 4))
}

/// Allocate `size x size` and paint a centered vector icon; returns the `Response`.
pub fn paint_icon(ui: &mut Ui, kind: IconKind, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_icon_in_rect(ui.painter(), rect, kind, color);
    }
    resp
}

/// Clickable icon-only flat button with crisp hover highlight and tooltip.
pub fn icon_button(
    ui: &mut Ui,
    palette: &Palette,
    kind: IconKind,
    size: f32,
    tip: &str,
) -> egui::Response {
    let btn_size = Vec2::splat((size + 10.0).max(metrics::CONTROL_H));
    let (rect, resp) = ui.allocate_exact_size(btn_size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        if enabled && resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.bg_hover,
            );
        }
        let fg = if !enabled {
            palette.disabled_fg_for_faded_ui()
        } else if resp.hovered() {
            palette.text_primary
        } else {
            palette.text_muted
        };
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(size));
        paint_icon_in_rect(ui.painter(), icon_rect, kind, fg);
    }
    resp.on_hover_text(tip)
}

/// Paint any `IconKind` vector glyph inside `rect` with `1.25px–1.65px` stroke precision.
pub fn paint_icon_in_rect(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let b = rect.shrink(rect.width() * 0.08);
    let sw = (rect.width() / 14.0 * metrics::STROKE_ICON).clamp(metrics::STROKE_ICON, 1.65);
    let st = Stroke::new(sw, color);
    let p =
        |fx: f32, fy: f32| -> Pos2 { pos2(b.left() + b.width() * fx, b.top() + b.height() * fy) };
    let c = b.center();
    let r = b.width().min(b.height()) * 0.5;

    match kind {
        IconKind::Info => {
            painter.circle_stroke(c, r * 0.90, st);
            painter.circle_filled(p(0.50, 0.29), (sw * 0.65).max(0.95), color);
            painter.line_segment([p(0.43, 0.46), p(0.50, 0.46)], st);
            painter.line_segment([p(0.50, 0.46), p(0.50, 0.74)], st);
            painter.line_segment([p(0.41, 0.74), p(0.59, 0.74)], st);
        }
        IconKind::Terminal => {
            painter.rect_stroke(
                b.shrink(b.width() * 0.04),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
            painter.add(PathShape::line(
                vec![p(0.24, 0.34), p(0.46, 0.50), p(0.24, 0.66)],
                st,
            ));
            painter.line_segment([p(0.52, 0.66), p(0.76, 0.66)], st);
        }
        IconKind::Console => {
            painter.add(PathShape::line(
                vec![p(0.18, 0.28), p(0.48, 0.50), p(0.18, 0.72)],
                st,
            ));
            painter.line_segment([p(0.52, 0.72), p(0.86, 0.72)], st);
        }
        IconKind::Folder => {
            let pts = vec![
                p(0.08, 0.22),
                p(0.40, 0.22),
                p(0.50, 0.34),
                p(0.92, 0.34),
                p(0.92, 0.84),
                p(0.08, 0.84),
            ];
            painter.add(PathShape::closed_line(pts, st));
        }
        IconKind::File => {
            let pts = vec![
                p(0.18, 0.10),
                p(0.62, 0.10),
                p(0.82, 0.30),
                p(0.82, 0.90),
                p(0.18, 0.90),
            ];
            painter.add(PathShape::closed_line(pts, st));
            painter.add(PathShape::line(
                vec![p(0.62, 0.10), p(0.62, 0.30), p(0.82, 0.30)],
                st,
            ));
        }
        IconKind::Database => {
            let top_rx = b.width() * 0.38;
            let top_ry = b.height() * 0.14;
            let top_c = p(0.5, 0.24);
            painter.add(ellipse_stroke_shape(top_c, top_rx, top_ry, st));
            painter.line_segment(
                [
                    pos2(top_c.x - top_rx, top_c.y),
                    pos2(top_c.x - top_rx, b.bottom() - top_ry),
                ],
                st,
            );
            painter.line_segment(
                [
                    pos2(top_c.x + top_rx, top_c.y),
                    pos2(top_c.x + top_rx, b.bottom() - top_ry),
                ],
                st,
            );
            painter.add(half_ellipse_bottom(p(0.5, 0.50), top_rx, top_ry, st));
            painter.add(half_ellipse_bottom(
                pos2(c.x, b.bottom() - top_ry),
                top_rx,
                top_ry,
                st,
            ));
        }
        IconKind::Network => {
            painter.circle_stroke(c, r * 0.90, st);
            painter.line_segment([p(0.10, 0.50), p(0.90, 0.50)], st);
            painter.add(ellipse_stroke_shape(c, r * 0.42, r * 0.90, st));
        }
        IconKind::Tunnel => {
            painter.line_segment([p(0.14, 0.35), p(0.84, 0.35)], st);
            painter.add(PathShape::line(
                vec![p(0.66, 0.19), p(0.84, 0.35), p(0.66, 0.51)],
                st,
            ));
            painter.line_segment([p(0.86, 0.65), p(0.16, 0.65)], st);
            painter.add(PathShape::line(
                vec![p(0.34, 0.49), p(0.16, 0.65), p(0.34, 0.81)],
                st,
            ));
        }
        IconKind::Forward => {
            painter.add(PathShape::line(
                vec![p(0.16, 0.78), p(0.16, 0.34), p(0.84, 0.34)],
                st,
            ));
            painter.add(PathShape::line(
                vec![p(0.64, 0.16), p(0.84, 0.34), p(0.64, 0.52)],
                st,
            ));
        }
        IconKind::Repeater => {
            let pts = vec![p(0.12, 0.46), p(0.88, 0.16), p(0.62, 0.88), p(0.46, 0.56)];
            painter.add(PathShape::closed_line(pts, st));
            painter.line_segment([p(0.46, 0.56), p(0.88, 0.16)], st);
        }
        IconKind::Plugin => {
            painter.rect_stroke(
                Rect::from_min_max(p(0.16, 0.28), p(0.84, 0.86)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(0.34, 0.12), p(0.34, 0.28)], st);
            painter.line_segment([p(0.66, 0.12), p(0.66, 0.28)], st);
            painter.line_segment([p(0.38, 0.56), p(0.62, 0.56)], st);
        }
        IconKind::Code => {
            painter.add(PathShape::line(
                vec![p(0.32, 0.26), p(0.10, 0.50), p(0.32, 0.74)],
                st,
            ));
            painter.add(PathShape::line(
                vec![p(0.68, 0.26), p(0.90, 0.50), p(0.68, 0.74)],
                st,
            ));
            painter.line_segment([p(0.56, 0.20), p(0.44, 0.80)], st);
        }
        IconKind::Shield => {
            let pts = vec![
                p(0.50, 0.10),
                p(0.84, 0.22),
                p(0.82, 0.54),
                p(0.50, 0.90),
                p(0.18, 0.54),
                p(0.16, 0.22),
            ];
            painter.add(PathShape::closed_line(pts, st));
        }
        IconKind::Process => {
            painter.add(PathShape::line(
                vec![
                    p(0.08, 0.54),
                    p(0.28, 0.54),
                    p(0.42, 0.22),
                    p(0.58, 0.78),
                    p(0.72, 0.44),
                    p(0.92, 0.44),
                ],
                st,
            ));
        }
        IconKind::Audit => {
            painter.rect_stroke(
                Rect::from_min_max(p(0.16, 0.12), p(0.84, 0.88)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(0.32, 0.34), p(0.68, 0.34)], st);
            painter.line_segment([p(0.32, 0.52), p(0.68, 0.52)], st);
            painter.line_segment([p(0.32, 0.70), p(0.56, 0.70)], st);
        }
        IconKind::Note => {
            let pts = vec![
                p(0.16, 0.14),
                p(0.84, 0.14),
                p(0.84, 0.60),
                p(0.58, 0.86),
                p(0.16, 0.86),
            ];
            painter.add(PathShape::closed_line(pts, st));
            painter.add(PathShape::line(
                vec![p(0.58, 0.86), p(0.58, 0.60), p(0.84, 0.60)],
                st,
            ));
            painter.line_segment([p(0.30, 0.34), p(0.70, 0.34)], st);
            painter.line_segment([p(0.30, 0.50), p(0.52, 0.50)], st);
        }
        IconKind::Refresh => {
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let ang = std::f32::consts::PI * (-0.2 + 1.55 * (i as f32 / 16.0));
                    pos2(c.x + r * 0.82 * ang.cos(), c.y + r * 0.82 * ang.sin())
                })
                .collect();
            painter.add(PathShape::line(pts, st));
            painter.add(PathShape::line(
                vec![p(0.64, 0.14), p(0.86, 0.24), p(0.74, 0.44)],
                st,
            ));
        }
        IconKind::Upload => {
            painter.line_segment([p(0.50, 0.68), p(0.50, 0.16)], st);
            painter.add(PathShape::line(
                vec![p(0.28, 0.36), p(0.50, 0.16), p(0.72, 0.36)],
                st,
            ));
            painter.add(PathShape::line(
                vec![p(0.16, 0.66), p(0.16, 0.84), p(0.84, 0.84), p(0.84, 0.66)],
                st,
            ));
        }
        IconKind::Download => {
            painter.line_segment([p(0.50, 0.16), p(0.50, 0.68)], st);
            painter.add(PathShape::line(
                vec![p(0.28, 0.48), p(0.50, 0.68), p(0.72, 0.48)],
                st,
            ));
            painter.add(PathShape::line(
                vec![p(0.16, 0.66), p(0.16, 0.84), p(0.84, 0.84), p(0.84, 0.66)],
                st,
            ));
        }
        IconKind::Plus => {
            painter.line_segment([p(0.50, 0.18), p(0.50, 0.82)], st);
            painter.line_segment([p(0.18, 0.50), p(0.82, 0.50)], st);
        }
        IconKind::Play => {
            let pts = vec![p(0.26, 0.18), p(0.82, 0.50), p(0.26, 0.82)];
            painter.add(PathShape::closed_line(pts, st));
        }
        IconKind::Stop => {
            painter.rect_filled(
                Rect::from_min_max(p(0.24, 0.24), p(0.76, 0.76)),
                CornerRadius::same(metrics::RADIUS_INSET),
                color,
            );
        }
        IconKind::Copy => {
            painter.rect_stroke(
                Rect::from_min_max(p(0.32, 0.14), p(0.86, 0.68)),
                CornerRadius::same(1),
                st,
                egui::StrokeKind::Middle,
            );
            painter.add(PathShape::line(
                vec![
                    p(0.32, 0.30),
                    p(0.16, 0.30),
                    p(0.16, 0.86),
                    p(0.70, 0.86),
                    p(0.70, 0.68),
                ],
                st,
            ));
        }
        IconKind::Trash => {
            painter.line_segment([p(0.18, 0.26), p(0.82, 0.26)], st);
            painter.add(PathShape::line(
                vec![p(0.36, 0.26), p(0.40, 0.14), p(0.60, 0.14), p(0.64, 0.26)],
                st,
            ));
            painter.add(PathShape::line(
                vec![p(0.24, 0.26), p(0.28, 0.86), p(0.72, 0.86), p(0.76, 0.26)],
                st,
            ));
            painter.line_segment([p(0.42, 0.42), p(0.42, 0.70)], st);
            painter.line_segment([p(0.58, 0.42), p(0.58, 0.70)], st);
        }
        IconKind::ChevronRight => {
            painter.add(PathShape::line(
                vec![p(0.34, 0.22), p(0.66, 0.50), p(0.34, 0.78)],
                st,
            ));
        }
        IconKind::ChevronDown => {
            painter.add(PathShape::line(
                vec![p(0.22, 0.34), p(0.50, 0.66), p(0.78, 0.34)],
                st,
            ));
        }
        IconKind::Search => {
            let sc = p(0.44, 0.44);
            painter.circle_stroke(sc, r * 0.56, st);
            painter.line_segment([p(0.66, 0.66), p(0.88, 0.88)], st);
        }
        IconKind::SidebarToggle => {
            painter.rect_stroke(
                Rect::from_min_max(p(0.12, 0.16), p(0.88, 0.84)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(0.38, 0.16), p(0.38, 0.84)], st);
        }
        IconKind::Menu => {
            painter.line_segment([p(0.16, 0.26), p(0.84, 0.26)], st);
            painter.line_segment([p(0.16, 0.50), p(0.84, 0.50)], st);
            painter.line_segment([p(0.16, 0.74), p(0.84, 0.74)], st);
        }
        IconKind::Edit => {
            painter.add(PathShape::line(
                vec![
                    p(0.18, 0.82),
                    p(0.24, 0.60),
                    p(0.70, 0.14),
                    p(0.86, 0.30),
                    p(0.40, 0.76),
                    p(0.18, 0.82),
                ],
                st,
            ));
        }
        IconKind::ArrowUp => {
            painter.line_segment([p(0.50, 0.84), p(0.50, 0.18)], st);
            painter.add(PathShape::line(
                vec![p(0.24, 0.42), p(0.50, 0.18), p(0.76, 0.42)],
                st,
            ));
        }
        IconKind::Zap => {
            let pts = vec![
                p(0.56, 0.12),
                p(0.22, 0.54),
                p(0.48, 0.54),
                p(0.42, 0.88),
                p(0.78, 0.44),
                p(0.52, 0.44),
            ];
            painter.add(PathShape::closed_line(pts, st));
        }
        IconKind::Sun => {
            painter.circle_stroke(c, r * 0.44, st);
            for (dx, dy) in [
                (0.0, -1.0),
                (0.0, 1.0),
                (-1.0, 0.0),
                (1.0, 0.0),
                (-0.7, -0.7),
                (0.7, -0.7),
                (-0.7, 0.7),
                (0.7, 0.7),
            ] {
                let p0 = pos2(c.x + dx * r * 0.66, c.y + dy * r * 0.66);
                let p1 = pos2(c.x + dx * r * 0.90, c.y + dy * r * 0.90);
                painter.line_segment([p0, p1], st);
            }
        }
        IconKind::Moon => {
            let pts = vec![
                p(0.64, 0.14),
                p(0.42, 0.24),
                p(0.32, 0.46),
                p(0.38, 0.70),
                p(0.58, 0.84),
                p(0.82, 0.80),
                p(0.64, 0.72),
                p(0.54, 0.52),
                p(0.58, 0.30),
            ];
            painter.add(PathShape::closed_line(pts, st));
        }
        IconKind::Settings => {
            painter.circle_stroke(c, r * 0.28, st);
            painter.circle_stroke(c, r * 0.62, st);
            for i in 0..8 {
                let ang = (i as f32 / 8.0) * std::f32::consts::TAU;
                let (cs, sn) = (ang.cos(), ang.sin());
                let p0 = pos2(c.x + cs * r * 0.62, c.y + sn * r * 0.62);
                let p1 = pos2(c.x + cs * r * 0.90, c.y + sn * r * 0.90);
                painter.line_segment([p0, p1], st);
            }
        }
        IconKind::Close => {
            painter.line_segment([p(0.22, 0.22), p(0.78, 0.78)], st);
            painter.line_segment([p(0.78, 0.22), p(0.22, 0.78)], st);
        }
        IconKind::Check => {
            painter.add(PathShape::line(
                vec![p(0.18, 0.54), p(0.42, 0.78), p(0.84, 0.26)],
                st,
            ));
        }
        IconKind::Target => {
            painter.circle_stroke(c, r * 0.80, st);
            painter.circle_stroke(c, r * 0.40, st);
            painter.circle_filled(c, (sw * 0.65).max(0.95), color);
            for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
                let p0 = pos2(c.x + dx * r * 0.78, c.y + dy * r * 0.78);
                let p1 = pos2(c.x + dx * r * 0.98, c.y + dy * r * 0.98);
                painter.line_segment([p0, p1], st);
            }
        }
        IconKind::Cpu => {
            painter.rect_stroke(
                Rect::from_min_max(p(0.26, 0.26), p(0.74, 0.74)),
                CornerRadius::same(1),
                st,
                egui::StrokeKind::Middle,
            );
            painter.rect_stroke(
                Rect::from_min_max(p(0.42, 0.42), p(0.58, 0.58)),
                CornerRadius::ZERO,
                st,
                egui::StrokeKind::Middle,
            );
            for t in [0.38, 0.62] {
                painter.line_segment([p(t, 0.10), p(t, 0.26)], st);
                painter.line_segment([p(t, 0.74), p(t, 0.90)], st);
                painter.line_segment([p(0.10, t), p(0.26, t)], st);
                painter.line_segment([p(0.74, t), p(0.90, t)], st);
            }
        }
        IconKind::Layers => {
            let top = vec![p(0.50, 0.14), p(0.88, 0.34), p(0.50, 0.54), p(0.12, 0.34)];
            painter.add(PathShape::closed_line(top, st));
            painter.add(PathShape::line(
                vec![p(0.14, 0.54), p(0.50, 0.72), p(0.86, 0.54)],
                st,
            ));
            painter.add(PathShape::line(
                vec![p(0.14, 0.72), p(0.50, 0.90), p(0.86, 0.72)],
                st,
            ));
        }
        IconKind::Alert => {
            let tri = vec![p(0.50, 0.12), p(0.90, 0.84), p(0.10, 0.84)];
            painter.add(PathShape::closed_line(tri, st));
            painter.line_segment([p(0.50, 0.38), p(0.50, 0.59)], st);
            painter.circle_filled(p(0.50, 0.71), (sw * 0.62).max(0.95), color);
        }
    }
}

fn ellipse_stroke_shape(center: Pos2, rx: f32, ry: f32, stroke: Stroke) -> PathShape {
    let pts: Vec<Pos2> = (0..20)
        .map(|i| {
            let a = (i as f32 / 20.0) * std::f32::consts::TAU;
            pos2(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect();
    PathShape::closed_line(pts, stroke)
}

fn half_ellipse_bottom(center: Pos2, rx: f32, ry: f32, stroke: Stroke) -> PathShape {
    let pts: Vec<Pos2> = (0..=12)
        .map(|i| {
            let a = std::f32::consts::PI * (i as f32 / 12.0);
            pos2(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect();
    PathShape::line(pts, stroke)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_icons_and_workbench_tabs_render_without_panic() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for &kind in IconKind::ALL {
                    paint_icon(ui, kind, 14.0, Color32::WHITE);
                }
                for &tab in WorkbenchTab::ALL {
                    let kind = tab_icon(tab);
                    paint_icon(ui, kind, 14.0, Color32::WHITE);
                }

                let dark = crate::ui::theme::palette(crate::ui::theme::ThemeMode::Dark);
                let light = crate::ui::theme::palette(crate::ui::theme::ThemeMode::Light);
                for pal in [&dark, &light] {
                    framed_container(pal).show(ui, |ui| {
                        let _ = underline_tab(ui, pal, "测试页签", true);
                        let _ = sidebar_nav_item(ui, pal, "全部目标", Some(3), true);
                        let _ = icon_text_button(ui, pal, IconKind::Code, "载荷生成", false);
                        let _ = icon_text_button(ui, pal, IconKind::SidebarToggle, "", true);
                        paint_table_row_bg(ui, pal, true, false, 0);
                        let _ = centered_empty_state(
                            ui,
                            pal,
                            Some(IconKind::Terminal),
                            "空态标题",
                            "空态说明",
                            Some("操作"),
                        );
                        code_block_highlighted(
                            ui,
                            pal,
                            "test_hl_block",
                            Some("YAML 预览"),
                            "name: demo\n# comment\nenabled: true\n",
                            "yaml",
                            120.0,
                            true,
                        );
                    });
                }
            });
        });
    }

    #[test]
    fn confirm_dialog_and_long_error_banner_render_dark_and_light() {
        let long_msg = format!(
            "连接远程目标失败，返回详细异常栈：{}",
            "ERR_UPSTREAM_TIMEOUT_SEGMENT_".repeat(12)
        );
        assert!(long_msg.chars().count() >= 300);

        let viewport_w = 480.0_f32;
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(viewport_w, 360.0));

        for mode in [theme::ThemeMode::Dark, theme::ThemeMode::Light] {
            let ctx = egui::Context::default();
            let _ = crate::ui::fonts::configure_fonts(&ctx);
            theme::apply_theme(&ctx, mode);
            let pal = theme::palette(mode);

            assert_eq!(
                BadgeTone::Info.colors(&pal),
                (pal.accent_soft, pal.accent_text)
            );

            let huge = "String a = \"x\";\n".repeat(4500);
            assert!(huge.len() > SYNTAX_HIGHLIGHT_MAX_BYTES);
            let huge_job = build_syntax_layout_job(
                &huge,
                CodeLang::CStyle,
                FontId::monospace(metrics::FONT_SM),
                &pal,
                f32::INFINITY,
            );
            assert_eq!(huge_job.sections.len(), 1);
            assert_eq!(detect_code_lang("shell.tpl"), CodeLang::CStyle);

            // 1) Long error banner + Danger confirm dialog with bare Enter pressed (must NOT confirm).
            let mut banner_rect = Rect::NOTHING;
            let mut outcome = ConfirmDialogOutcome::Open;
            let enter_input = egui::RawInput {
                screen_rect: Some(viewport),
                events: vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            };
            let _ = ctx.run(enter_input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    banner_rect = ui
                        .scope(|ui| {
                            let _ = error_banner(ui, &pal, &long_msg);
                        })
                        .response
                        .rect;
                });
                let spec = ConfirmDialogSpec {
                    id: Id::new(("test_confirm_danger", mode.as_str())),
                    title: "确认删除目标",
                    confirm_label: "确认删除",
                    cancel_label: "取消",
                    tone: ConfirmTone::Danger,
                    busy: false,
                    busy_label: Some("删除中..."),
                    error: Some(&long_msg),
                };
                outcome = confirm_dialog_window(ctx, &pal, &spec, |ui| {
                    ui.label("确定要移除该目标吗？");
                });
            });
            assert!(
                banner_rect.left() >= 0.0 && banner_rect.right() <= viewport_w,
                "long error_banner overflowed viewport ({}..={} vs 0..={}) in {:?}",
                banner_rect.left(),
                banner_rect.right(),
                viewport_w,
                mode
            );
            assert!(
                banner_rect.height() > 36.0,
                "long error_banner did not wrap across multiple lines (h={}) in {:?}",
                banner_rect.height(),
                mode
            );
            assert_eq!(
                outcome,
                ConfirmDialogOutcome::Open,
                "Danger confirm_dialog_window must ignore bare Enter in {:?}",
                mode
            );

            // 2) Busy confirm dialog must ignore Escape.
            let mut busy_outcome = ConfirmDialogOutcome::Open;
            let esc_input = egui::RawInput {
                screen_rect: Some(viewport),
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
                let spec = ConfirmDialogSpec {
                    id: Id::new(("test_confirm_busy", mode.as_str())),
                    title: "确认删除目标",
                    confirm_label: "确认删除",
                    cancel_label: "取消",
                    tone: ConfirmTone::Danger,
                    busy: true,
                    busy_label: Some("删除中..."),
                    error: None,
                };
                busy_outcome = confirm_dialog_window(ctx, &pal, &spec, |ui| {
                    ui.label("正在删除目标...");
                });
            });
            assert_eq!(
                busy_outcome,
                ConfirmDialogOutcome::Open,
                "busy confirm_dialog_window must ignore Escape in {:?}",
                mode
            );
        }
    }
}
