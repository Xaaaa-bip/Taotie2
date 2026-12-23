//! Reusable desktop UI widgets (high-contrast badges, buttons, table headers, code blocks, banners).

use egui::{
    epaint::PathShape, pos2, vec2, Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect,
    RichText, Stroke, Ui, Vec2,
};

use crate::ui::state::{TargetConnState, WorkbenchTab};
use crate::ui::theme::Palette;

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
        if palette.mode.is_dark() {
            match self {
                BadgeTone::Neutral => (
                    Color32::from_rgb(0x31, 0x34, 0x3b),
                    Color32::from_rgb(0xc6, 0xcb, 0xd4),
                ),
                BadgeTone::Info => (
                    Color32::from_rgba_unmultiplied(0x35, 0x74, 0xf0, 56),
                    Color32::from_rgb(0x88, 0xb5, 0xff),
                ),
                BadgeTone::Success => (
                    Color32::from_rgba_unmultiplied(0x57, 0x96, 0x5c, 56),
                    Color32::from_rgb(0x7d, 0xd1, 0x83),
                ),
                BadgeTone::Warning => (
                    Color32::from_rgba_unmultiplied(0xc9, 0x93, 0x2e, 56),
                    Color32::from_rgb(0xea, 0xba, 0x58),
                ),
                BadgeTone::Danger => (
                    Color32::from_rgba_unmultiplied(0xd6, 0x5d, 0x56, 56),
                    Color32::from_rgb(0xf2, 0x89, 0x82),
                ),
            }
        } else {
            match self {
                BadgeTone::Neutral => (palette.badge_neutral_bg, palette.text_muted),
                BadgeTone::Info => (palette.accent_soft, Color32::from_rgb(0x1e, 0x56, 0xc5)),
                BadgeTone::Success => (palette.success_soft, Color32::from_rgb(0x1b, 0x5e, 0x20)),
                BadgeTone::Warning => (palette.warning_soft, Color32::from_rgb(0x92, 0x40, 0x0e)),
                BadgeTone::Danger => (palette.danger_soft, Color32::from_rgb(0xb9, 0x1c, 0x1c)),
            }
        }
    }
}

pub fn status_badge(ui: &mut Ui, palette: &Palette, text: &str, tone: BadgeTone) {
    let (bg, fg) = tone.colors(palette);
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg.linear_multiply(0.42)))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(fg));
        });
}

pub fn target_status_dot(ui: &mut Ui, palette: &Palette, state: &TargetConnState, radius: f32) {
    let color = match state {
        TargetConnState::Online { .. } => palette.success,
        TargetConnState::Testing => palette.warning,
        TargetConnState::Offline { .. } => palette.danger,
        TargetConnState::Unknown => palette.text_muted,
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(radius * 2.2), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

pub fn card_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(8))
}

pub fn card(ui: &mut Ui, palette: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    card_frame(palette).show(ui, add_contents);
}

pub fn framed_container(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(8))
}

/// Bordered inset frame for terminal output areas (`terminal_bg` + `1px` `border`).
pub fn terminal_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.terminal_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(6))
}

/// Bordered inset frame for code/log preview areas (`code_bg` + `1px` `border`).
pub fn code_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.code_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(6))
}

pub fn elevated_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(8))
}

/// Paint consistent `bg_elevated` fill and `1px` bottom border for a `TableBuilder` header row.
pub fn paint_table_header_bg(ui: &mut Ui, palette: &Palette) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, palette.bg_elevated);
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.bottom()),
            egui::pos2(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0_f32, palette.border_strong),
    );
    ui.painter().line_segment(
        [
            egui::pos2(rect.right(), rect.top() + 3.0),
            egui::pos2(rect.right(), rect.bottom() - 3.0),
        ],
        Stroke::new(1.0_f32, palette.divider),
    );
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
        Stroke::new(1.0_f32, palette.divider),
    );
}

/// Frame for custom table header strips (`bg_elevated` + `1px` border).
pub fn table_header_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .inner_margin(Margin::symmetric(8, 4))
}

pub fn section_header(ui: &mut Ui, palette: &Palette, title: &str, subtitle: Option<&str>) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(title)
                .size(14.0)
                .strong()
                .color(palette.text_primary),
        );
        if let Some(sub) = subtitle {
            if !sub.is_empty() {
                ui.label(RichText::new(sub).size(11.5).color(palette.text_muted));
            }
        }
    });
}

