//! Shared helpers, payload asset discovery, and result rendering for Target Workbench tabs.

use chrono::{DateTime, Local};
use egui::{RichText, Ui};
use egui_extras::{Column, TableBuilder};
use serde_json::{json, Value};

use crate::backend::{TunnelLogEntry, TunnelRecord};
use crate::ui::components::{
    build_syntax_layout_job, copy_to_clipboard, error_banner, format_ts_datetime, hline,
    paint_icon, paint_icon_in_rect, paint_table_cell_bg, paint_table_header_bg, secondary_button,
    set_table_hovered_row, sort_header_button, status_badge, table_hovered_row, toolbar_strip,
    truncate_middle, BadgeTone, CodeLang, IconKind,
};
use crate::ui::state::{DesktopAppState, TasksDrawerTab, UiEvent, WorkbenchTab};
use crate::ui::theme::{metrics, semibold_font_for, Palette};

#[derive(Default)]
pub struct WorkbenchRefreshFlag {
    pub pending: Option<WorkbenchTab>,
    pub switch_tab: Option<WorkbenchTab>,
}

pub fn request_tab_refresh(state: &mut DesktopAppState, shell_id: &str, tab: WorkbenchTab) {
    let flag = state
        .workbench_store
        .get_or_default::<WorkbenchRefreshFlag>(shell_id);
    flag.pending = Some(tab);
}

pub fn take_tab_refresh(state: &mut DesktopAppState, shell_id: &str, tab: WorkbenchTab) -> bool {
    let flag = state
        .workbench_store
        .get_or_default::<WorkbenchRefreshFlag>(shell_id);
    if flag.pending == Some(tab) {
        flag.pending = None;
        true
    } else {
        false
    }
}

#[allow(dead_code)]
pub fn request_tab_switch(state: &mut DesktopAppState, shell_id: &str, tab: WorkbenchTab) {
    let flag = state
        .workbench_store
        .get_or_default::<WorkbenchRefreshFlag>(shell_id);
    flag.switch_tab = Some(tab);
}

pub fn take_tab_switch(state: &mut DesktopAppState, shell_id: &str) -> Option<WorkbenchTab> {
    state
        .workbench_store
        .get_or_default::<WorkbenchRefreshFlag>(shell_id)
        .switch_tab
        .take()
}

pub fn pretty_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

pub fn parse_json_object(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(json!({}));
    }
    let parsed: Value = serde_json::from_str(trimmed).map_err(|e| format!("JSON 解析失败: {e}"))?;
    if !parsed.is_object() {
        return Err("JSON 必须是一个对象，例如 {}".to_string());
    }
    Ok(parsed)
}

pub fn build_module_params(method: &str, args: Value) -> Value {
    let mut map = serde_json::Map::new();
    let trimmed = method.trim();
    if !trimmed.is_empty() {
        map.insert("method".to_string(), Value::String(trimmed.to_string()));
    }
    map.insert("args".to_string(), args);
    Value::Object(map)
}

pub fn extract_task_id(val: &Value) -> Option<String> {
    for key in ["task_id", "taskId", "id"] {
        if let Some(s) = val.get(key).and_then(Value::as_str) {
            if !s.trim().is_empty() && (s.starts_with("task") || val.get("task_id").is_some()) {
                return Some(s.to_string());
            }
        }
    }
    None
}

pub fn copy_text_button(ui: &mut Ui, state: &mut DesktopAppState, text: &str, label: &str) {
    let palette = state.palette();
    if secondary_button(ui, &palette, label).clicked() {
        copy_to_clipboard(ui.ctx(), text);
        state.toast_info("已复制到剪贴板");
    }
}

pub fn status_tone(status: &str) -> BadgeTone {
    let norm = status.trim().to_ascii_lowercase();
    if matches!(
        norm.as_str(),
        "ok" | "success" | "succeeded" | "active" | "running" | "done" | "200" | "open"
    ) {
        BadgeTone::Success
    } else if norm.contains("err")
        || norm.contains("fail")
        || norm.contains("deny")
        || norm.contains("denied")
        || norm == "closed"
    {
        BadgeTone::Danger
    } else if norm.contains("warn")
        || norm.contains("timeout")
        || norm.contains("partial")
        || norm == "queued"
    {
        BadgeTone::Warning
    } else {
        BadgeTone::Neutral
    }
}

pub fn format_ms_datetime(ts_ms: u64) -> String {
    if ts_ms == 0 {
        return "-".to_string();
    }
    format_ts_datetime(ts_ms)
}

pub fn format_timestamp_str(raw: Option<&str>) -> String {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return "-".to_string();
    };
    if s.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(num) = s.parse::<u64>() {
            let ms = if s.len() <= 10 { num * 1000 } else { num };
            return format_ms_datetime(ms);
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return dt
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
    }
    s.to_string()
}

pub fn parse_host_port(raw: &str, default_empty_host: bool) -> Result<(String, u16), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("地址不能为空，格式为 host:port".to_string());
    }
    let (host, port_str) = if let Some(rest) = trimmed.strip_prefix('[') {
        let Some(end_bracket) = rest.find(']') else {
            return Err("IPv6 地址缺少右括号 ']'".to_string());
        };
        let host_part = rest[..end_bracket].trim();
        let after = &rest[end_bracket + 1..];
        let Some(port_part) = after.strip_prefix(':') else {
            return Err("IPv6 地址后缺少 :port".to_string());
        };
        (host_part, port_part.trim())
    } else {
        let Some(colon) = trimmed.rfind(':') else {
            return Err("缺少端口，格式应为 host:port，例如 127.0.0.1:1080".to_string());
        };
        let host_part = trimmed[..colon].trim();
        if host_part.contains(':') {
            return Err("IPv6 地址请用方括号包裹，例如 [::1]:1080".to_string());
        }
        (host_part, trimmed[colon + 1..].trim())
    };

    let resolved_host = if host.is_empty() {
        if default_empty_host {
            "127.0.0.1".to_string()
        } else {
            return Err("主机名不能为空".to_string());
        }
    } else {
        host.to_string()
    };

    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err("端口必须是 1..=65535 的数字".to_string());
    }
    let port: u16 = port_str
        .parse()
        .map_err(|_| "端口超出 1..=65535 范围".to_string())?;
    if port == 0 {
        return Err("端口不能为 0".to_string());
    }
    Ok((resolved_host, port))
}

pub fn format_endpoint(host: &str, port: u16) -> String {
    if host.is_empty() && port == 0 {
        return "-".to_string();
    }
    let h = if host.is_empty() { "0.0.0.0" } else { host };
    let display_h = if h.contains(':') && !h.starts_with('[') {
        format!("[{h}]")
    } else {
        h.to_string()
    };
    if port > 0 {
        format!("{display_h}:{port}")
    } else {
        display_h
    }
}

