//! Shared helpers, payload asset discovery, and result rendering for Target Workbench tabs.

use chrono::{DateTime, Local};
use egui::{RichText, Ui};
use serde_json::{json, Value};

use crate::ui::components::{
    copy_to_clipboard, error_banner, flat_bar_frame, format_ts_datetime, highlight_code_layout_job,
    hline, paint_icon, paint_icon_in_rect, paint_table_header_bg, secondary_button, status_badge,
    BadgeTone, IconKind,
};
use crate::ui::state::{DesktopAppState, TasksDrawerTab, UiEvent, WorkbenchTab};
use crate::ui::theme::Palette;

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
    let palette = state.palette();
    if let Some(err) = error.clone() {
        if error_banner(ui, &palette, &err) {
            *error = None;
        }
        hline(ui, &palette);
    }

    flat_bar_frame(&palette).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(spec.title)
                    .size(12.5)
                    .strong()
                    .color(palette.text_primary),
            );
            if spec.loading {
                ui.spinner();
                status_badge(ui, &palette, "执行中", BadgeTone::Warning);
            }
            if let Some(tid) = spec.task_id {
                if secondary_button(ui, &palette, &format!("查看任务 ({tid})")).clicked() {
                    state.emit_event(UiEvent::OpenTasksDrawer {
                        tab: TasksDrawerTab::Tasks,
                    });
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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

    let box_h = spec.max_height.max(120.0);
    wb_bordered_panel_frame(&palette, palette.code_bg)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let inner_h = (box_h - 16.0).max(96.0);
            ui.set_min_width(ui.available_width());
            if output.is_empty() {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), inner_h),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        let pad = ((inner_h - 72.0) * 0.42).max(16.0);
                        ui.add_space(pad);
                        if spec.loading {
                            ui.spinner();
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("正在执行请求，等待返回...")
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                        } else {
                            paint_icon(ui, IconKind::Terminal, 22.0, palette.text_muted);
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("等待执行，结果将在此显示")
                                    .size(12.5)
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
    let rect = ui.max_rect();
    ui.painter().line_segment(
        [
            egui::pos2(rect.right() - 0.5, rect.top() + 4.0),
            egui::pos2(rect.right() - 0.5, rect.bottom() - 4.0),
        ],
        egui::Stroke::new(1.0_f32, palette.divider),
    );
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.bottom() - 0.5),
            egui::pos2(rect.right(), rect.bottom() - 0.5),
        ],
        egui::Stroke::new(1.0_f32, palette.border),
    );
    if right_align {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(right_pad.max(8.0));
            ui.label(
                RichText::new(title)
                    .size(12.0)
                    .strong()
                    .color(palette.text_muted),
            );
        });
    } else {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(
                RichText::new(title)
                    .size(12.0)
                    .strong()
                    .color(palette.text_muted),
            );
        });
    }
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
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            palette.bg_selected
        } else if resp.hovered() {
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
            egui::Stroke::new(1.0_f32, palette.divider),
        );
        ui.painter().line_segment(
            [
                egui::pos2(rect.left(), rect.bottom() - 0.5),
                egui::pos2(rect.right(), rect.bottom() - 0.5),
            ],
            egui::Stroke::new(1.0_f32, palette.divider),
        );
    }
    resp
}

/// Top horizontal border-card tab (`34px` height).
/// Active tab uses `bg_surface` and paints over the strip's bottom border so it merges seamlessly
/// into the workspace below with a crisp `2px` top accent indicator.
pub fn wb_border_card_tab(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
    shortcut_hint: Option<&str>,
) -> egui::Response {
    let font = egui::FontId::proportional(if active { 13.0 } else { 12.5 });
    let text_color = if active {
        palette.text_primary
    } else {
        palette.text_muted
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), text_color);
    let desired_w = (galley.size().x + 24.0).max(74.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(desired_w, 34.0), egui::Sense::click());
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
                egui::Stroke::new(1.0_f32, palette.border),
            );
            p.line_segment(
                [
                    egui::pos2(rect.right() - 0.5, rect.top()),
                    egui::pos2(rect.right() - 0.5, rect.bottom()),
                ],
                egui::Stroke::new(1.0_f32, palette.border),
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
                egui::Stroke::new(1.0_f32, palette.border),
            );
        }

        let draw_color = if active || resp.hovered() {
            palette.text_primary
        } else {
            palette.text_muted
        };
        let draw_galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), font, draw_color);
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

