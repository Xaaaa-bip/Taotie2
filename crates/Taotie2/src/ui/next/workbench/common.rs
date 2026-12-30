//! Shared helpers and result rendering for cpui Target Workbench tabs.

use chrono::{DateTime, Local};
use cpui::Ui;
use serde_json::{json, Value};

use crate::backend::{TunnelLogEntry, TunnelRecord};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::{DesktopAppState, TasksDrawerTab, UiEvent, WorkbenchTab};
use crate::ui::next::theme::{metrics, Palette};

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

pub fn copy_text_button(ui: &mut Ui<'_>, state: &mut DesktopAppState, text: &str, label: &str) {
    if ui.button(label).outline().small().clicked() {
        ui.copy_text(text);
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
    let secs = (ts_ms / 1000) as i64;
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "-".to_string())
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
    ui: &mut Ui<'_>,
    state: &mut DesktopAppState,
    spec: ResultAreaSpec<'_>,
    output: &mut String,
    error: &mut Option<String>,
) {
    render_result_area_with_meta(ui, state, spec, None, None, output, error);
}

/// Render a single-bordered result container (header + body) with optional elapsed ms and extra meta.
pub fn render_result_area_with_meta(
    ui: &mut Ui<'_>,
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
        ui.column().h(4).w_fill();
    }

    let box_h = spec.max_height.max(120.0);
    let mut do_clear = false;
    let mut do_copy = false;
    let mut do_tasks = false;

    ui.column()
        .w_fill()
        .bg(palette.code_bg)
        .border(1.0, palette.border)
        .rounded(2.0)
        .gap(0)
        .children(|ui| {
            ui.column()
                .w_fill()
                .bg(palette.bg_surface)
                .px(10)
                .py(4)
                .children(|ui| {
                    ui.row().fill().items_center().gap(6).children(|ui| {
                        ui.text(spec.title)
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_primary);
                        if spec.loading {
                            ui.spinner();
                            ui.text("执行中...")
                                .text_sm()
                                .text_color(palette.text_muted);
                        }
                        if let Some(ms) = elapsed_ms {
                            ui.text(format!("{ms} ms"))
                                .mono()
                                .text_sm()
                                .text_color(palette.text_muted);
                        }
                        if let Some(meta) = extra_meta.filter(|m| !m.trim().is_empty()) {
                            ui.text(meta)
                                .text_sm()
                                .text_color(palette.text_muted)
                                .truncate()
                                .w_fill();
                        }
                        if let Some(tid) = spec.task_id {
                            let short_tid = crate::ui::next::state::truncate_middle(tid, 10);
                            if ui
                                .button(format!("查看任务 ({short_tid})"))
                                .outline()
                                .small()
                                .tooltip(tid)
                                .clicked()
                            {
                                do_tasks = true;
                            }
                        }
                        ui.spacer();
                        if !output.is_empty() {
                            if ui.button("清空").outline().small().clicked() {
                                do_clear = true;
                            }
                            if ui.button("复制结果").outline().small().clicked() {
                                do_copy = true;
                            }
                        }
                    });
                });
            components::hline(ui, &palette);

            let inner_h = (box_h - 34.0).max(48.0);
            ui.column()
                .w_fill()
                .h(inner_h)
                .bg(palette.code_bg)
                .px(10)
                .py(8)
                .children(|ui| {
                    if output.is_empty() {
                        ui.column().fill().center().gap(6).children(|ui| {
                            if spec.loading {
                                ui.spinner();
                                ui.text("正在执行请求，等待返回...")
                                    .text_sm()
                                    .text_color(palette.text_muted);
                            } else {
                                ui.text("等待执行，结果将在此显示")
                                    .text_sm()
                                    .text_color(palette.text_muted);
                            }
                        });
                    } else {
                        ui.textarea(output)
                            .mono()
                            .unframed()
                            .read_only()
                            .no_wrap()
                            .h_fill()
                            .w_fill();
                    }
                });
        });

    if do_clear {
        output.clear();
    }
    if do_copy {
        ui.copy_text(output.as_str());
        state.toast_info("结果已复制到剪贴板");
    }
    if do_tasks {
        state.emit_event(UiEvent::OpenTasksDrawer {
            tab: TasksDrawerTab::Tasks,
        });
    }
}