pub struct ResultAreaSpec<'a> {
    pub id_salt: &'a str,
    pub title: &'a str,
    pub loading: bool,
    pub task_id: Option<&'a str>,
    pub max_height: f32,
}

pub fn render_result_area(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    spec: ResultAreaSpec<'_>,
    output: &mut String,
    error: &mut Option<String>,
) {
    render_result_area_with_meta(ui, state, spec, None, None, output, error);
}

/// Render a single-bordered result container (header + body) with optional elapsed ms and extra meta.
pub fn render_result_area_with_meta(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    spec: ResultAreaSpec<'_>,
    elapsed_ms: Option<u64>,
    extra_meta: Option<&str>,
    output: &mut String,
    error: &mut Option<String>,
) {
    let palette = state.palette();
    if let Some(err) = error.clone() {
        if error_banner(ui, &palette, &err) {
            *error = None;
        }
        ui.add_space(4.0);
    }

    let box_h = spec.max_height.max(120.0);
    wb_bordered_panel_frame(&palette, palette.code_bg)
        .inner_margin(egui::Margin::ZERO)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            egui::Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    let hdr_w = ui.available_width();
                    if hdr_w.is_finite() && hdr_w > 0.0 {
                        ui.set_min_width(hdr_w);
                    }
                    ui.set_min_height((metrics::SUB_BAR_H - 8.0).max(16.0));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
                        ui.label(
                            RichText::new(spec.title)
                                .font(semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                        if spec.loading {
                            ui.spinner();
                            ui.label(
                                RichText::new("执行中...")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                        if let Some(ms) = elapsed_ms {
                            ui.label(
                                RichText::new(format!("{ms} ms"))
                                    .monospace()
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                        if let Some(meta) = extra_meta.filter(|m| !m.trim().is_empty()) {
                            ui.label(
                                RichText::new(meta)
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                        if let Some(tid) = spec.task_id {
                            let short_tid = truncate_middle(tid, 10);
                            if secondary_button(ui, &palette, &format!("查看任务 ({short_tid})"))
                                .on_hover_text(tid)
                                .clicked()
                            {
                                state.emit_event(UiEvent::OpenTasksDrawer {
                                    tab: TasksDrawerTab::Tasks,
                                });
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
                            if !output.is_empty() {
                                if secondary_button(ui, &palette, "清空").clicked() {
                                    output.clear();
                                }
                                if secondary_button(ui, &palette, "复制结果").clicked() {
                                    copy_to_clipboard(ui.ctx(), output);
                                    state.toast_info("结果已复制到剪贴板");
                                }
                            }
                        });
                    });
                });
            hline(ui, &palette);

            egui::Frame::NONE
                .fill(palette.code_bg)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let inner_h = (box_h - 16.0).max(48.0);
                    let avail_w = ui.available_width();
                    let body_w = if avail_w.is_finite() {
                        avail_w.max(1.0)
                    } else {
                        240.0
                    };
                    ui.set_min_width(body_w);
                    if output.is_empty() {
                        ui.allocate_ui_with_layout(
                            egui::vec2(body_w, inner_h),
                            egui::Layout::top_down(egui::Align::Center),
                            |ui| {
                                ui.set_min_height(inner_h);
                                let pad = ((inner_h - 46.0) * 0.5).max(8.0);
                                ui.add_space(pad);
                                if spec.loading {
                                    ui.spinner();
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("正在执行请求，等待返回...")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    );
                                } else {
                                    paint_icon(ui, IconKind::Terminal, 22.0, palette.text_muted);
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("等待执行，结果将在此显示")
                                            .size(metrics::FONT_SM)
                                            .color(palette.text_muted),
                                    );
                                }
                            },
                        );
                    } else {
                        egui::ScrollArea::both()
                            .id_salt(spec.id_salt)
                            .min_scrolled_height(inner_h)
                            .max_height(inner_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut buf = output.as_str();
                                ui.add(
                                    egui::TextEdit::multiline(&mut buf)
                                        .font(egui::TextStyle::Monospace)
                                        .text_color(palette.code_fg)
                                        .frame(false)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                    }
                });
        });
}

/// Crisp vector chevron button using unified `IconKind` stroke precision.
pub fn tree_chevron_button(
    ui: &mut Ui,
    palette: &crate::ui::theme::Palette,
    expanded: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if resp.hovered() {
            palette.text_primary
        } else {
            palette.text_muted
        };
        let kind = if expanded {
            IconKind::ChevronDown
        } else {
            IconKind::ChevronRight
        };
        paint_icon_in_rect(
            ui.painter(),
            egui::Rect::from_center_size(rect.center(), egui::vec2(11.0, 11.0)),
            kind,
            color,
        );
    }
    resp
}

pub fn wb_header_cell(
    ui: &mut Ui,
    palette: &Palette,
    title: &str,
    right_align: bool,
    right_pad: f32,
) {
    paint_table_header_bg(ui, palette);
    if right_align {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(right_pad.max(8.0));
            ui.label(
                RichText::new(title)
                    .font(semibold_font_for(ui, metrics::FONT_SM))
                    .color(palette.text_primary),
            );
        });
    } else {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            ui.label(
                RichText::new(title)
                    .font(semibold_font_for(ui, metrics::FONT_SM))
                    .color(palette.text_primary),
            );
        });
    }
}

/// Unified sortable `TableBuilder` header cell wrapping `components::sort_header_button`.
pub fn wb_sortable_header_cell<C: PartialEq + Copy>(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    col: C,
    active_col: C,
    ascending: bool,
) -> bool {
    paint_table_header_bg(ui, palette);
    let mut clicked = false;
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.add_space(5.0);
        clicked = sort_header_button(ui, palette, label, col, active_col, ascending);
    });
    clicked
}

fn paint_wb_cell_surface(
    ui: &mut Ui,
    palette: &Palette,
    rect: egui::Rect,
    selected: bool,
    hovered: bool,
    is_first_col: bool,
    row_idx: usize,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    if ui.spacing().item_spacing.x > 0.5 {
        paint_table_cell_bg(ui, palette, row_idx, selected, hovered, is_first_col, false);
        return;
    }
    let fill = if selected {
        palette.bg_selected
    } else if hovered {
        palette.bg_hover
    } else if row_idx % 2 == 1 {
        palette.table_alt_row
    } else {
        palette.bg_surface
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::ZERO, fill);
    if selected && is_first_col {
        let bar = egui::Rect::from_min_max(
            rect.left_top(),
            egui::pos2(rect.left() + 2.5, rect.bottom()),
        );
        ui.painter()
            .rect_filled(bar, egui::CornerRadius::ZERO, palette.accent);
    }
    ui.painter().line_segment(
        [
            egui::pos2(rect.right() - 0.5, rect.top()),
            egui::pos2(rect.right() - 0.5, rect.bottom()),
        ],
        egui::Stroke::new(metrics::STROKE_UI, palette.divider),
    );
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.bottom() - 0.5),
            egui::pos2(rect.right(), rect.bottom() - 0.5),
        ],
        egui::Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