pub fn empty_state(ui: &mut Ui, palette: &Palette, title: &str, description: &str) {
    ui.vertical(|ui| {
        ui.add_space(10.0);
        ui.label(
            RichText::new(title)
                .size(13.0)
                .strong()
                .color(palette.text_primary),
        );
        if !description.is_empty() {
            ui.label(
                RichText::new(description)
                    .size(12.0)
                    .color(palette.text_muted),
            );
        }
        ui.add_space(4.0);
    });
}

pub fn empty_state_with_action(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    description: &str,
    action_label: &str,
) -> bool {
    let mut clicked = false;
    ui.vertical(|ui| {
        ui.add_space(10.0);
        ui.label(
            RichText::new(title)
                .size(13.0)
                .strong()
                .color(palette.text_primary),
        );
        if !description.is_empty() {
            ui.label(
                RichText::new(description)
                    .size(12.0)
                    .color(palette.text_muted),
            );
        }
        ui.add_space(4.0);
        if secondary_button(ui, palette, action_label).clicked() {
            clicked = true;
        }
    });
    clicked
}

/// Vertically and horizontally centered empty-state panel with optional icon badge and action button.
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
    let content_h = if action_label.is_some() { 104.0 } else { 70.0 };
    let top_pad = ((avail_h - content_h) * 0.38).clamp(8.0, 140.0);
    ui.vertical_centered(|ui| {
        ui.add_space(top_pad);
        if let Some(kind) = icon {
            let icon_box = Vec2::splat(34.0);
            let (rect, _) = ui.allocate_exact_size(icon_box, egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), palette.bg_elevated);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, palette.border),
                egui::StrokeKind::Middle,
            );
            paint_icon_in_rect(ui.painter(), rect.shrink(7.0), kind, palette.text_muted);
            ui.add_space(6.0);
        }
        ui.label(
            RichText::new(title)
                .size(13.5)
                .strong()
                .color(palette.text_primary),
        );
        if !description.is_empty() {
            ui.add_space(2.0);
            ui.label(
                RichText::new(description)
                    .size(12.0)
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
    let text_color = if active {
        palette.text_primary
    } else {
        palette.text_muted
    };
    let mut rt = RichText::new(text).size(12.5).color(text_color);
    if active {
        rt = rt.strong();
    }
    let btn = egui::Button::new(rt)
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(0.0, 26.0));
    let resp = ui.add(btn);
    if resp.hovered() && !active {
        ui.painter()
            .rect_filled(resp.rect, CornerRadius::same(3), palette.bg_hover);
        let text_pos = resp.rect.center();
        let galley = ui.fonts(|f| {
            f.layout_no_wrap(
                text.to_string(),
                egui::FontId::proportional(12.5),
                palette.text_primary,
            )
        });
        let draw_pos = pos2(
            text_pos.x - galley.size().x * 0.5,
            text_pos.y - galley.size().y * 0.5,
        );
        ui.painter().galley(draw_pos, galley, palette.text_primary);
    }
    if active {
        let r = resp.rect;
        ui.painter().line_segment(
            [
                pos2(r.left() + 3.0, r.bottom()),
                pos2(r.right() - 3.0, r.bottom()),
            ],
            Stroke::new(2.0_f32, palette.accent),
        );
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
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 26.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if active {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), palette.bg_selected);
            let bar = Rect::from_min_max(rect.left_top(), pos2(rect.left() + 2.5, rect.bottom()));
            ui.painter().rect_filled(bar, 0.0, palette.accent);
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), palette.bg_hover);
        }

        let fg = palette.text_primary;
        let font = egui::FontId::proportional(12.5);
        let title_galley = ui.fonts(|f| f.layout_no_wrap(text.to_string(), font.clone(), fg));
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
                f.layout_no_wrap(format!("{n}"), egui::FontId::proportional(11.5), count_fg)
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
    let font = egui::FontId::proportional(12.5);
    let fg = if !enabled {
        palette.text_disabled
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
    let h = 24.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if active && enabled {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), palette.bg_selected);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, palette.accent),
                egui::StrokeKind::Middle,
            );
        } else if enabled && resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(3), palette.bg_hover);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(1.0_f32, palette.border),
                egui::StrokeKind::Middle,
            );
        }
        let icon_color = if !enabled {
            palette.text_disabled
        } else if active {
            palette.accent_hover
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

pub fn primary_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let (fill, stroke_col, fg) = if enabled {
        (palette.accent, palette.accent, palette.text_on_accent)
    } else {
        (
            palette.bg_elevated,
            palette.border,
            palette.disabled_fg_for_faded_ui(),
        )
    };
    let btn = egui::Button::new(RichText::new(text).size(12.5).strong().color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke_col))
        .corner_radius(CornerRadius::same(3))
        .min_size(Vec2::new(0.0, 24.0));
    ui.add(btn)
}