/// Horizontal sub-tab button (`30px` height, e.g., inside `网络相关` / `审计与笔记`).
pub fn wb_sub_tab_button(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
) -> egui::Response {
    let font = egui::FontId::proportional(12.5);
    let color = if active {
        palette.text_primary
    } else {
        palette.text_muted
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), color);
    let desired_w = (galley.size().x + 22.0).max(68.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(desired_w, 30.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if active {
            p.rect_filled(rect, egui::CornerRadius::ZERO, palette.bg_surface);
            p.line_segment(
                [rect.left_top(), rect.left_bottom()],
                egui::Stroke::new(1.0_f32, palette.border),
            );
            p.line_segment(
                [
                    egui::pos2(rect.right() - 0.5, rect.top()),
                    egui::pos2(rect.right() - 0.5, rect.bottom()),
                ],
                egui::Stroke::new(1.0_f32, palette.border),
            );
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
                egui::Stroke::new(1.0_f32, palette.border),
            );
        }
        let draw_color = if active || resp.hovered() {
            palette.text_primary
        } else {
            palette.text_muted
        };
        let draw_galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), font, draw_color);
        p.galley(
            egui::pos2(
                rect.center().x - draw_galley.size().x * 0.5,
                rect.center().y - draw_galley.size().y * 0.5,
            ),
            draw_galley,
            draw_color,
        );
    }
    resp
}

/// Quiet 1-line muted centered empty caption rendered beneath real table headers (NO giant card box).
pub fn wb_empty_table_hint(ui: &mut Ui, palette: &Palette, message: &str) {
    let avail_w = ui.available_width().max(180.0);
    let avail_h = ui.available_height().clamp(52.0, 220.0);
    ui.allocate_ui_with_layout(
        egui::vec2(avail_w, avail_h),
        egui::Layout::centered_and_justified(egui::Direction::TopDown),
        |ui| {
            ui.label(RichText::new(message).size(12.5).color(palette.text_muted));
        },
    );
}

/// Frame with crisp 1px border for terminal, code editor, and structured data containers.
pub fn wb_bordered_panel_frame(palette: &Palette, fill: egui::Color32) -> egui::Frame {
    egui::Frame::NONE
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, palette.border))
        .corner_radius(egui::CornerRadius::same(2))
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

/// Flush edge-to-edge table container without rounded card borders.
pub fn workbench_table_frame(palette: &crate::ui::theme::Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(egui::Margin::same(0))
}

/// Render a flush `bg_elevated` bar stretched cleanly to `100%` width with a `1px` bottom divider.
pub fn workbench_toolbar(
    ui: &mut Ui,
    palette: &crate::ui::theme::Palette,
    add_contents: impl FnOnce(&mut Ui),
) {
    flat_bar_frame(palette).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        add_contents(ui);
    });
    hline(ui, palette);
}

/// Edge-to-edge 50/50 split with a `1px` structural vertical divider.
pub fn split_two_panes(
    ui: &mut Ui,
    state: &mut DesktopAppState,
    render_left: impl FnOnce(&mut Ui, &mut DesktopAppState, f32),
    render_right: impl FnOnce(&mut Ui, &mut DesktopAppState, f32),
) {
    let palette = state.palette();
    let avail_h = ui.available_height().max(260.0);
    let total_w = ui.available_width().max(480.0);
    let left_w = ((total_w - 1.0) * 0.5).floor().max(220.0);
    ui.allocate_ui_with_layout(
        egui::Vec2::new(total_w, avail_h),
        egui::Layout::left_to_right(egui::Align::Min),
        |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.allocate_ui_with_layout(
                egui::Vec2::new(left_w, avail_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::Frame::NONE
                        .fill(palette.bg_surface)
                        .inner_margin(egui::Margin::symmetric(10, 8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.set_min_height((avail_h - 16.0).max(220.0));
                            ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 6.0);
                            render_left(ui, state, avail_h);
                        });
                },
            );

            crate::ui::components::vline(ui, &palette);

            let right_w = ui.available_width().max(220.0);
            ui.allocate_ui_with_layout(
                egui::Vec2::new(right_w, avail_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::Frame::NONE
                        .fill(palette.bg_surface)
                        .inner_margin(egui::Margin::ZERO)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.set_min_height(avail_h);
                            render_right(ui, state, avail_h);
                        });
                },
            );
        },
    );
}