/// Paint consistent zebra / hover / selected cell fill, `2.5px` left accent bar (first col),
/// subtle right column divider, and `1px` bottom row hairline inside a `TableBuilder` cell.
pub fn wb_table_cell_bg(
    ui: &mut Ui,
    palette: &Palette,
    id: egui::Id,
    selected: bool,
    is_first_col: bool,
    row_idx: usize,
) -> egui::Response {
    let rect = ui.max_rect();
    let resp = ui.interact(rect, id, egui::Sense::click());
    paint_wb_cell_surface(
        ui,
        palette,
        rect,
        selected,
        resp.hovered(),
        is_first_col,
        row_idx,
    );
    resp
}

/// Paint a `TableBuilder` cell background wired to unified full-row hover via `table_hovered_row`.
/// Pair with `set_table_hovered_row(ui, table_id, next_hovered)` after the table body finishes.
pub fn wb_table_cell_bg_hover(
    ui: &mut Ui,
    palette: &Palette,
    id: egui::Id,
    table_id: &str,
    selected: bool,
    is_first_col: bool,
    row_idx: usize,
) -> egui::Response {
    let rect = ui.max_rect();
    let resp = ui.interact(rect, id, egui::Sense::click());
    let row_hovered = resp.hovered() || table_hovered_row(ui, table_id) == Some(row_idx);
    paint_wb_cell_surface(
        ui,
        palette,
        rect,
        selected,
        row_hovered,
        is_first_col,
        row_idx,
    );
    resp
}

/// Top horizontal border-card tab (`TAB_H_PRIMARY = 30px` height).
/// Active tab uses `bg_surface` and paints over the strip's bottom border so it merges seamlessly
/// into the workspace below with a crisp `2px` top accent indicator. Width is reserved using
/// `semibold_font` so hover/active transitions never jitter horizontally.
pub fn wb_border_card_tab(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
    shortcut_hint: Option<&str>,
) -> egui::Response {
    let bold_font = semibold_font_for(ui, metrics::FONT_MD);
    let regular_font = egui::FontId::proportional(metrics::FONT_MD);
    let reserved_w = ui.fonts(|f| {
        f.layout_no_wrap(label.to_string(), bold_font.clone(), palette.text_primary)
            .size()
            .x
    });
    let desired_w = (reserved_w + 20.0).max(68.0);
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(desired_w, metrics::TAB_H_PRIMARY),
        egui::Sense::click(),
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if active {
            p.rect_filled(rect, egui::CornerRadius::ZERO, palette.bg_surface);
            // 2px crisp accent top bar
            let top_bar = egui::Rect::from_min_max(
                rect.left_top(),
                egui::pos2(rect.right(), rect.top() + 2.0),
            );
            p.rect_filled(top_bar, egui::CornerRadius::ZERO, palette.accent);
            // 1px left & right borders
            p.line_segment(
                [rect.left_top(), rect.left_bottom()],
                egui::Stroke::new(metrics::STROKE_UI, palette.border),
            );
            p.line_segment(
                [
                    egui::pos2(rect.right() - 0.5, rect.top()),
                    egui::pos2(rect.right() - 0.5, rect.bottom()),
                ],
                egui::Stroke::new(metrics::STROKE_UI, palette.border),
            );
            // Cover the bottom 1px strip border so the tab blends into the body
            p.line_segment(
                [
                    egui::pos2(rect.left() + 1.0, rect.bottom() - 0.5),
                    egui::pos2(rect.right() - 1.0, rect.bottom() - 0.5),
                ],
                egui::Stroke::new(1.5_f32, palette.bg_surface),
            );
        } else {
            if resp.hovered() {
                p.rect_filled(rect, egui::CornerRadius::ZERO, palette.bg_hover);
            }
            p.line_segment(
                [
                    egui::pos2(rect.left(), rect.bottom() - 0.5),
                    egui::pos2(rect.right(), rect.bottom() - 0.5),
                ],
                egui::Stroke::new(metrics::STROKE_UI, palette.border),
            );
        }

        let (draw_font, draw_color) = if active {
            (bold_font, palette.text_primary)
        } else if resp.hovered() {
            (regular_font, palette.text_primary)
        } else {
            (regular_font, palette.text_muted)
        };
        let draw_galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), draw_font, draw_color);
        let text_pos = egui::pos2(
            rect.center().x - draw_galley.size().x * 0.5,
            rect.center().y - draw_galley.size().y * 0.5 + if active { 0.5 } else { 0.0 },
        );
        p.galley(text_pos, draw_galley, draw_color);
    }
    if let Some(hint) = shortcut_hint {
        resp.on_hover_text(format!("{label} ({hint})"))
    } else {
        resp
    }
}

/// Horizontal underline-style sub-tab button (`TAB_H_SUB = 26px` height, e.g., inside `网络相关`).
/// No left/right box walls; active tab displays a crisp `2px` bottom `palette.accent` indicator.
pub fn wb_sub_tab_button(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
) -> egui::Response {
    let bold_font = semibold_font_for(ui, metrics::FONT_SM);
    let regular_font = egui::FontId::proportional(metrics::FONT_SM);
    let reserved_w = ui.fonts(|f| {
        f.layout_no_wrap(label.to_string(), bold_font.clone(), palette.text_primary)
            .size()
            .x
    });
    let desired_w = (reserved_w + 20.0).max(60.0);
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(desired_w, metrics::TAB_H_SUB),
        egui::Sense::click(),
    );
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if !active && resp.hovered() {
            p.rect_filled(rect, egui::CornerRadius::ZERO, palette.bg_hover);
        }
        let (draw_font, draw_color) = if active {
            (bold_font, palette.text_primary)
        } else if resp.hovered() {
            (regular_font, palette.text_primary)
        } else {
            (regular_font, palette.text_muted)
        };
        let draw_galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), draw_font, draw_color);
        p.galley(
            egui::pos2(
                rect.center().x - draw_galley.size().x * 0.5,
                rect.center().y - draw_galley.size().y * 0.5,
            ),
            draw_galley,
            draw_color,
        );
        if active {
            let underline = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 4.0, rect.bottom() - 2.0),
                egui::pos2(rect.right() - 4.0, rect.bottom()),
            );
            p.rect_filled(underline, egui::CornerRadius::ZERO, palette.accent);
        }
    }
    resp
}