pub fn secondary_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let fg = if enabled {
        palette.text_primary
    } else {
        palette.disabled_fg_for_faded_ui()
    };
    let btn = egui::Button::new(RichText::new(text).size(12.5).color(fg))
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(3))
        .min_size(Vec2::new(0.0, 24.0));
    ui.add(btn)
}

pub fn ghost_button(ui: &mut Ui, palette: &Palette, text: &str, active: bool) -> egui::Response {
    let enabled = ui.is_enabled();
    let fill = if active && enabled {
        palette.bg_selected
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if active && enabled {
        Stroke::new(1.0_f32, palette.accent)
    } else {
        Stroke::NONE
    };
    let fg = if enabled {
        palette.text_primary
    } else {
        palette.disabled_fg_for_faded_ui()
    };
    let btn = egui::Button::new(RichText::new(text).size(12.5).color(fg))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(3))
        .min_size(Vec2::new(0.0, 24.0));
    ui.add(btn)
}

pub fn danger_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let (fill, stroke_col, fg) = if enabled {
        let (_, bright_danger) = BadgeTone::Danger.colors(palette);
        (palette.danger_soft, bright_danger, bright_danger)
    } else {
        (
            palette.bg_elevated,
            palette.border,
            palette.disabled_fg_for_faded_ui(),
        )
    };
    let btn = egui::Button::new(RichText::new(text).size(12.5).strong().color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, stroke_col))
        .corner_radius(CornerRadius::same(3))
        .min_size(Vec2::new(0.0, 24.0));
    ui.add(btn)
}

pub fn toolbar_frame(palette: &Palette) -> Frame {
    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 5))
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
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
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
                                    .size(11.5)
                                    .strong()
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
                                    12.5,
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