fn error_banner(ui: &mut Ui<'_>, palette: &Palette, message: &str) -> bool {
    let mut closed = false;
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .px(12)
        .py(4)
        .children(|ui| {
            ui.text(message).text_sm().text_color(palette.danger);
            ui.spacer();
            if ui.button("关闭").outline().small().clicked() {
                closed = true;
            }
        });
    closed
}

pub fn wb_empty_table_hint(ui: &mut Ui<'_>, palette: &Palette, message: &str) {
    ui.column().w_fill().py(18).center().children(|ui| {
        ui.text(message)
            .text_sm()
            .text_color(palette.text_muted);
    });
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

pub fn workbench_toolbar(
    ui: &mut Ui<'_>,
    palette: &Palette,
    add_contents: impl FnOnce(&mut Ui<'_>),
) {
    components::toolbar_strip(ui, palette, add_contents);
}

pub fn count_code_lines(text: &str) -> usize {
    text.split('\n').count().max(1)
}

/// Bordered code area (non-wrapping monospace textarea) used across workbench tabs.
pub fn numbered_workbench_code_area(
    ui: &mut Ui<'_>,
    palette: &Palette,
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

/// Syntax-highlighted, line-numbered code editor/viewer with an explicit language.
#[allow(clippy::too_many_arguments)]
pub fn numbered_workbench_code_area_with_lang(
    ui: &mut Ui<'_>,
    palette: &Palette,
    id_salt: &str,
    text: &mut String,
    lang: CodeLang,
    editable: bool,
    height: f32,
) -> bool {
    let target_h = height.max(60.0);
    ui.key(id_salt, |ui| {
        ui.column()
            .w_fill()
            .h(target_h)
            .bg(palette.code_bg)
            .border(1.0, palette.border)
            .rounded(2.0)
            .children(|ui| {
                code_editor::render(
                    ui, palette, id_salt, text, lang, editable, false, true, "",
                )
            })
    })
}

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

pub struct TunnelLogsPanelSpec<'a> {
    pub id_salt: &'a str,
    pub title: &'a str,
    pub all_filter_label: &'a str,
    pub empty_hint: &'a str,
    pub loading: bool,
    pub max_height: f32,
}

/// Collapsible tunnel log drawer shared by port-forward and tunnel tabs.
pub fn wb_tunnel_logs_panel(
    ui: &mut Ui<'_>,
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
        components::hline(ui, palette);
        ui.column()
            .w_fill()
            .h(metrics::SUB_BAR_H)
            .bg(palette.bg_surface)
            .px(8)
            .children(|ui| {
                ui.row().fill().items_center().gap(6).children(|ui| {
                    if ui
                        .button("▸")
                        .ghost()
                        .small()
                        .w(20.0)
                        .clicked()
                    {
                        *expanded = true;
                    }
                    ui.text(spec.title)
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_primary);
                    ui.text(format!("({} 条)", visible_logs.len()))
                        .text_sm()
                        .text_color(palette.text_muted);
                    if !selected_tunnel_id.is_empty() {
                        let short_id = crate::ui::next::state::truncate_middle(selected_tunnel_id, 10);
                        ui.text(format!("筛选: {short_id}"))
                            .mono()
                            .text_sm()
                            .text_color(palette.accent_text)
                            .tooltip(selected_tunnel_id.clone());
                    }
                    ui.spacer();
                    if spec.loading {
                        ui.spinner();
                    }
                    if ui.button("展开").outline().small().clicked() {
                        *expanded = true;
                    }
                });
            });
        return refresh_requested;
    }

    let drawer_h = spec.max_height.clamp(140.0, 260.0);
    ui.column()
        .w_fill()
        .h(drawer_h)
        .bg(palette.bg_surface)
        .gap(0)
        .children(|ui| {
            ui.column()
                .w_fill()
                .h(metrics::SUB_BAR_H)
                .bg(palette.bg_surface)
                .px(8)
                .children(|ui| {
                    ui.row().fill().items_center().gap(6).children(|ui| {
                        if ui
                            .button("▾")
                            .ghost()
                            .small()
                            .w(20.0)
                            .clicked()
                        {
                            *expanded = false;
                        }
                        ui.text(spec.title)
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_primary);
                        let mut tunnel_opts: Vec<(String, String)> = vec![(
                            String::new(),
                            spec.all_filter_label.to_string(),
                        )];
                        if !selected_tunnel_id.is_empty()
                            && !tunnels.iter().any(|t| t.id == *selected_tunnel_id)
                        {
                            let cur = selected_tunnel_id.clone();
                            tunnel_opts.push((
                                cur.clone(),
                                crate::ui::next::state::truncate_middle(&cur, 14),
                            ));
                        }
                        for t in tunnels {
                            let ep = wb_tunnel_endpoint_summary(
                                &t.kind,
                                &t.listen_host,
                                t.listen_port,
                                &t.target_host,
                                t.target_port,
                            );
                            let lbl = format!(
                                "{} ({ep})",
                                crate::ui::next::state::truncate_middle(&t.id, 10)
                            );
                            tunnel_opts.push((t.id.clone(), lbl));
                        }
                        let prev_filter = selected_tunnel_id.clone();
                        ui.combobox(selected_tunnel_id, &tunnel_opts)
                            .w(160.0)
                            .small();
                        if *selected_tunnel_id != prev_filter {
                            refresh_requested = true;
                        }
                        ui.spacer();
                        if spec.loading {
                            ui.spinner();
                        }
                        if ui.button("刷新日志").outline().small().clicked() {
                            refresh_requested = true;
                        }
                        if ui.button("收起").outline().small().clicked() {
                            *expanded = false;
                        }
                    });
                });
            components::hline(ui, palette);

            if visible_logs.is_empty() {
                wb_empty_table_hint(ui, palette, spec.empty_hint);
            } else {
                let body_h = (drawer_h - metrics::SUB_BAR_H - 2.0).max(40.0);
                let columns = [
                    cpui::TableColumn::new("时间").w(132.0),
                    cpui::TableColumn::new("隧道编号").w(96.0),
                    cpui::TableColumn::new("级别").w(64.0),
                    cpui::TableColumn::new("日志消息").w_fill(),
                ];
                let _ = ui
                    .table(&columns, visible_logs.len())
                    .row_height(metrics::TABLE_ROW_H)
                    .h(body_h)
                    .show(|row, i| {
                        let l = visible_logs[i];
                        row.text(format_ms_datetime(l.ts_ms))
                            .mono()
                            .text_sm()
                            .muted()
                            .truncate();
                        row.text(crate::ui::next::state::truncate_middle(&l.tunnel_id, 12))
                            .mono()
                            .text_sm()
                            .truncate()
                            .tooltip(l.tunnel_id.clone());
                        row.cell(|ui| {
                            components::status_badge(
                                ui,
                                l.level.as_str(),
                                status_tone(&l.level),
                            );
                        });
                        row.text(l.message.as_str())
                            .text_sm()
                            .truncate()
                            .tooltip(l.message.clone());
                    });
            }
        });

    refresh_requested
}

/// Bordered monospace multiline editor used across runtime & post-ex tabs.
pub fn wb_json_editor(ui: &mut Ui<'_>, palette: &Palette, text: &mut String, rows: usize) {
    let h = (rows.max(1) as f32 * 18.0 + 14.0).max(48.0);
    ui.column()
        .w_fill()
        .h(h)
        .bg(palette.code_bg)
        .border(1.0, palette.border)
        .rounded(2.0)
        .children(|ui| {
            code_editor::render(
                ui,
                palette,
                "wb_json_editor",
                text,
                CodeLang::Json,
                true,
                true,
                true,
                "",
            );
        });
}