/// Quiet 1-line muted centered empty caption rendered beneath real table headers (NO giant card box).
pub fn wb_empty_table_hint(ui: &mut Ui, palette: &Palette, message: &str) {
    let avail_w = ui.available_width();
    let w = if avail_w.is_finite() {
        avail_w.max(80.0)
    } else {
        180.0
    };
    let avail_h = ui.available_height();
    let h = if avail_h.is_finite() {
        avail_h.clamp(36.0, 220.0)
    } else {
        52.0
    };
    ui.allocate_ui_with_layout(
        egui::vec2(w, h),
        egui::Layout::centered_and_justified(egui::Direction::TopDown),
        |ui| {
            ui.label(
                RichText::new(message)
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
        },
    );
}

/// Frame with crisp 1px border for terminal, code editor, and structured data containers.
pub fn wb_bordered_panel_frame(palette: &Palette, fill: egui::Color32) -> egui::Frame {
    egui::Frame::NONE
        .fill(fill)
        .stroke(egui::Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(egui::CornerRadius::same(metrics::RADIUS_INSET))
}

/// Parse JSON objects/maps or `KEY=VAL` / `KEY: VAL` lines into structured `(key, value)` pairs.
pub fn parse_kv_entries(raw: &str) -> Vec<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        let mut out = Vec::new();
        collect_json_kv("", &val, &mut out);
        if !out.is_empty() {
            return out;
        }
    }
    let mut out = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        if let Some((k, v)) = l.split_once('=').or_else(|| l.split_once(':')) {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() {
                out.push((key.to_string(), val.to_string()));
            }
        }
    }
    out
}

fn collect_json_kv(prefix: &str, val: &Value, out: &mut Vec<(String, String)>) {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                let next_key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                match v {
                    Value::Object(_) => collect_json_kv(&next_key, v, out),
                    Value::Array(arr) => {
                        let summary = arr
                            .iter()
                            .map(|item| match item {
                                Value::String(s) => s.clone(),
                                other => other.to_string(),
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        out.push((next_key, summary));
                    }
                    Value::String(s) => out.push((next_key, s.clone())),
                    Value::Null => out.push((next_key, "-".to_string())),
                    other => out.push((next_key, other.to_string())),
                }
            }
        }
        Value::Array(arr) => {
            for (idx, item) in arr.iter().enumerate() {
                let next_key = if prefix.is_empty() {
                    format!("[{idx}]")
                } else {
                    format!("{prefix}[{idx}]")
                };
                collect_json_kv(&next_key, item, out);
            }
        }
        Value::String(s) if !prefix.is_empty() => out.push((prefix.to_string(), s.clone())),
        other if !prefix.is_empty() => out.push((prefix.to_string(), other.to_string())),
        _ => {}
    }
}

/// Flush edge-to-edge table container without rounded card borders that enforces full available
/// pane width so inner tables never shrink short of the viewport edge.
#[derive(Clone)]
pub struct WorkbenchTableFrame {
    frame: egui::Frame,
    palette: Palette,
    full_width_header_bg: bool,
}

impl WorkbenchTableFrame {
    /// Paint a full-width `bg_elevated` + `border_strong` header strip at the top of the frame
    /// so resizable `TableBuilder` headers never expose a right-edge gap before column widths settle.
    pub fn with_full_width_header_bg(mut self) -> Self {
        self.full_width_header_bg = true;
        self
    }

    pub fn show<R>(
        self,
        ui: &mut Ui,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> egui::InnerResponse<R> {
        self.frame.show(ui, |ui| {
            let pane_w = ui.available_width();
            if pane_w.is_finite() && pane_w > 0.0 {
                ui.set_min_width(pane_w);
                if self.full_width_header_bg {
                    let top_left = ui.cursor().min;
                    let header_rect = egui::Rect::from_min_size(
                        top_left,
                        egui::vec2(pane_w, metrics::TABLE_HEADER_H),
                    );
                    if ui.is_rect_visible(header_rect) {
                        let p = ui.painter();
                        p.rect_filled(
                            header_rect,
                            egui::CornerRadius::ZERO,
                            self.palette.bg_elevated,
                        );
                        let bottom_y = header_rect.bottom() - 0.5;
                        p.line_segment(
                            [
                                egui::pos2(header_rect.left(), bottom_y),
                                egui::pos2(header_rect.right(), bottom_y),
                            ],
                            egui::Stroke::new(metrics::STROKE_UI, self.palette.border_strong),
                        );
                    }
                }
            }
            add_contents(ui)
        })
    }
}

/// Flush edge-to-edge table container without rounded card borders.
pub fn workbench_table_frame(palette: &crate::ui::theme::Palette) -> WorkbenchTableFrame {
    WorkbenchTableFrame {
        frame: egui::Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(egui::Margin::same(0)),
        palette: *palette,
        full_width_header_bg: false,
    }
}

/// Render a flush `bg_surface` toolbar strip (`TOOLBAR_H = 30px`) stretched to `100%` width
/// with a `1px` bottom divider, delegating directly to `components::toolbar_strip`.
pub fn workbench_toolbar(
    ui: &mut Ui,
    palette: &crate::ui::theme::Palette,
    add_contents: impl FnOnce(&mut Ui),
) {
    toolbar_strip(ui, palette, metrics::TOOLBAR_H, add_contents);
}

/// Configuration for `split_two_panes_resizable` and `split_vertical_panes_resizable`.
#[derive(Debug, Clone, Copy)]
pub struct SplitPaneSpec {
    pub id: egui::Id,
    pub default_ratio: f32,
    pub min_first: f32,
    pub min_second: f32,
}

impl SplitPaneSpec {
    pub fn new(id: egui::Id, default_ratio: f32, min_first: f32, min_second: f32) -> Self {
        Self {
            id,
            default_ratio: default_ratio.clamp(0.05, 0.95),
            min_first: if min_first.is_finite() {
                min_first.max(0.0)
            } else {
                0.0
            },
            min_second: if min_second.is_finite() {
                min_second.max(0.0)
            } else {
                0.0
            },
        }
    }
}

const SPLIT_HANDLE_PX: f32 = 4.0;

fn safe_split_bounds(usable: f32, min_first: f32, min_second: f32) -> (f32, f32) {
    let u = usable.max(2.0);
    let a = if min_first.is_finite() {
        min_first.max(0.0)
    } else {
        0.0
    };
    let b = if min_second.is_finite() {
        min_second.max(0.0)
    } else {
        0.0
    };
    if a + b <= u {
        (a, (u - b).max(a))
    } else if a + b > 0.0 {
        let split = (u * (a / (a + b))).clamp(1.0, (u - 1.0).max(1.0));
        (split, split)
    } else {
        (1.0, (u - 1.0).max(1.0))
    }
}

/// Horizontal left/right resizable split backed by `ctx.data_mut` ratio storage and a `4px`
/// draggable divider handle (highlights `palette.accent` on hover/drag; double-click resets).
/// Uses `allocate_ui_with_layout` with strict `min <= max` clamping (zero `SidePanel` nesting).
pub fn split_two_panes_resizable<S>(
    ui: &mut Ui,
    palette: &Palette,
    spec: SplitPaneSpec,
    state: &mut S,
    render_left: impl FnOnce(&mut Ui, &mut S, f32),
    render_right: impl FnOnce(&mut Ui, &mut S, f32),
) {
    let avail_w = ui.available_width();
    let total_w = if avail_w.is_finite() {
        avail_w.max(16.0)
    } else {
        480.0
    };
    let avail_h = ui.available_height();
    let total_h = if avail_h.is_finite() {
        avail_h.max(16.0)
    } else {
        260.0
    };
    let usable_w = (total_w - SPLIT_HANDLE_PX).max(2.0);
    let default_ratio = spec.default_ratio.clamp(0.05, 0.95);
    let (min_l, max_l) = safe_split_bounds(usable_w, spec.min_first, spec.min_second);

    let split_id = ui.id().with(spec.id);
    let ratio_key = split_id.with("h_ratio");
    let stored_ratio = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(ratio_key))
        .unwrap_or(default_ratio)
        .clamp(0.05, 0.95);
    let left_w = (usable_w * stored_ratio)
        .clamp(min_l, max_l)
        .floor()
        .max(1.0);
    let right_w = (usable_w - left_w).max(1.0);