/// Non-wrapping line-numbered code editor/viewer with synchronized gutter and bidirectional scroll.
pub fn numbered_workbench_code_area(
    ui: &mut Ui,
    palette: &crate::ui::theme::Palette,
    id_salt: &str,
    text: &mut String,
    editable: bool,
    height: f32,
) -> bool {
    let target_h = height.max(120.0);
    let line_count = text.lines().count().max(1);
    let max_chars = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    let gutter_digits = line_count.to_string().len().max(2);
    let gutter_w = (gutter_digits as f32 * 8.0 + 14.0).max(34.0);
    let mut changed = false;

    let mut line_nums = String::with_capacity(line_count * 5);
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
                        egui::Frame::NONE
                            .fill(gutter_bg)
                            .inner_margin(egui::Margin {
                                left: 6,
                                right: 6,
                                top: 6,
                                bottom: 6,
                            })
                            .show(ui, |ui| {
                                ui.set_min_width(gutter_w);
                                ui.set_min_height((target_h - 12.0).max(80.0));
                                let mut ro_nums = line_nums.as_str();
                                ui.add(
                                    egui::TextEdit::multiline(&mut ro_nums)
                                        .font(egui::TextStyle::Monospace)
                                        .text_color(gutter_fg)
                                        .frame(false)
                                        .interactive(false)
                                        .desired_width(gutter_w - 12.0)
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
                            egui::Stroke::new(1.0_f32, palette.divider),
                        );

                        let code_fg = palette.code_fg;
                        let mut layouter = |ui: &egui::Ui, string: &str, _wrap_width: f32| {
                            let job = highlight_code_layout_job(
                                palette,
                                string,
                                "auto",
                                f32::INFINITY,
                                12.5,
                            );
                            ui.fonts(|f| f.layout_job(job))
                        };
                        let content_w =
                            (max_chars as f32 * 7.8 + 48.0).max(ui.available_width() - 12.0);
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::same(6))
                            .show(ui, |ui| {
                                if editable {
                                    let resp = ui.add(
                                        egui::TextEdit::multiline(text)
                                            .font(egui::TextStyle::Monospace)
                                            .text_color(code_fg)
                                            .frame(false)
                                            .desired_width(content_w)
                                            .desired_rows(line_count.max(18))
                                            .layouter(&mut layouter),
                                    );
                                    changed = resp.changed();
                                } else {
                                    let mut ro = text.as_str();
                                    ui.add(
                                        egui::TextEdit::multiline(&mut ro)
                                            .font(egui::TextStyle::Monospace)
                                            .text_color(code_fg)
                                            .frame(false)
                                            .desired_width(content_w)
                                            .desired_rows(line_count.max(18))
                                            .layouter(&mut layouter),
                                    );
                                }
                            });
                    });
                });
        });

    changed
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

/// Bordered syntax-highlighted JSON/argument multiline editor used across runtime & post-ex tabs.
pub fn wb_json_editor(ui: &mut Ui, palette: &Palette, text: &mut String, rows: usize) {
    wb_bordered_panel_frame(palette, palette.code_bg)
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            let mut layouter = |ui: &egui::Ui, s: &str, wrap_w: f32| {
                let job = highlight_code_layout_job(palette, s, "json", wrap_w, 12.0);
                ui.fonts(|f| f.layout_job(job))
            };
            ui.add(
                egui::TextEdit::multiline(text)
                    .font(egui::TextStyle::Monospace)
                    .text_color(palette.code_fg)
                    .frame(false)
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY)
                    .layouter(&mut layouter),
            );
        });
}