/// Build a lightweight syntax-colored `LayoutJob` for Java/C#/PHP/ASP/YAML/JSON/SQL snippets.
pub fn highlight_code_layout_job(
    palette: &Palette,
    text: &str,
    lang: &str,
    wrap_width: f32,
    font_size: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;

    let font_id = egui::FontId::monospace(font_size);
    let make_fmt = |color: Color32| egui::TextFormat {
        font_id: font_id.clone(),
        color,
        ..Default::default()
    };

    let normal_col = palette.code_fg;
    let (comment_col, string_col, kw_col, key_col, num_col, dir_col) = if palette.mode.is_dark() {
        (
            Color32::from_rgb(0x7c, 0x87, 0x94),
            Color32::from_rgb(0xce, 0x91, 0x78),
            Color32::from_rgb(0x56, 0x9c, 0xd6),
            Color32::from_rgb(0x79, 0xc0, 0xff),
            Color32::from_rgb(0xb5, 0xce, 0xa8),
            Color32::from_rgb(0xdc, 0xdc, 0xaa),
        )
    } else {
        (
            Color32::from_rgb(0x5c, 0x6f, 0x5c),
            Color32::from_rgb(0xa3, 0x15, 0x15),
            Color32::from_rgb(0x00, 0x33, 0xb3),
            Color32::from_rgb(0x04, 0x51, 0xa5),
            Color32::from_rgb(0x09, 0x86, 0x58),
            Color32::from_rgb(0x79, 0x5e, 0x26),
        )
    };

    let plain_mode = matches!(lang, "plain" | "text" | "log" | "");
    if plain_mode {
        job.append(text, 0.0, make_fmt(normal_col));
        return job;
    }

    let is_yaml = matches!(lang, "yaml" | "yml");
    let is_json = lang == "json";
    let hash_comments = is_yaml || matches!(lang, "sh" | "bash" | "py" | "python" | "auto");

    for raw_line in text.split_inclusive('\n') {
        let (line, newline) = if let Some(stripped) = raw_line.strip_suffix('\n') {
            (stripped, "\n")
        } else {
            (raw_line, "")
        };

        let trimmed = line.trim_start();
        if (hash_comments && trimmed.starts_with('#'))
            || trimmed.starts_with("//")
            || trimmed.starts_with("--")
        {
            job.append(line, 0.0, make_fmt(comment_col));
            if !newline.is_empty() {
                job.append(newline, 0.0, make_fmt(normal_col));
            }
            continue;
        }

        let mut cursor = 0usize;
        if is_yaml {
            if let Some(colon_pos) = line.find(':') {
                let prefix = &line[..colon_pos];
                let after = &line[colon_pos..];
                let prefix_trim = prefix.trim_start();
                let key_part = prefix_trim.strip_prefix("- ").unwrap_or(prefix_trim);
                if !key_part.is_empty()
                    && !key_part.contains(' ')
                    && !key_part.starts_with('"')
                    && !key_part.starts_with('\'')
                    && (after == ":" || after.starts_with(": "))
                {
                    let key_start = prefix.len() - key_part.len();
                    if key_start > 0 {
                        job.append(&line[..key_start], 0.0, make_fmt(normal_col));
                    }
                    job.append(key_part, 0.0, make_fmt(key_col));
                    job.append(":", 0.0, make_fmt(normal_col));
                    cursor = colon_pos + 1;
                }
            }
        }

        let rest = &line[cursor..];
        let mut idx = 0usize;
        let bytes = rest.as_bytes();
        while idx < rest.len() {
            let b = bytes[idx];
            if b == b'/' && idx + 1 < rest.len() && bytes[idx + 1] == b'/' {
                job.append(&rest[idx..], 0.0, make_fmt(comment_col));
                break;
            }
            if hash_comments && b == b'#' && (idx == 0 || bytes[idx - 1].is_ascii_whitespace()) {
                job.append(&rest[idx..], 0.0, make_fmt(comment_col));
                break;
            }
            if b == b'"' || b == b'\'' {
                let quote = b;
                let start = idx;
                idx += 1;
                let mut escaped = false;
                while idx < rest.len() {
                    let ch = rest[idx..].chars().next().unwrap_or('\0');
                    let clen = ch.len_utf8();
                    idx += clen;
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch as u32 == quote as u32 {
                        break;
                    }
                }
                let tok = &rest[start..idx];
                let col = if is_json && rest[idx..].trim_start().starts_with(':') {
                    key_col
                } else {
                    string_col
                };
                job.append(tok, 0.0, make_fmt(col));
                continue;
            }
            if b == b'<'
                && (rest[idx..].starts_with("<%")
                    || rest[idx..].starts_with("<?php")
                    || rest[idx..].starts_with("<?="))
            {
                let len = if rest[idx..].starts_with("<?php") {
                    5
                } else if rest[idx..].starts_with("<?=") {
                    3
                } else {
                    2
                };
                job.append(&rest[idx..idx + len], 0.0, make_fmt(dir_col));
                idx += len;
                continue;
            }
            if (b == b'%' || b == b'?') && idx + 1 < rest.len() && bytes[idx + 1] == b'>' {
                job.append(&rest[idx..idx + 2], 0.0, make_fmt(dir_col));
                idx += 2;
                continue;
            }
            if b == b'@' && idx + 1 < rest.len() && bytes[idx + 1].is_ascii_alphabetic() {
                let start = idx;
                idx += 1;
                while idx < rest.len() && (bytes[idx].is_ascii_alphanumeric() || bytes[idx] == b'_')
                {
                    idx += 1;
                }
                job.append(&rest[start..idx], 0.0, make_fmt(dir_col));
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = idx;
                while idx < rest.len() && (bytes[idx].is_ascii_alphanumeric() || bytes[idx] == b'_')
                {
                    idx += 1;
                }
                let word = &rest[start..idx];
                let col = if is_code_keyword(word) {
                    kw_col
                } else {
                    normal_col
                };
                job.append(word, 0.0, make_fmt(col));
                continue;
            }
            if b.is_ascii_digit() {
                let start = idx;
                while idx < rest.len()
                    && (bytes[idx].is_ascii_hexdigit()
                        || bytes[idx] == b'x'
                        || bytes[idx] == b'X'
                        || bytes[idx] == b'.')
                {
                    idx += 1;
                }
                job.append(&rest[start..idx], 0.0, make_fmt(num_col));
                continue;
            }

            let start = idx;
            let ch = rest[idx..].chars().next().unwrap_or(' ');
            idx += ch.len_utf8();
            while idx < rest.len() {
                let nb = bytes[idx];
                if nb == b'"'
                    || nb == b'\''
                    || nb == b'/'
                    || nb == b'<'
                    || nb == b'%'
                    || nb == b'?'
                    || nb == b'@'
                    || nb == b'#'
                    || nb.is_ascii_alphanumeric()
                    || nb == b'_'
                {
                    break;
                }
                let nch = rest[idx..].chars().next().unwrap_or(' ');
                idx += nch.len_utf8();
            }
            job.append(&rest[start..idx], 0.0, make_fmt(normal_col));
        }

        if !newline.is_empty() {
            job.append(newline, 0.0, make_fmt(normal_col));
        }
    }

    job
}