    ui.allocate_ui_with_layout(
        egui::vec2(total_w, total_h),
        egui::Layout::left_to_right(egui::Align::Min),
        |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, total_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_size(egui::vec2(left_w, total_h));
                    ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                    render_left(ui, state, total_h);
                },
            );

            let (handle_rect, handle_resp) = ui.allocate_exact_size(
                egui::vec2(SPLIT_HANDLE_PX, total_h),
                egui::Sense::click_and_drag(),
            );
            let dragging = handle_resp.dragged();
            let hovered = handle_resp.hovered();
            if hovered || dragging {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if handle_resp.double_clicked() {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(ratio_key, default_ratio));
                ui.ctx().request_repaint();
            } else if dragging {
                let dx = handle_resp.drag_delta().x;
                if dx.abs() > 0.0 {
                    let next_left = (left_w + dx).clamp(min_l, max_l);
                    let next_ratio = (next_left / usable_w).clamp(0.05, 0.95);
                    ui.ctx().data_mut(|d| d.insert_temp(ratio_key, next_ratio));
                    ui.ctx().request_repaint();
                }
            }
            if ui.is_rect_visible(handle_rect) {
                let p = ui.painter();
                let cx = handle_rect.center().x;
                if hovered || dragging {
                    p.rect_filled(handle_rect, egui::CornerRadius::ZERO, palette.bg_hover);
                    p.line_segment(
                        [
                            egui::pos2(cx, handle_rect.top()),
                            egui::pos2(cx, handle_rect.bottom()),
                        ],
                        egui::Stroke::new(2.0_f32, palette.accent),
                    );
                } else {
                    p.line_segment(
                        [
                            egui::pos2(cx, handle_rect.top()),
                            egui::pos2(cx, handle_rect.bottom()),
                        ],
                        egui::Stroke::new(metrics::STROKE_UI, palette.divider),
                    );
                }
            }

            ui.allocate_ui_with_layout(
                egui::vec2(right_w, total_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_size(egui::vec2(right_w, total_h));
                    ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                    render_right(ui, state, total_h);
                },
            );
        },
    );
}

/// Vertical top/bottom resizable split backed by `ctx.data_mut` ratio storage and a `4px`
/// draggable divider handle (highlights `palette.accent` on hover/drag; double-click resets).
/// Uses `allocate_ui_with_layout` with strict `min <= max` clamping (zero `TopBottomPanel` nesting).
pub fn split_vertical_panes_resizable<S>(
    ui: &mut Ui,
    palette: &Palette,
    spec: SplitPaneSpec,
    state: &mut S,
    render_top: impl FnOnce(&mut Ui, &mut S, f32),
    render_bottom: impl FnOnce(&mut Ui, &mut S, f32),
) {
    let avail_w = ui.available_width();
    let total_w = if avail_w.is_finite() {
        avail_w.max(16.0)
    } else {
        480.0
    };
    let avail_h = ui.available_height();
    let total_h = if avail_h.is_finite() {
        avail_h.max(16.0)
    } else {
        260.0
    };
    let usable_h = (total_h - SPLIT_HANDLE_PX).max(2.0);
    let default_ratio = spec.default_ratio.clamp(0.05, 0.95);
    let (min_t, max_t) = safe_split_bounds(usable_h, spec.min_first, spec.min_second);

    let split_id = ui.id().with(spec.id);
    let ratio_key = split_id.with("v_ratio");
    let stored_ratio = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(ratio_key))
        .unwrap_or(default_ratio)
        .clamp(0.05, 0.95);
    let top_h = (usable_h * stored_ratio)
        .clamp(min_t, max_t)
        .floor()
        .max(1.0);
    let bottom_h = (usable_h - top_h).max(1.0);

    ui.allocate_ui_with_layout(
        egui::vec2(total_w, total_h),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.allocate_ui_with_layout(
                egui::vec2(total_w, top_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_size(egui::vec2(total_w, top_h));
                    ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                    render_top(ui, state, top_h);
                },
            );

            let (handle_rect, handle_resp) = ui.allocate_exact_size(
                egui::vec2(total_w, SPLIT_HANDLE_PX),
                egui::Sense::click_and_drag(),
            );
            let dragging = handle_resp.dragged();
            let hovered = handle_resp.hovered();
            if hovered || dragging {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if handle_resp.double_clicked() {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(ratio_key, default_ratio));
                ui.ctx().request_repaint();
            } else if dragging {
                let dy = handle_resp.drag_delta().y;
                if dy.abs() > 0.0 {
                    let next_top = (top_h + dy).clamp(min_t, max_t);
                    let next_ratio = (next_top / usable_h).clamp(0.05, 0.95);
                    ui.ctx().data_mut(|d| d.insert_temp(ratio_key, next_ratio));
                    ui.ctx().request_repaint();
                }
            }
            if ui.is_rect_visible(handle_rect) {
                let p = ui.painter();
                let cy = handle_rect.center().y;
                if hovered || dragging {
                    p.rect_filled(handle_rect, egui::CornerRadius::ZERO, palette.bg_hover);
                    p.line_segment(
                        [
                            egui::pos2(handle_rect.left(), cy),
                            egui::pos2(handle_rect.right(), cy),
                        ],
                        egui::Stroke::new(2.0_f32, palette.accent),
                    );
                } else {
                    p.line_segment(
                        [
                            egui::pos2(handle_rect.left(), cy),
                            egui::pos2(handle_rect.right(), cy),
                        ],
                        egui::Stroke::new(metrics::STROKE_UI, palette.divider),
                    );
                }
            }

            ui.allocate_ui_with_layout(
                egui::vec2(total_w, bottom_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_size(egui::vec2(total_w, bottom_h));
                    ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                    render_bottom(ui, state, bottom_h);
                },
            );
        },
    );
}