fn is_code_keyword(word: &str) -> bool {
    matches!(
        word,
        "public"
            | "private"
            | "protected"
            | "internal"
            | "static"
            | "final"
            | "class"
            | "interface"
            | "struct"
            | "void"
            | "return"
            | "if"
            | "else"
            | "for"
            | "while"
            | "switch"
            | "case"
            | "break"
            | "continue"
            | "try"
            | "catch"
            | "finally"
            | "throw"
            | "throws"
            | "new"
            | "import"
            | "package"
            | "using"
            | "namespace"
            | "function"
            | "var"
            | "let"
            | "const"
            | "async"
            | "await"
            | "require"
            | "include"
            | "echo"
            | "eval"
            | "true"
            | "false"
            | "null"
            | "nil"
            | "None"
            | "True"
            | "False"
            | "String"
            | "byte"
            | "int"
            | "long"
            | "bool"
            | "boolean"
            | "SELECT"
            | "FROM"
            | "WHERE"
            | "INSERT"
            | "INTO"
            | "VALUES"
            | "UPDATE"
            | "SET"
            | "DELETE"
            | "JOIN"
            | "ORDER"
            | "BY"
            | "LIMIT"
            | "select"
            | "from"
            | "where"
            | "insert"
            | "update"
            | "delete"
    )
}

pub fn key_value_row(ui: &mut Ui, palette: &Palette, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{key}:"))
                .size(12.5)
                .color(palette.text_muted),
        );
        ui.label(
            RichText::new(value)
                .size(12.5)
                .monospace()
                .color(palette.text_primary),
        );
    });
}

/// Compact 28px error banner; returns `true` if dismissed.
pub fn error_banner(ui: &mut Ui, palette: &Palette, message: &str) -> bool {
    let mut dismissed = false;
    let (_, fg_danger) = BadgeTone::Danger.colors(palette);
    Frame::NONE
        .fill(palette.danger_soft)
        .stroke(Stroke::new(1.0_f32, fg_danger))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("[错误]").size(12.0).strong().color(fg_danger));
                ui.label(
                    RichText::new(message)
                        .size(12.5)
                        .color(palette.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("关闭").clicked() {
                        dismissed = true;
                    }
                });
            });
        });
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
        WorkbenchTab::JavaTools
        | WorkbenchTab::JvmChildProcess
        | WorkbenchTab::CSharpTools
        | WorkbenchTab::BofLoader
        | WorkbenchTab::ReflectiveDll
        | WorkbenchTab::MemshellInjector
        | WorkbenchTab::MemorySpider => IconKind::Shield,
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
        Stroke::new(1.0_f32, palette.divider),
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
        Stroke::new(1.0_f32, palette.divider),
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
    let btn_size = Vec2::splat((size + 10.0).max(24.0));
    let (rect, resp) = ui.allocate_exact_size(btn_size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        if enabled && resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), palette.bg_hover);
        }
        let fg = if !enabled {
            palette.text_disabled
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

/// Paint any `IconKind` vector glyph inside `rect` with `1.25px–1.6px` stroke precision.
pub fn paint_icon_in_rect(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let b = rect.shrink(rect.width() * 0.12);
    let sw = (rect.width() / 14.0 * 1.25).clamp(1.15, 1.75);
    let st = Stroke::new(sw, color);
    let p =
        |fx: f32, fy: f32| -> Pos2 { pos2(b.left() + b.width() * fx, b.top() + b.height() * fy) };
    let c = b.center();
    let r = b.width().min(b.height()) * 0.5;

    match kind {
        IconKind::Info => {
            painter.circle_stroke(c, r * 0.92, st);
            painter.circle_filled(p(0.5, 0.30), (sw * 0.68).max(1.0), color);
            painter.line_segment([p(0.5, 0.46), p(0.5, 0.74)], st);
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
            painter.rect_stroke(
                Rect::from_min_max(p(0.16, 0.14), p(0.84, 0.86)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([p(0.32, 0.36), p(0.68, 0.36)], st);
            painter.line_segment([p(0.32, 0.56), p(0.68, 0.56)], st);
            painter.line_segment([p(0.32, 0.72), p(0.52, 0.72)], st);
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
            painter.rect_stroke(
                Rect::from_min_max(p(0.22, 0.22), p(0.78, 0.78)),
                CornerRadius::same(1),
                st,
                egui::StrokeKind::Middle,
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
            painter.circle_stroke(c, r * 0.34, st);
            painter.circle_stroke(c, r * 0.72, st);
            for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
                let p0 = pos2(c.x + dx * r * 0.72, c.y + dy * r * 0.72);
                let p1 = pos2(c.x + dx * r * 0.95, c.y + dy * r * 0.95);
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
}