/// Edge-to-edge resizable 50/50 split preserving the legacy signature via `split_two_panes_resizable`.
pub fn split_two_panes(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    render_left: impl FnOnce(&mut Ui, &mut DesktopAppState, f32),
    render_right: impl FnOnce(&mut Ui, &mut DesktopAppState, f32),
) {
    let palette = state.palette();
    let split_id = ui.id().with("wb_split_two_panes");
    split_two_panes_resizable(
        ui,
        &palette,
        SplitPaneSpec::new(split_id, 0.5, 220.0, 220.0),
        state,
        |ui, state, avail_h| {
            egui::Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let w = ui.available_width();
                    if w.is_finite() && w > 0.0 {
                        ui.set_min_width(w);
                    }
                    ui.set_min_height((avail_h - 16.0).max(1.0));
                    ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 6.0);
                    render_left(ui, state, avail_h);
                });
        },
        |ui, state, avail_h| {
            egui::Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    let w = ui.available_width();
                    if w.is_finite() && w > 0.0 {
                        ui.set_min_width(w);
                    }
                    ui.set_min_height(avail_h.max(1.0));
                    render_right(ui, state, avail_h);
                });
        },
    );
}

/// Count logical display lines including trailing newlines (`""` -> 1, `"a\nb\n"` -> 3).
pub fn count_code_lines(text: &str) -> usize {
    text.split('\n').count().max(1)
}

/// Non-wrapping line-numbered code editor/viewer with synchronized gutter, explicit `CodeLang`,
/// dynamic monospace font sizing (zero line-number drift), and `>64KB` plain fallback.
pub fn numbered_workbench_code_area_with_lang(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    text: &mut String,
    lang: CodeLang,
    editable: bool,
    height: f32,
) -> bool {
    let target_h = height.max(60.0);
    let line_count = count_code_lines(text);
    let max_chars = text
        .split('\n')
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let mono_font = egui::TextStyle::Monospace.resolve(ui.style());
    let mono_size = mono_font.size;
    let gutter_digits = line_count.to_string().len().max(2);
    let gutter_w = (gutter_digits as f32 * (mono_size * 0.65) + 14.0).max(34.0);
    let mut changed = false;

    let mut line_nums = String::with_capacity(line_count * (gutter_digits + 1));
    for idx in 1..=line_count {
        if idx > 1 {
            line_nums.push('\n');
        }
        line_nums.push_str(&format!("{idx:>gutter_digits$}"));
    }

    wb_bordered_panel_frame(palette, palette.code_bg)
        .inner_margin(egui::Margin::same(0))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt(id_salt)
                .min_scrolled_height(target_h)
                .max_height(target_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let gutter_bg = palette.bg_surface;
                        let gutter_fg = palette.text_muted;
                        let gutter_font = mono_font.clone();
                        egui::Frame::NONE
                            .fill(gutter_bg)
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                ui.set_min_width(gutter_w);
                                ui.set_min_height((target_h - 12.0).max(36.0));
                                let mut ro_nums = line_nums.as_str();
                                ui.add(
                                    egui::TextEdit::multiline(&mut ro_nums)
                                        .font(gutter_font)
                                        .text_color(gutter_fg)
                                        .frame(false)
                                        .interactive(false)
                                        .desired_width((gutter_w - 12.0).max(16.0))
                                        .desired_rows(line_count),
                                );
                            });

                        let div_rect = ui.available_rect_before_wrap();
                        ui.painter().line_segment(
                            [
                                egui::pos2(div_rect.left(), div_rect.top()),
                                egui::pos2(
                                    div_rect.left(),
                                    div_rect.bottom().max(div_rect.top() + target_h),
                                ),
                            ],
                            egui::Stroke::new(metrics::STROKE_UI, palette.divider),
                        );

                        let code_fg = palette.code_fg;
                        let code_font = mono_font.clone();
                        let mut layouter = |ui: &egui::Ui, string: &str, _wrap_width: f32| {
                            let job = build_syntax_layout_job(
                                string,
                                lang,
                                code_font.clone(),
                                palette,
                                f32::INFINITY,
                            );
                            ui.fonts(|f| f.layout_job(job))
                        };
                        let avail_code_w = (ui.available_width() - 12.0).max(80.0);
                        let content_w =
                            (max_chars as f32 * (mono_size * 0.65) + 48.0).max(avail_code_w);
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                if editable {
                                    let resp = ui.add(
                                        egui::TextEdit::multiline(text)
                                            .font(mono_font)
                                            .text_color(code_fg)
                                            .frame(false)
                                            .desired_width(content_w)
                                            .desired_rows(line_count.max(12))
                                            .layouter(&mut layouter),
                                    );
                                    changed = resp.changed();
                                } else {
                                    let mut ro = text.as_str();
                                    ui.add(
                                        egui::TextEdit::multiline(&mut ro)
                                            .font(mono_font)
                                            .text_color(code_fg)
                                            .frame(false)
                                            .desired_width(content_w)
                                            .desired_rows(line_count.max(12))
                                            .layouter(&mut layouter),
                                    );
                                }
                            });
                    });
                });
        });

    changed
}

/// Non-wrapping line-numbered code editor/viewer forwarding to `numbered_workbench_code_area_with_lang`
/// with `CodeLang::Auto`.
pub fn numbered_workbench_code_area(
    ui: &mut Ui,
    palette: &crate::ui::theme::Palette,
    id_salt: &str,
    text: &mut String,
    editable: bool,
    height: f32,
) -> bool {
    numbered_workbench_code_area_with_lang(
        ui,
        palette,
        id_salt,
        text,
        CodeLang::Auto,
        editable,
        height,
    )
}

pub fn set_text_edit_cursor_end(ctx: &egui::Context, id: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
        let end = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ctx, id);
    }
}

/// Format `TextEncoding` concisely for desktop UI badges and property tables.
pub fn format_encoding_label(enc: crate::backend::TextEncoding) -> &'static str {
    match enc {
        crate::backend::TextEncoding::Utf8 => "UTF-8",
        crate::backend::TextEncoding::Gbk => "GBK",
        crate::backend::TextEncoding::Gb2312 => "GB2312",
        crate::backend::TextEncoding::Auto => "自动 (UTF-8/GBK)",
    }
}

/// Format `ProxyConfig` concisely without leaking raw `off://:0` strings.
pub fn format_proxy_label(proxy: &crate::backend::PublicProxyConfig) -> String {
    let k = proxy.kind.trim().to_ascii_lowercase();
    if k.is_empty() || k == "none" || k == "off" || k == "direct" || proxy.host.trim().is_empty() {
        "直连".to_string()
    } else {
        format!("{k}://{}:{}", proxy.host.trim(), proxy.port)
    }
}

/// Format a tunnel's listen/target topology concisely using `format_endpoint` and a clean `→` arrow.
pub fn wb_tunnel_endpoint_summary(
    kind: &str,
    listen_host: &str,
    listen_port: u16,
    target_host: &str,
    target_port: u16,
) -> String {
    let listen = format_endpoint(listen_host, listen_port);
    let target = format_endpoint(target_host, target_port);
    if kind.trim().eq_ignore_ascii_case("socks5") && target == "-" {
        format!("{listen} → SOCKS5")
    } else {
        format!("{listen} → {target}")
    }
}

/// Configuration for the unified collapsible & resizable bottom tunnel logs drawer.
pub struct TunnelLogsPanelSpec<'a> {
    pub id_salt: &'a str,
    pub title: &'a str,
    pub all_filter_label: &'a str,
    pub empty_hint: &'a str,
    pub loading: bool,
    pub max_height: f32,
}

/// Collapsible & resizable bottom tunnel logs panel shared by `port_forward` and `tunnels`.
/// Supports tunnel ID filtering, `ctx.data_mut` drag-height persistence, and strict viewport
/// height clamping (zero `TopBottomPanel` nesting). Returns `true` when logs should be refreshed.
pub fn wb_tunnel_logs_panel(
    ui: &mut Ui,
    palette: &Palette,
    spec: TunnelLogsPanelSpec<'_>,
    expanded: &mut bool,
    selected_tunnel_id: &mut String,
    tunnels: &[TunnelRecord],
    logs: &[TunnelLogEntry],
) -> bool {
    let mut refresh_requested = false;
    let visible_logs: Vec<&TunnelLogEntry> = if selected_tunnel_id.is_empty() {
        logs.iter().collect()
    } else {
        logs.iter()
            .filter(|l| l.tunnel_id == *selected_tunnel_id)
            .collect()
    };

    if !*expanded {
        hline(ui, palette);
        egui::Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(egui::Margin::symmetric(8, 0))
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let bar_w = if avail_w.is_finite() && avail_w > 0.0 {
                    ui.set_min_width(avail_w);
                    avail_w
                } else {
                    120.0
                };
                ui.set_min_height(metrics::SUB_BAR_H);
                ui.allocate_ui_with_layout(
                    egui::vec2(bar_w, metrics::SUB_BAR_H),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_height(metrics::SUB_BAR_H);
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
                        if tree_chevron_button(ui, palette, false).clicked() {
                            *expanded = true;
                        }
                        ui.label(
                            RichText::new(spec.title)
                                .font(semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                        ui.label(
                            RichText::new(format!("({} 条)", visible_logs.len()))
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        if !selected_tunnel_id.is_empty() {
                            let short_id = truncate_middle(selected_tunnel_id, 10);
                            ui.label(
                                RichText::new(format!("筛选: {short_id}"))
                                    .monospace()
                                    .size(metrics::FONT_SM)
                                    .color(palette.accent_text),
                            )
                            .on_hover_text(selected_tunnel_id.as_str());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
                            if secondary_button(ui, palette, "展开").clicked() {
                                *expanded = true;
                            }
                            if spec.loading {
                                ui.spinner();
                            }
                        });
                    },
                );
            });
        return refresh_requested;
    }

    let avail_h = ui.available_height();
    let spec_max = if spec.max_height.is_finite() {
        spec.max_height.max(metrics::SUB_BAR_H)
    } else {
        240.0
    };
    let cap_h = if avail_h.is_finite() {
        avail_h.min(spec_max)
    } else {
        spec_max
    };
    let min_h = (metrics::SUB_BAR_H + 44.0)
        .min(cap_h)
        .max(metrics::SUB_BAR_H);
    let max_h = cap_h.max(min_h);
    let default_h = 180.0_f32.clamp(min_h, max_h);
    let height_key = egui::Id::new(("wb_tunnel_logs_h", spec.id_salt));
    let drawer_h = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(height_key))
        .unwrap_or(default_h)
        .clamp(min_h, max_h);

    let avail_w = ui.available_width();
    let total_w = if avail_w.is_finite() {
        avail_w.max(16.0)
    } else {
        480.0
    };

    ui.allocate_ui_with_layout(
        egui::vec2(total_w, drawer_h),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));

            // 4px top draggable resize handle
            let (handle_rect, handle_resp) = ui.allocate_exact_size(
                egui::vec2(total_w, SPLIT_HANDLE_PX),
                egui::Sense::click_and_drag(),
            );
            let dragging = handle_resp.dragged();
            let hovered = handle_resp.hovered();
            if hovered || dragging {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if handle_resp.double_clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(height_key, default_h));
                ui.ctx().request_repaint();
            } else if dragging {
                let dy = handle_resp.drag_delta().y;
                if dy.abs() > 0.0 {
                    let next_h = (drawer_h - dy).clamp(min_h, max_h);
                    ui.ctx().data_mut(|d| d.insert_temp(height_key, next_h));
                    ui.ctx().request_repaint();
                }
            }
            if ui.is_rect_visible(handle_rect) {
                let p = ui.painter();
                let cy = handle_rect.center().y;
                if hovered || dragging {
                    p.rect_filled(handle_rect, egui::CornerRadius::ZERO, palette.bg_hover);
                    p.line_segment(
                        [
                            egui::pos2(handle_rect.left(), cy),
                            egui::pos2(handle_rect.right(), cy),
                        ],
                        egui::Stroke::new(2.0_f32, palette.accent),
                    );
                } else {
                    p.line_segment(
                        [
                            egui::pos2(handle_rect.left(), cy),
                            egui::pos2(handle_rect.right(), cy),
                        ],
                        egui::Stroke::new(metrics::STROKE_UI, palette.divider),
                    );
                }
            }

            // Header bar (SUB_BAR_H)
            egui::Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(egui::Margin::symmetric(8, 0))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_min_height(metrics::SUB_BAR_H);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_height(metrics::SUB_BAR_H);
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
                        if tree_chevron_button(ui, palette, true).clicked() {
                            *expanded = false;
                        }
                        ui.label(
                            RichText::new(spec.title)
                                .font(semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_primary),
                        );
                        let sel_label = if selected_tunnel_id.is_empty() {
                            spec.all_filter_label.to_string()
                        } else {
                            truncate_middle(selected_tunnel_id, 14)
                        };
                        let combo_w = (ui.available_width() * 0.4).clamp(64.0, 160.0);
                        egui::ComboBox::from_id_salt((spec.id_salt, "tunnel_log_filter"))
                            .selected_text(sel_label)
                            .width(combo_w)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        selected_tunnel_id.is_empty(),
                                        spec.all_filter_label,
                                    )
                                    .clicked()
                                {
                                    selected_tunnel_id.clear();
                                    refresh_requested = true;
                                }
                                for t in tunnels {
                                    let ep = wb_tunnel_endpoint_summary(
                                        &t.kind,
                                        &t.listen_host,
                                        t.listen_port,
                                        &t.target_host,
                                        t.target_port,
                                    );
                                    let lbl = format!("{} ({ep})", truncate_middle(&t.id, 10));
                                    if ui
                                        .selectable_label(*selected_tunnel_id == t.id, lbl)
                                        .clicked()
                                    {
                                        *selected_tunnel_id = t.id.clone();
                                        refresh_requested = true;
                                    }
                                }
                            });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 0.0);
                            if secondary_button(ui, palette, "收起").clicked() {
                                *expanded = false;
                            }
                            if secondary_button(ui, palette, "刷新日志").clicked() {
                                refresh_requested = true;
                            }
                            if spec.loading {
                                ui.spinner();
                            }
                        });
                    });
                });
            hline(ui, palette);

            let body_h = (drawer_h - SPLIT_HANDLE_PX - metrics::SUB_BAR_H - 1.0).max(28.0);
            workbench_table_frame(palette)
                .with_full_width_header_bg()
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if visible_logs.is_empty() {
                        TableBuilder::new(ui)
                            .id_salt((spec.id_salt, "empty_logs_tbl"))
                            .striped(false)
                            .max_scroll_height(metrics::TABLE_HEADER_H + 2.0)
                            .column(Column::initial(132.0).at_least(60.0))
                            .column(Column::initial(96.0).at_least(48.0))
                            .column(Column::initial(64.0).at_least(40.0))
                            .column(Column::remainder().at_least(48.0))
                            .header(metrics::TABLE_HEADER_H, |mut header| {
                                for h in ["时间", "隧道编号", "级别", "日志消息"] {
                                    header.col(|ui| wb_header_cell(ui, palette, h, false, 0.0));
                                }
                            })
                            .body(|_| {});
                        wb_empty_table_hint(ui, palette, spec.empty_hint);
                    } else {
                        let mut next_hovered: Option<usize> = None;
                        TableBuilder::new(ui)
                            .id_salt((spec.id_salt, "logs_tbl"))
                            .striped(false)
                            .resizable(true)
                            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                            .max_scroll_height(body_h)
                            .column(Column::initial(132.0).at_least(60.0))
                            .column(Column::initial(96.0).at_least(48.0))
                            .column(Column::initial(64.0).at_least(40.0))
                            .column(Column::remainder().at_least(48.0))
                            .header(metrics::TABLE_HEADER_H, |mut header| {
                                for h in ["时间", "隧道编号", "级别", "日志消息"] {
                                    header.col(|ui| wb_header_cell(ui, palette, h, false, 0.0));
                                }
                            })
                            .body(|body| {
                                body.rows(metrics::TABLE_ROW_H, visible_logs.len(), |mut row| {
                                    let row_idx = row.index();
                                    let l = visible_logs[row_idx];
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            palette,
                                            egui::Id::new((spec.id_salt, "ts", row_idx)),
                                            spec.id_salt,
                                            false,
                                            true,
                                            row_idx,
                                        );
                                        if resp.hovered() {
                                            next_hovered = Some(row_idx);
                                        }
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new(format_ms_datetime(l.ts_ms))
                                                .monospace()
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            palette,
                                            egui::Id::new((spec.id_salt, "tid", row_idx)),
                                            spec.id_salt,
                                            false,
                                            false,
                                            row_idx,
                                        );
                                        if resp.hovered() {
                                            next_hovered = Some(row_idx);
                                        }
                                        ui.add_space(8.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(truncate_middle(&l.tunnel_id, 12))
                                                    .monospace()
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_primary),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&l.tunnel_id);
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            palette,
                                            egui::Id::new((spec.id_salt, "lvl", row_idx)),
                                            spec.id_salt,
                                            false,
                                            false,
                                            row_idx,
                                        );
                                        if resp.hovered() {
                                            next_hovered = Some(row_idx);
                                        }
                                        ui.add_space(8.0);
                                        status_badge(ui, palette, &l.level, status_tone(&l.level));
                                    });
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            palette,
                                            egui::Id::new((spec.id_salt, "msg", row_idx)),
                                            spec.id_salt,
                                            false,
                                            false,
                                            row_idx,
                                        );
                                        if resp.hovered() {
                                            next_hovered = Some(row_idx);
                                        }
                                        ui.add_space(8.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&l.message)
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_primary),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&l.message);
                                    });
                                });
                            });
                        set_table_hovered_row(ui, spec.id_salt, next_hovered);
                    }
                });
        },
    );

    refresh_requested
}

/// Bordered syntax-highlighted JSON/argument multiline editor used across runtime & post-ex tabs.
pub fn wb_json_editor(ui: &mut Ui, palette: &Palette, text: &mut String, rows: usize) {
    let mono_font = egui::TextStyle::Monospace.resolve(ui.style());
    wb_bordered_panel_frame(palette, palette.code_bg)
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            let json_font = mono_font.clone();
            let mut layouter = |ui: &egui::Ui, s: &str, wrap_w: f32| {
                let job =
                    build_syntax_layout_job(s, CodeLang::Json, json_font.clone(), palette, wrap_w);
                ui.fonts(|f| f.layout_job(job))
            };
            ui.add(
                egui::TextEdit::multiline(text)
                    .font(mono_font)
                    .text_color(palette.code_fg)
                    .frame(false)
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY)
                    .layouter(&mut layouter),
            );
        });
}
