//! RepeaterTab: JetBrains IDEA HTTP Client style (`30px` adaptive URL bar, resizable
//! Request/Response split via `split_two_panes_resizable`, read-only Raw HTTP preview + cURL
//! copy, semantic Diff highlights, and high-density `40px` History drawer).

use egui::{
    pos2, text::LayoutJob, Align, Color32, CornerRadius, FontId, Frame, Id, Key, Layout, Margin,
    Rect, RichText, Stroke, TextFormat, Ui, Vec2,
};

use crate::backend::{PendingResult, RepeaterHistoryEntry, RepeaterRequest, RepeaterResponse};
use crate::ui::components::{
    copy_to_clipboard, error_banner, format_bytes, highlight_code_layout_job, hline,
    primary_button, toolbar_strip, truncate_middle, underline_tab,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{self, metrics, Palette};
use crate::ui::workbench::common::{
    format_ms_datetime, split_two_panes_resizable, split_vertical_panes_resizable,
    take_tab_refresh, wb_empty_table_hint, workbench_toolbar, SplitPaneSpec,
};

const HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
const HISTORY_ROW_H: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ReqViewMode {
    #[default]
    Structured,
    RawPreview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum RespViewMode {
    #[default]
    Body,
    Headers,
    Compare,
}

struct RepeaterState {
    initialized: bool,
    method: String,
    url: String,
    headers_text: String,
    body_text: String,
    follow_redirects: bool,
    use_shell_proxy: bool,
    timeout_ms: u64,
    show_history: bool,
    req_view: ReqViewMode,
    resp_view: RespViewMode,
    resp_wrap: bool,
    history_filter: String,
    response: Option<RepeaterResponse>,
    history: Vec<RepeaterHistoryEntry>,
    compare_a_id: Option<u64>,
    compare_b_id: Option<u64>,
    error: Option<String>,
    pending_send: Option<PendingResult<RepeaterResponse>>,
    pending_history: Option<PendingResult<Vec<RepeaterHistoryEntry>>>,
    pending_clear: Option<PendingResult<()>>,
}

impl Default for RepeaterState {
    fn default() -> Self {
        Self {
            initialized: false,
            method: "GET".to_string(),
            url: String::new(),
            headers_text: "User-Agent: ws-next-repeater/1.0\nAccept: */*".to_string(),
            body_text: String::new(),
            follow_redirects: true,
            use_shell_proxy: false,
            timeout_ms: 15_000,
            show_history: false,
            req_view: ReqViewMode::Structured,
            resp_view: RespViewMode::Body,
            resp_wrap: true,
            history_filter: String::new(),
            response: None,
            history: Vec::new(),
            compare_a_id: None,
            compare_b_id: None,
            error: None,
            pending_send: None,
            pending_history: None,
            pending_clear: None,
        }
    }
}

struct RepeaterActionCtx<'a> {
    state: &'a mut DesktopAppState,
    do_load_hist: bool,
    do_clear_hist: bool,
}

pub fn parse_headers_lines(raw: &str) -> Vec<(String, String)> {
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let (k, v) = trimmed.split_once(':')?;
            let key = k.trim();
            if key.is_empty() {
                return None;
            }
            Some((key.to_string(), v.trim().to_string()))
        })
        .collect()
}

pub fn format_headers_lines(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn build_line_diff_summary(a: &str, b: &str) -> String {
    let lines_a: Vec<&str> = a.lines().collect();
    let lines_b: Vec<&str> = b.lines().collect();
    let max_len = lines_a.len().max(lines_b.len()).min(200);
    let mut out = Vec::new();
    let mut diff_count = 0usize;
    for i in 0..max_len {
        let la = lines_a.get(i).copied().unwrap_or("<EOF>");
        let lb = lines_b.get(i).copied().unwrap_or("<EOF>");
        if la != lb {
            diff_count += 1;
            out.push(format!("- L{}: {}", i + 1, la));
            out.push(format!("+ L{}: {}", i + 1, lb));
        }
    }
    if diff_count == 0 {
        "两条历史记录响应预览完全一致 (无差异)。".to_string()
    } else {
        format!("共发现 {diff_count} 处行差异:\n{}", out.join("\n"))
    }
}

fn status_color(palette: &Palette, status: u16) -> Color32 {
    if (200..300).contains(&status) {
        palette.success
    } else if (300..400).contains(&status) {
        palette.accent_text
    } else if (400..500).contains(&status) {
        palette.warning
    } else {
        palette.danger
    }
}

fn method_color(palette: &Palette, method: &str) -> Color32 {
    match method {
        "GET" | "HEAD" | "OPTIONS" => palette.accent_text,
        "POST" => palette.success,
        "PUT" | "PATCH" => palette.warning,
        "DELETE" => palette.danger,
        _ => palette.text_muted,
    }
}

fn split_url_host_and_path(raw_url: &str) -> (String, String) {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return (String::new(), "/".to_string());
    }
    let after_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    if after_scheme.starts_with('/') {
        return (String::new(), after_scheme.to_string());
    }
    match after_scheme.find(['/', '?', '#']) {
        Some(idx) => {
            let host = &after_scheme[..idx];
            let tail = &after_scheme[idx..];
            let path = if tail.starts_with('/') {
                tail.to_string()
            } else {
                format!("/{tail}")
            };
            (host.to_string(), path)
        }
        None => (after_scheme.to_string(), "/".to_string()),
    }
}

/// Read-only HTTP/1.1 wire-format preview builder (strictly unidirectional; no parser).
fn build_raw_http_preview(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &str,
) -> String {
    let method_str = if method.trim().is_empty() {
        "GET"
    } else {
        method.trim()
    };
    let (host, path) = split_url_host_and_path(url);
    let mut out = format!("{method_str} {path} HTTP/1.1\r\n");
    if !host.is_empty() && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        out.push_str(&format!("Host: {host}\r\n"));
    }
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty()
        && !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-length"))
    {
        out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    out.push_str("\r\n");
    out.push_str(body);
    out
}

fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn build_curl_command(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &str,
    follow_redirects: bool,
) -> String {
    let mut parts = vec!["curl".to_string()];
    if follow_redirects {
        parts.push("-L".to_string());
    }
    let m = method.trim();
    if !m.is_empty() && !m.eq_ignore_ascii_case("GET") {
        parts.push("-X".to_string());
        parts.push(m.to_string());
    }
    for (k, v) in headers {
        parts.push("-H".to_string());
        parts.push(shell_single_quote(&format!("{k}: {v}")));
    }
    if !body.is_empty() {
        parts.push("--data-raw".to_string());
        parts.push(shell_single_quote(body));
    }
    let u = url.trim();
    parts.push(shell_single_quote(if u.is_empty() {
        "http://127.0.0.1/"
    } else {
        u
    }));
    parts.join(" ")
}

fn upsert_header_line(headers_text: &mut String, key: &str, value: &str) {
    let mut lines: Vec<String> = headers_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    let replacement = format!("{key}: {value}");
    if let Some(slot) = lines.iter_mut().find(|line| {
        line.split_once(':')
            .map(|(k, _)| k.trim().eq_ignore_ascii_case(key))
            .unwrap_or(false)
    }) {
        *slot = replacement;
    } else {
        lines.push(replacement);
    }
    *headers_text = lines.join("\n");
}

fn format_json_string(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("内容为空，无法格式化".to_string());
    }
    let val: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|e| format!("不是合法 JSON: {e}"))?;
    serde_json::to_string_pretty(&val).map_err(|e| format!("JSON 格式化失败: {e}"))
}

fn load_history_into_state(st: &mut RepeaterState, item: &RepeaterHistoryEntry) {
    st.method = item.request.method.clone();
    st.url = item.request.url.clone();
    st.headers_text = format_headers_lines(&item.request.headers);
    st.body_text = item.request.body.clone();
    st.follow_redirects = item.request.follow_redirects;
    st.use_shell_proxy = item.request.use_shell_proxy;
}

fn matches_history_filter(item: &RepeaterHistoryEntry, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    if item.request.method.to_ascii_lowercase().contains(&q)
        || item.request.url.to_ascii_lowercase().contains(&q)
        || item.status_text.to_ascii_lowercase().contains(&q)
        || item.response_preview.to_ascii_lowercase().contains(&q)
    {
        return true;
    }
    match item.status {
        Some(code) => code.to_string().contains(&q),
        None => "err".contains(&q),
    }
}

fn compact_url_display(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed)
}

fn compact_bar_btn(ui: &mut Ui, palette: &Palette, text: &str, active: bool) -> egui::Response {
    let enabled = ui.is_enabled();
    let fg = if !enabled {
        palette.disabled_fg_for_faded_ui()
    } else if active {
        palette.accent_text
    } else {
        palette.text_primary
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
        let btn = egui::Button::new(RichText::new(text).size(metrics::FONT_SM).color(fg))
            .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
            .min_size(Vec2::new(0.0, metrics::CONTROL_H));
        ui.add(btn)
    })
    .inner
}

fn compact_bar_menu_btn(
    ui: &mut Ui,
    palette: &Palette,
    text: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = Color32::TRANSPARENT;
        w.inactive.bg_fill = Color32::TRANSPARENT;
        w.inactive.bg_stroke = Stroke::NONE;
        w.hovered.weak_bg_fill = palette.bg_hover;
        w.hovered.bg_fill = palette.bg_hover;
        w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        w.open.weak_bg_fill = palette.bg_selected;
        w.open.bg_fill = palette.bg_selected;
        w.open.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        w.active.weak_bg_fill = palette.bg_selected;
        w.active.bg_fill = palette.bg_selected;
        w.active.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        ui.menu_button(
            RichText::new(text)
                .size(metrics::FONT_SM)
                .color(palette.text_primary),
            add_contents,
        );
    });
}

fn render_pane_section_strip(ui: &mut Ui, palette: &Palette, title: &str, right_meta: &str) {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            if avail_w.is_finite() && avail_w > 0.0 {
                ui.set_min_width(avail_w);
            }
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold_font_for(ui, metrics::FONT_XS))
                        .color(palette.text_muted),
                );
                if !right_meta.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(right_meta)
                                .font(FontId::monospace(metrics::FONT_XS))
                                .color(palette.text_muted),
                        );
                    });
                }
            });
        });
    hline(ui, palette);
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let default_url = state
        .find_shell(shell_id)
        .map(|s| s.url.clone())
        .unwrap_or_default();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Repeater);

    let mut do_send = false;
    let mut do_load_hist = force_refresh;
    let mut do_clear_hist = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            if st.url.is_empty() {
                st.url = default_url;
            }
            do_load_hist = true;
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut sync_online_ms: Option<u64> = None;
    {
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_send) {
            match res {
                Ok(resp) => {
                    if st.use_shell_proxy {
                        sync_online_ms = Some(resp.duration_ms);
                    }
                    st.error = None;
                    st.response = Some(resp);
                    do_load_hist = true;
                }
                Err(e) => {
                    let msg = format!("HTTP 重放失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                    do_load_hist = true;
                }
            }
        }
        if let Some(Ok(list)) = PendingResult::poll_slot(&mut st.pending_history) {
            st.history = list;
            if st.compare_b_id.is_none() && !st.history.is_empty() {
                st.compare_b_id = Some(st.history[0].id);
            }
            if st.compare_a_id.is_none() && st.history.len() > 1 {
                st.compare_a_id = Some(st.history[1].id);
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_clear) {
            match res {
                Ok(()) => {
                    st.history.clear();
                    st.compare_a_id = None;
                    st.compare_b_id = None;
                    toast_ok = Some("重放历史已清空".to_string());
                }
                Err(e) => toast_err = Some(format!("清空历史失败: {e}")),
            }
        }
    }

    if let Some(ms) = sync_online_ms {
        state.mark_shell_online(shell_id, None, Some(ms));
    }
    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    // 1. Top Request Bar (TOOLBAR_H = 30px) with right-to-left adaptive URL fill
    let shell_url_copy = state.find_shell(shell_id).map(|s| s.url.clone());
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        let sending = st.pending_send.is_some();

        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt(("rep_method", shell_id))
                .selected_text(
                    RichText::new(st.method.as_str())
                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                        .color(method_color(&palette, &st.method)),
                )
                .width(78.0)
                .show_ui(ui, |ui| {
                    for m in HTTP_METHODS {
                        ui.selectable_value(
                            &mut st.method,
                            (*m).to_string(),
                            RichText::new(*m)
                                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                .color(method_color(&palette, m)),
                        );
                    }
                });

            // Lay out right-aligned actions first so URL input takes the exact remaining width
            // and never crushes Send / Options / History buttons at any viewport width.
            // Visual left-to-right: [选项 ▼] [历史 (N)] [发送 (Ctrl+Enter)]
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!sending, |ui| {
                        primary_button(ui, &palette, "发送 (Ctrl+Enter)")
                    })
                    .inner
                    .on_hover_text("Enter（地址栏）或 Ctrl+Enter 发送请求")
                    .clicked()
                {
                    do_send = true;
                }
                if sending {
                    ui.spinner();
                }

                let hist_lbl = format!("历史 ({})", st.history.len());
                if compact_bar_btn(ui, &palette, &hist_lbl, st.show_history)
                    .on_hover_text("展开/收起右侧重放历史抽屉")
                    .clicked()
                {
                    st.show_history = !st.show_history;
                }

                compact_bar_menu_btn(ui, &palette, "选项 ▼", |ui| {
                    ui.checkbox(&mut st.follow_redirects, "跟随重定向");
                    ui.checkbox(&mut st.use_shell_proxy, "使用目标代理");
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("超时:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.add(
                            egui::DragValue::new(&mut st.timeout_ms)
                                .range(1000..=120_000)
                                .speed(500),
                        );
                        ui.label(
                            RichText::new("ms")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    });
                    if let Some(u) = &shell_url_copy {
                        ui.separator();
                        if ui.button("填入当前目标地址").clicked() {
                            st.url = u.clone();
                            ui.close_menu();
                        }
                    }
                });

                let url_w = ui.available_width().max(80.0);
                let url_resp = ui
                    .allocate_ui_with_layout(
                        Vec2::new(url_w, metrics::CONTROL_H),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add_sized(
                                Vec2::new(url_w, metrics::CONTROL_H),
                                egui::TextEdit::singleline(&mut st.url)
                                    .font(FontId::monospace(metrics::FONT_SM))
                                    .vertical_align(Align::Center)
                                    .hint_text("http://127.0.0.1:8080/..."),
                            )
                        },
                    )
                    .inner;
                if !sending && url_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    do_send = true;
                }
            });
        });

        if !sending && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Enter)) {
            do_send = true;
        }
    });

    let err_copy = state
        .workbench_store
        .get::<RepeaterState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    // 2. Main Resizable Split (Zero SidePanel nesting, zero double borders)
    let show_history = state
        .workbench_store
        .get_or_default::<RepeaterState>(shell_id)
        .show_history;

    let (next_load_hist, next_clear_hist) = {
        let mut bundle = RepeaterActionCtx {
            state: &mut *state,
            do_load_hist,
            do_clear_hist,
        };
        Frame::NONE
            .fill(palette.bg_base)
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                if show_history {
                    split_two_panes_resizable(
                        ui,
                        &palette,
                        SplitPaneSpec::new(
                            Id::new(("rep_hist_split", shell_id)),
                            0.76,
                            380.0,
                            210.0,
                        ),
                        &mut bundle,
                        |ui, b, _h| {
                            render_req_resp_split(ui, &palette, shell_id, b.state);
                        },
                        |ui, b, _h| {
                            render_history_drawer(ui, &palette, shell_id, b);
                        },
                    );
                } else {
                    render_req_resp_split(ui, &palette, shell_id, bundle.state);
                }
            });
        (bundle.do_load_hist, bundle.do_clear_hist)
    };
    do_load_hist = next_load_hist;
    do_clear_hist = next_clear_hist;

    if do_send {
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        let url = st.url.trim().to_string();
        if url.is_empty() {
            st.error = Some("请输入请求地址".to_string());
            state.toast_warning("请输入请求地址");
        } else {
            st.error = None;
            let req = RepeaterRequest {
                shell_id: Some(shell_id.to_string()),
                method: st.method.clone(),
                url,
                headers: parse_headers_lines(&st.headers_text),
                body: st.body_text.clone(),
                follow_redirects: st.follow_redirects,
                use_shell_proxy: st.use_shell_proxy,
                timeout_ms: st.timeout_ms,
            };
            st.pending_send = Some(backend.repeater_send(req));
        }
    }
    if do_load_hist {
        let st = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id);
        if st.pending_history.is_none() {
            st.pending_history = Some(backend.repeater_history(Some(shell_id.to_string())));
        }
    }
    if do_clear_hist {
        state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id)
            .pending_clear = Some(backend.repeater_clear_history(Some(shell_id.to_string())));
    }
}

fn render_req_resp_split(
    ui: &mut Ui,
    palette: &Palette,
    shell_id: &str,
    state: &mut DesktopAppState,
) {
    split_two_panes_resizable(
        ui,
        palette,
        SplitPaneSpec::new(Id::new(("rep_main_split", shell_id)), 0.48, 220.0, 240.0),
        state,
        |ui, state, _h| {
            render_request_pane(ui, palette, shell_id, state);
        },
        |ui, state, _h| {
            render_response_pane(ui, palette, shell_id, state);
        },
    );
}

fn render_request_pane(
    ui: &mut Ui,
    palette: &Palette,
    shell_id: &str,
    state: &mut DesktopAppState,
) {
    ui.push_id(("rep_req", shell_id), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        let mut copy_raw = false;
        let mut copy_curl = false;
        let mut format_req_json = false;

        // Top SUB_BAR_H(26) bar: 请求头/体 | Raw 预览 + JSON 格式化 + 快捷头 ▼ + 复制 Raw / 复制 cURL
        toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            let st = state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            ui.horizontal(|ui| {
                if underline_tab(
                    ui,
                    palette,
                    "请求头/体",
                    st.req_view == ReqViewMode::Structured,
                )
                .clicked()
                {
                    st.req_view = ReqViewMode::Structured;
                }
                if underline_tab(
                    ui,
                    palette,
                    "Raw 预览",
                    st.req_view == ReqViewMode::RawPreview,
                )
                .clicked()
                {
                    st.req_view = ReqViewMode::RawPreview;
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_bar_btn(ui, palette, "复制 cURL", false)
                        .on_hover_text("一键复制当前请求的 cURL 命令")
                        .clicked()
                    {
                        copy_curl = true;
                    }
                    if compact_bar_btn(ui, palette, "复制 Raw", false)
                        .on_hover_text("一键复制只读 HTTP/1.1 原始报文")
                        .clicked()
                    {
                        copy_raw = true;
                    }
                    compact_bar_menu_btn(ui, palette, "快捷头 ▼", |ui| {
                        if ui.button("Content-Type: application/json").clicked() {
                            upsert_header_line(
                                &mut st.headers_text,
                                "Content-Type",
                                "application/json",
                            );
                            ui.close_menu();
                        }
                        if ui
                            .button("Content-Type: application/x-www-form-urlencoded")
                            .clicked()
                        {
                            upsert_header_line(
                                &mut st.headers_text,
                                "Content-Type",
                                "application/x-www-form-urlencoded",
                            );
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Cookie: session=").clicked() {
                            upsert_header_line(&mut st.headers_text, "Cookie", "session=");
                            ui.close_menu();
                        }
                        if ui.button("Authorization: Bearer <token>").clicked() {
                            upsert_header_line(
                                &mut st.headers_text,
                                "Authorization",
                                "Bearer <token>",
                            );
                            ui.close_menu();
                        }
                        if ui.button("X-Forwarded-For: 127.0.0.1").clicked() {
                            upsert_header_line(
                                &mut st.headers_text,
                                "X-Forwarded-For",
                                "127.0.0.1",
                            );
                            ui.close_menu();
                        }
                    });
                    if compact_bar_btn(ui, palette, "JSON 格式化", false)
                        .on_hover_text("格式化请求体 JSON")
                        .clicked()
                    {
                        format_req_json = true;
                    }
                });
            });
        });
        hline(ui, palette);

        if format_req_json {
            let res = {
                let st = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id);
                match format_json_string(&st.body_text) {
                    Ok(pretty) => {
                        st.body_text = pretty;
                        Ok(())
                    }
                    Err(msg) => Err(msg),
                }
            };
            match res {
                Ok(()) => state.toast_info("请求体 JSON 已格式化"),
                Err(msg) => state.toast_warning(msg),
            }
        }

        if copy_raw {
            let raw = {
                let st = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id);
                build_raw_http_preview(
                    &st.method,
                    &st.url,
                    &parse_headers_lines(&st.headers_text),
                    &st.body_text,
                )
            };
            copy_to_clipboard(ui.ctx(), &raw);
            state.toast_info("已复制 Raw HTTP 报文");
        }

        if copy_curl {
            let curl = {
                let st = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id);
                build_curl_command(
                    &st.method,
                    &st.url,
                    &parse_headers_lines(&st.headers_text),
                    &st.body_text,
                    st.follow_redirects,
                )
            };
            copy_to_clipboard(ui.ctx(), &curl);
            state.toast_info("已复制 cURL 命令");
        }

        let req_view = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id)
            .req_view;

        match req_view {
            ReqViewMode::Structured => {
                split_vertical_panes_resizable(
                    ui,
                    palette,
                    SplitPaneSpec::new(Id::new(("rep_req_vsplit", shell_id)), 0.36, 72.0, 96.0),
                    state,
                    |ui, state, _top_h| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let hdr_count = state
                            .workbench_store
                            .get_or_default::<RepeaterState>(shell_id)
                            .headers_text
                            .lines()
                            .filter(|l| l.contains(':'))
                            .count();
                        render_pane_section_strip(
                            ui,
                            palette,
                            "请求头",
                            &format!("{hdr_count} 项"),
                        );

                        let avail_h = ui.available_height().max(32.0);
                        let inner_h = (avail_h - 12.0).max(20.0);
                        let st = state
                            .workbench_store
                            .get_or_default::<RepeaterState>(shell_id);
                        Frame::NONE
                            .fill(palette.code_bg)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.set_min_height(inner_h);
                                egui::ScrollArea::vertical()
                                    .id_salt(("rep_hdr_scroll", shell_id))
                                    .min_scrolled_height(inner_h)
                                    .max_height(inner_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        let desired_rows =
                                            ((inner_h / 16.0).floor() as usize).max(3);
                                        ui.add(
                                            egui::TextEdit::multiline(&mut st.headers_text)
                                                .font(FontId::monospace(metrics::FONT_SM))
                                                .text_color(palette.code_fg)
                                                .frame(false)
                                                .desired_width(ui.available_width().max(40.0))
                                                .desired_rows(desired_rows)
                                                .hint_text("Header-Name: value"),
                                        );
                                    });
                            });
                    },
                    |ui, state, _bottom_h| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let body_bytes = state
                            .workbench_store
                            .get_or_default::<RepeaterState>(shell_id)
                            .body_text
                            .len();
                        render_pane_section_strip(
                            ui,
                            palette,
                            "请求体",
                            &format_bytes(body_bytes as u64),
                        );

                        let avail_h = ui.available_height().max(40.0);
                        let inner_h = (avail_h - 12.0).max(24.0);
                        let st = state
                            .workbench_store
                            .get_or_default::<RepeaterState>(shell_id);
                        Frame::NONE
                            .fill(palette.code_bg)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.set_min_height(inner_h);
                                egui::ScrollArea::vertical()
                                    .id_salt(("rep_body_scroll", shell_id))
                                    .min_scrolled_height(inner_h)
                                    .max_height(inner_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        let desired_rows =
                                            ((inner_h / 16.0).floor() as usize).max(4);
                                        let mut layouter = |ui: &egui::Ui, s: &str, wrap_w: f32| {
                                            let job = highlight_code_layout_job(
                                                palette,
                                                s,
                                                "auto",
                                                wrap_w,
                                                metrics::FONT_SM,
                                            );
                                            ui.fonts(|f| f.layout_job(job))
                                        };
                                        ui.add(
                                            egui::TextEdit::multiline(&mut st.body_text)
                                                .font(FontId::monospace(metrics::FONT_SM))
                                                .text_color(palette.code_fg)
                                                .frame(false)
                                                .desired_width(ui.available_width().max(40.0))
                                                .desired_rows(desired_rows)
                                                .hint_text("可选请求体内容...")
                                                .layouter(&mut layouter),
                                        );
                                    });
                            });
                    },
                );
            }
            ReqViewMode::RawPreview => {
                let raw_wire = {
                    let st = state
                        .workbench_store
                        .get_or_default::<RepeaterState>(shell_id);
                    build_raw_http_preview(
                        &st.method,
                        &st.url,
                        &parse_headers_lines(&st.headers_text),
                        &st.body_text,
                    )
                };
                render_pane_section_strip(
                    ui,
                    palette,
                    "只读 HTTP/1.1 报文预览",
                    &format_bytes(raw_wire.len() as u64),
                );
                let display_text = raw_wire.replace("\r\n", "\n");
                let avail_h = ui.available_height().max(60.0);
                let inner_h = (avail_h - 12.0).max(36.0);
                Frame::NONE
                    .fill(palette.code_bg)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_min_height(inner_h);
                        let avail_w = ui.available_width().max(60.0);
                        let max_chars = display_text
                            .split('\n')
                            .map(|l| l.chars().count())
                            .max()
                            .unwrap_or(0);
                        let content_w =
                            (max_chars as f32 * (metrics::FONT_SM * 0.65) + 48.0).max(avail_w);
                        let desired_rows = ((inner_h / 16.0).floor() as usize).max(6);
                        egui::ScrollArea::both()
                            .id_salt(("rep_raw_scroll", shell_id))
                            .min_scrolled_height(inner_h)
                            .max_height(inner_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut ro = display_text.as_str();
                                ui.add(
                                    egui::TextEdit::multiline(&mut ro)
                                        .font(FontId::monospace(metrics::FONT_SM))
                                        .text_color(palette.code_fg)
                                        .frame(false)
                                        .desired_width(content_w)
                                        .desired_rows(desired_rows),
                                );
                            });
                    });
            }
        }
    });
}

fn render_response_pane(
    ui: &mut Ui,
    palette: &Palette,
    shell_id: &str,
    state: &mut DesktopAppState,
) {
    ui.push_id(("rep_resp", shell_id), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        let (resp_opt, view_mode, history_clone, mut cmp_a, mut cmp_b) = {
            let st = state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            (
                st.response.clone(),
                st.resp_view,
                st.history.clone(),
                st.compare_a_id,
                st.compare_b_id,
            )
        };

        let diff_summary_opt = if view_mode == RespViewMode::Compare {
            let item_a = cmp_a.and_then(|id| history_clone.iter().find(|h| h.id == id));
            let item_b = cmp_b.and_then(|id| history_clone.iter().find(|h| h.id == id));
            match (item_a, item_b) {
                (Some(a), Some(b)) => Some(build_line_diff_summary(
                    &a.response_preview,
                    &b.response_preview,
                )),
                _ => None,
            }
        } else {
            None
        };

        let mut copy_payload: Option<String> = None;
        let mut format_resp_json = false;

        // Merged single-row SUB_BAR_H(26) bar:
        // 响应体 | 响应头 | Diff + crisp status text + elapsed ms & size + 换行 + 格式化 + 复制
        toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            let st = state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);

            ui.horizontal(|ui| {
                if underline_tab(ui, palette, "响应体", st.resp_view == RespViewMode::Body)
                    .clicked()
                {
                    st.resp_view = RespViewMode::Body;
                }
                if underline_tab(ui, palette, "响应头", st.resp_view == RespViewMode::Headers)
                    .clicked()
                {
                    st.resp_view = RespViewMode::Headers;
                }
                if underline_tab(ui, palette, "Diff", st.resp_view == RespViewMode::Compare)
                    .clicked()
                {
                    st.resp_view = RespViewMode::Compare;
                }

                if st.resp_view != RespViewMode::Compare {
                    if let Some(resp) = &resp_opt {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("{} {}", resp.status, resp.status_text))
                                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                .color(status_color(palette, resp.status)),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "{} ms · {}",
                                resp.duration_ms,
                                format_bytes(resp.body_size as u64)
                            ))
                            .font(FontId::monospace(metrics::FONT_XS))
                            .color(palette.text_muted),
                        );
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    match st.resp_view {
                        RespViewMode::Body => {
                            if let Some(resp) = &resp_opt {
                                if compact_bar_btn(ui, palette, "复制", false)
                                    .on_hover_text("复制响应体")
                                    .clicked()
                                {
                                    copy_payload = Some(resp.body_text.clone());
                                }
                                if compact_bar_btn(ui, palette, "格式化", false)
                                    .on_hover_text("按 JSON 格式化响应体")
                                    .clicked()
                                {
                                    format_resp_json = true;
                                }
                                if compact_bar_btn(ui, palette, "换行", st.resp_wrap)
                                    .on_hover_text("切换响应自动换行")
                                    .clicked()
                                {
                                    st.resp_wrap = !st.resp_wrap;
                                }
                            }
                        }
                        RespViewMode::Headers => {
                            if let Some(resp) = &resp_opt {
                                if compact_bar_btn(ui, palette, "复制", false)
                                    .on_hover_text("复制响应头")
                                    .clicked()
                                {
                                    copy_payload = Some(format_headers_lines(&resp.headers));
                                }
                                if compact_bar_btn(ui, palette, "换行", st.resp_wrap)
                                    .on_hover_text("切换自动换行")
                                    .clicked()
                                {
                                    st.resp_wrap = !st.resp_wrap;
                                }
                            }
                        }
                        RespViewMode::Compare => {
                            if let Some(diff) = &diff_summary_opt {
                                if compact_bar_btn(ui, palette, "复制", false)
                                    .on_hover_text("复制差异摘要")
                                    .clicked()
                                {
                                    copy_payload = Some(diff.clone());
                                }
                            }
                        }
                    }
                });
            });
        });
        hline(ui, palette);

        if format_resp_json {
            let res = {
                let st = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id);
                if let Some(resp) = st.response.as_mut() {
                    match format_json_string(&resp.body_text) {
                        Ok(pretty) => {
                            resp.body_text = pretty;
                            resp.is_json = true;
                            Ok(())
                        }
                        Err(msg) => Err(msg),
                    }
                } else {
                    Err("暂无响应体".to_string())
                }
            };
            match res {
                Ok(()) => state.toast_info("响应体 JSON 已格式化"),
                Err(msg) => state.toast_warning(msg),
            }
        }

        if let Some(text) = copy_payload {
            copy_to_clipboard(ui.ctx(), &text);
            state.toast_info("已复制到剪贴板");
        }

        let active_view = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id)
            .resp_view;

        if active_view == RespViewMode::Compare {
            if history_clone.len() < 2 {
                Frame::NONE
                    .fill(palette.code_bg)
                    .inner_margin(Margin::symmetric(12, 16))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_min_height(ui.available_height().max(120.0));
                        ui.label(
                            RichText::new("历史记录不足两条，无法对比。")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    });
            } else {
                toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("基准 A:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        egui::ComboBox::from_id_salt(("rep_cmp_a", shell_id))
                            .selected_text(
                                cmp_a
                                    .map(|id| format!("#{id}"))
                                    .unwrap_or_else(|| "选择".into()),
                            )
                            .width(96.0)
                            .show_ui(ui, |ui| {
                                for h in &history_clone {
                                    ui.selectable_value(
                                        &mut cmp_a,
                                        Some(h.id),
                                        format!("#{} {} {}", h.id, h.request.method, h.status_text),
                                    );
                                }
                            });

                        if compact_bar_btn(ui, palette, "⇄", false)
                            .on_hover_text("交换基准 A 与对比 B")
                            .clicked()
                        {
                            std::mem::swap(&mut cmp_a, &mut cmp_b);
                        }

                        ui.label(
                            RichText::new("对比 B:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        egui::ComboBox::from_id_salt(("rep_cmp_b", shell_id))
                            .selected_text(
                                cmp_b
                                    .map(|id| format!("#{id}"))
                                    .unwrap_or_else(|| "选择".into()),
                            )
                            .width(96.0)
                            .show_ui(ui, |ui| {
                                for h in &history_clone {
                                    ui.selectable_value(
                                        &mut cmp_b,
                                        Some(h.id),
                                        format!("#{} {} {}", h.id, h.request.method, h.status_text),
                                    );
                                }
                            });

                        let item_a = cmp_a.and_then(|id| history_clone.iter().find(|h| h.id == id));
                        let item_b = cmp_b.and_then(|id| history_clone.iter().find(|h| h.id == id));
                        if let (Some(a), Some(b)) = (item_a, item_b) {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let a_st = a
                                    .status
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| "ERR".into());
                                let b_st = b
                                    .status
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| "ERR".into());
                                ui.label(
                                    RichText::new(format!(
                                        "#{} {} ({}ms) → #{} {} ({}ms)",
                                        a.id, a_st, a.duration_ms, b.id, b_st, b.duration_ms
                                    ))
                                    .font(FontId::monospace(metrics::FONT_XS))
                                    .color(palette.text_muted),
                                );
                            });
                        }
                    });
                });
                hline(ui, palette);

                {
                    let st = state
                        .workbench_store
                        .get_or_default::<RepeaterState>(shell_id);
                    st.compare_a_id = cmp_a;
                    st.compare_b_id = cmp_b;
                }

                let item_a = cmp_a.and_then(|id| history_clone.iter().find(|h| h.id == id));
                let item_b = cmp_b.and_then(|id| history_clone.iter().find(|h| h.id == id));
                if let (Some(a), Some(b)) = (item_a, item_b) {
                    let diff = build_line_diff_summary(&a.response_preview, &b.response_preview);
                    render_diff_lines_view(ui, palette, shell_id, state, &diff);
                }
            }
        } else {
            let latest_resp = state
                .workbench_store
                .get::<RepeaterState>(shell_id)
                .and_then(|s| s.response.clone());
            if let Some(resp) = latest_resp {
                let text = if active_view == RespViewMode::Headers {
                    format_headers_lines(&resp.headers)
                } else {
                    resp.body_text.clone()
                };
                let lang = if active_view == RespViewMode::Body && resp.is_json {
                    "json"
                } else {
                    "auto"
                };
                let wrap = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id)
                    .resp_wrap;
                let avail_h = ui.available_height().max(60.0);
                let inner_h = (avail_h - 12.0).max(36.0);
                Frame::NONE
                    .fill(palette.code_bg)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_min_height(inner_h);
                        let avail_w = ui.available_width().max(60.0);
                        let desired_rows = ((inner_h / 16.0).floor() as usize).max(6);
                        let scroll = if wrap {
                            egui::ScrollArea::vertical()
                        } else {
                            egui::ScrollArea::both()
                        };
                        scroll
                            .id_salt(("rep_resp_txt", shell_id))
                            .min_scrolled_height(inner_h)
                            .max_height(inner_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let mut buf = text.as_str();
                                let desired_w = if wrap {
                                    avail_w
                                } else {
                                    let max_chars = text
                                        .split('\n')
                                        .map(|l| l.chars().count())
                                        .max()
                                        .unwrap_or(0);
                                    (max_chars as f32 * (metrics::FONT_SM * 0.65) + 48.0)
                                        .max(avail_w)
                                };
                                let mut layouter = |ui: &egui::Ui, s: &str, wrap_w: f32| {
                                    let effective_w = if wrap { wrap_w } else { f32::INFINITY };
                                    let job = highlight_code_layout_job(
                                        palette,
                                        s,
                                        lang,
                                        effective_w,
                                        metrics::FONT_SM,
                                    );
                                    ui.fonts(|f| f.layout_job(job))
                                };
                                ui.add(
                                    egui::TextEdit::multiline(&mut buf)
                                        .font(FontId::monospace(metrics::FONT_SM))
                                        .text_color(palette.code_fg)
                                        .frame(false)
                                        .desired_width(desired_w)
                                        .desired_rows(desired_rows)
                                        .layouter(&mut layouter),
                                );
                            });
                    });
            } else {
                Frame::NONE
                    .fill(palette.code_bg)
                    .inner_margin(Margin::symmetric(12, 12))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_min_height(ui.available_height().max(160.0));
                        wb_empty_table_hint(
                            ui,
                            palette,
                            "等待响应 — 点击上方「发送」（或 Ctrl+Enter）发起请求",
                        );
                    });
            }
        }
    });
}

fn render_diff_lines_view(
    ui: &mut Ui,
    palette: &Palette,
    shell_id: &str,
    state: &mut DesktopAppState,
    diff: &str,
) {
    let mut lines_iter = diff.lines();
    let summary_line = lines_iter.next().unwrap_or("");
    let detail_lines: Vec<&str> = lines_iter.collect();
    let is_identical = detail_lines.is_empty();

    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            if avail_w.is_finite() && avail_w > 0.0 {
                ui.set_min_width(avail_w);
            }
            ui.label(
                RichText::new(summary_line)
                    .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                    .color(if is_identical {
                        palette.success
                    } else {
                        palette.text_primary
                    }),
            );
        });
    hline(ui, palette);

    let avail_h = ui.available_height().max(80.0);
    let mut copy_text: Option<String> = None;

    Frame::NONE
        .fill(palette.code_bg)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(avail_h);

            if is_identical {
                Frame::NONE
                    .inner_margin(Margin::symmetric(12, 12))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("基准 A 与对比 B 响应内容无差异。")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    });
                return;
            }

            let mono_font = FontId::monospace(metrics::FONT_SM);
            let add_bg = palette.diff_add_bg();
            let del_bg = palette.diff_del_bg();

            egui::ScrollArea::both()
                .id_salt(("rep_diff_scroll", shell_id))
                .min_scrolled_height(avail_h)
                .max_height(avail_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let view_w = ui.available_width().max(120.0);

                    let mut max_galley_w: f32 = 0.0;
                    let mut rows = Vec::with_capacity(detail_lines.len());
                    for line in &detail_lines {
                        let (row_bg, prefix_fg) = if line.starts_with("+ ") {
                            (Some(add_bg), Some(palette.success))
                        } else if line.starts_with("- ") {
                            (Some(del_bg), Some(palette.danger))
                        } else {
                            (None, None)
                        };

                        let mut job = LayoutJob::default();
                        job.wrap.max_width = f32::INFINITY;
                        if let Some(pfg) = prefix_fg {
                            if let Some((prefix, rest)) = line.split_once(": ") {
                                job.append(prefix, 0.0, TextFormat::simple(mono_font.clone(), pfg));
                                job.append(
                                    ": ",
                                    0.0,
                                    TextFormat::simple(mono_font.clone(), palette.text_muted),
                                );
                                job.append(
                                    rest,
                                    0.0,
                                    TextFormat::simple(mono_font.clone(), palette.code_fg),
                                );
                            } else {
                                job.append(line, 0.0, TextFormat::simple(mono_font.clone(), pfg));
                            }
                        } else {
                            job.append(
                                line,
                                0.0,
                                TextFormat::simple(mono_font.clone(), palette.code_fg),
                            );
                        }

                        let galley = ui.fonts(|f| f.layout_job(job));
                        max_galley_w = max_galley_w.max(galley.size().x);
                        rows.push((galley, row_bg, *line));
                    }

                    let full_row_w = view_w.max(max_galley_w + 20.0);
                    for (galley, row_bg, raw_line) in rows {
                        let line_h = (galley.size().y + 4.0).max(20.0);
                        let (row_rect, row_resp) = ui.allocate_exact_size(
                            Vec2::new(full_row_w, line_h),
                            egui::Sense::click(),
                        );
                        if ui.is_rect_visible(row_rect) {
                            if let Some(bg) = row_bg {
                                ui.painter().rect_filled(row_rect, CornerRadius::ZERO, bg);
                            }
                            let text_pos = pos2(
                                row_rect.left() + 10.0,
                                row_rect.center().y - galley.size().y * 0.5,
                            );
                            ui.painter().galley(text_pos, galley, palette.code_fg);
                        }
                        row_resp.context_menu(|ui| {
                            if ui.button("复制此行").clicked() {
                                copy_text = Some(raw_line.to_string());
                                ui.close_menu();
                            }
                            if ui.button("复制全部 Diff").clicked() {
                                copy_text = Some(diff.to_string());
                                ui.close_menu();
                            }
                        });
                    }
                });
        });

    if let Some(text) = copy_text {
        copy_to_clipboard(ui.ctx(), &text);
        state.toast_info("已复制到剪贴板");
    }
}

fn render_history_drawer(
    ui: &mut Ui,
    palette: &Palette,
    shell_id: &str,
    bundle: &mut RepeaterActionCtx<'_>,
) {
    ui.push_id(("rep_hist_drawer", shell_id), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        let (total_count, filter_snapshot, cmp_a, cmp_b, hist_all) = {
            let st = bundle
                .state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            (
                st.history.len(),
                st.history_filter.clone(),
                st.compare_a_id,
                st.compare_b_id,
                st.history.clone(),
            )
        };
        let filtered: Vec<RepeaterHistoryEntry> = hist_all
            .into_iter()
            .filter(|item| matches_history_filter(item, &filter_snapshot))
            .collect();

        // Top SUB_BAR_H(26) header bar aligned with Request/Response sub-bars
        toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
            ui.set_min_height(metrics::TAB_H_SUB);
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
            ui.horizontal(|ui| {
                let title = if filter_snapshot.trim().is_empty() {
                    format!("重放历史 ({total_count})")
                } else {
                    format!("重放历史 ({}/{total_count})", filtered.len())
                };
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                        .color(palette.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_bar_btn(ui, palette, "清空", false).clicked() {
                        bundle.do_clear_hist = true;
                    }
                    if compact_bar_btn(ui, palette, "刷新", false).clicked() {
                        bundle.do_load_hist = true;
                    }
                });
            });
        });

        // 24px keyword filter input strip
        Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                if avail_w.is_finite() && avail_w > 0.0 {
                    ui.set_min_width(avail_w);
                }
                let st = bundle
                    .state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                    let has_filter = !st.history_filter.is_empty();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if has_filter && compact_bar_btn(ui, palette, "×", false).clicked() {
                            st.history_filter.clear();
                        }
                        let input_w = ui.available_width().max(60.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(input_w, metrics::CONTROL_H),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add_sized(
                                    Vec2::new(input_w, metrics::CONTROL_H),
                                    egui::TextEdit::singleline(&mut st.history_filter)
                                        .font(FontId::proportional(metrics::FONT_SM))
                                        .vertical_align(Align::Center)
                                        .hint_text("筛选方法 / URL / 状态码..."),
                                );
                            },
                        );
                    });
                });
            });
        hline(ui, palette);

        let mut load_item: Option<RepeaterHistoryEntry> = None;
        let mut set_cmp_a: Option<u64> = None;
        let mut set_cmp_b: Option<u64> = None;
        let mut copy_item_text: Option<(String, &'static str)> = None;

        Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                let avail_h = ui.available_height().max(80.0);
                ui.set_min_width(ui.available_width());
                ui.set_min_height(avail_h);

                if filtered.is_empty() {
                    Frame::NONE
                        .inner_margin(Margin::symmetric(12, 14))
                        .show(ui, |ui| {
                            let msg = if total_count == 0 {
                                "暂无重放历史记录"
                            } else {
                                "无匹配的历史记录"
                            };
                            ui.label(
                                RichText::new(msg)
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        });
                    return;
                }

                egui::ScrollArea::vertical()
                    .id_salt(("rep_hist_scroll", shell_id))
                    .min_scrolled_height(avail_h)
                    .max_height(avail_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        let row_w = ui.available_width().max(120.0);
                        let method_font = theme::semibold_font_for(ui, metrics::FONT_XS);
                        let mono_xs = FontId::monospace(metrics::FONT_XS);
                        let tag_font = theme::semibold_font_for(ui, metrics::FONT_XS);

                        for item in &filtered {
                            let is_a = cmp_a == Some(item.id);
                            let is_b = cmp_b == Some(item.id);
                            let status_str = item
                                .status
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| "ERR".to_string());
                            let status_fg = item
                                .status
                                .map(|s| status_color(palette, s))
                                .unwrap_or(palette.danger);

                            let (row_rect, resp) = ui.allocate_exact_size(
                                Vec2::new(row_w, HISTORY_ROW_H),
                                egui::Sense::click(),
                            );

                            if ui.is_rect_visible(row_rect) {
                                let row_bg = if resp.hovered() {
                                    palette.bg_hover
                                } else {
                                    palette.bg_surface
                                };
                                let p = ui.painter();
                                p.rect_filled(row_rect, CornerRadius::ZERO, row_bg);

                                if is_a || is_b {
                                    p.line_segment(
                                        [
                                            pos2(row_rect.left() + 1.0, row_rect.top()),
                                            pos2(row_rect.left() + 1.0, row_rect.bottom()),
                                        ],
                                        Stroke::new(2.0_f32, palette.accent),
                                    );
                                }

                                // Line 1: Method + status + compact path/URL
                                let line1_rect = Rect::from_min_max(
                                    pos2(row_rect.left() + 8.0, row_rect.top() + 3.0),
                                    pos2(row_rect.right() - 8.0, row_rect.top() + 20.0),
                                );
                                let p1 = p.with_clip_rect(line1_rect.intersect(ui.clip_rect()));
                                let mut x = line1_rect.left();

                                let method_g = ui.fonts(|f| {
                                    f.layout_no_wrap(
                                        item.request.method.clone(),
                                        method_font.clone(),
                                        method_color(palette, &item.request.method),
                                    )
                                });
                                let mw = method_g.size().x;
                                let mh = method_g.size().y;
                                p1.galley(
                                    pos2(x, line1_rect.center().y - mh * 0.5),
                                    method_g,
                                    palette.text_primary,
                                );
                                x += mw + 6.0;

                                let status_g = ui.fonts(|f| {
                                    f.layout_no_wrap(status_str.clone(), mono_xs.clone(), status_fg)
                                });
                                let sw = status_g.size().x;
                                let sh = status_g.size().y;
                                p1.galley(
                                    pos2(x, line1_rect.center().y - sh * 0.5),
                                    status_g,
                                    status_fg,
                                );
                                x += sw + 6.0;

                                let rem_w = (line1_rect.right() - x).max(16.0);
                                let max_chars =
                                    ((rem_w / (metrics::FONT_XS * 0.64)).floor() as usize).max(8);
                                let short_url = truncate_middle(
                                    compact_url_display(&item.request.url),
                                    max_chars,
                                );
                                let url_g = ui.fonts(|f| {
                                    f.layout_no_wrap(
                                        short_url,
                                        mono_xs.clone(),
                                        palette.text_primary,
                                    )
                                });
                                let uh = url_g.size().y;
                                p1.galley(
                                    pos2(x, line1_rect.center().y - uh * 0.5),
                                    url_g,
                                    palette.text_primary,
                                );

                                // Line 2: timestamp · duration · size (+ optional [A]/[B] tag)
                                let line2_rect = Rect::from_min_max(
                                    pos2(row_rect.left() + 8.0, row_rect.top() + 21.0),
                                    pos2(row_rect.right() - 8.0, row_rect.bottom() - 3.0),
                                );
                                let p2 = p.with_clip_rect(line2_rect.intersect(ui.clip_rect()));
                                let mut meta_job = LayoutJob::default();
                                meta_job.wrap.max_width = f32::INFINITY;
                                meta_job.append(
                                    &format!(
                                        "{} · {} ms · {}",
                                        format_ms_datetime(item.ts_ms),
                                        item.duration_ms,
                                        format_bytes(item.response_preview.len() as u64)
                                    ),
                                    0.0,
                                    TextFormat::simple(mono_xs.clone(), palette.text_muted),
                                );
                                if is_a || is_b {
                                    let marker = match (is_a, is_b) {
                                        (true, true) => "  [A/B]",
                                        (true, false) => "  [A]",
                                        (false, true) => "  [B]",
                                        (false, false) => "",
                                    };
                                    meta_job.append(
                                        marker,
                                        0.0,
                                        TextFormat::simple(tag_font.clone(), palette.accent_text),
                                    );
                                }
                                let meta_g = ui.fonts(|f| f.layout_job(meta_job));
                                let meta_h = meta_g.size().y;
                                p2.galley(
                                    pos2(line2_rect.left(), line2_rect.center().y - meta_h * 0.5),
                                    meta_g,
                                    palette.text_muted,
                                );

                                // Bottom 1px row hairline
                                p.line_segment(
                                    [
                                        pos2(row_rect.left(), row_rect.bottom()),
                                        pos2(row_rect.right(), row_rect.bottom()),
                                    ],
                                    Stroke::new(metrics::STROKE_UI, palette.divider),
                                );
                            }

                            let hover_tip = if let Some(err) = &item.error {
                                format!(
                                    "{} {}\n错误: {err}\n双击回填编辑器 · 右键更多操作",
                                    item.request.method, item.request.url
                                )
                            } else {
                                format!(
                                    "{} {} ({})\n双击回填编辑器 · 右键更多操作",
                                    item.request.method, item.request.url, item.status_text
                                )
                            };
                            let resp = resp.on_hover_text(hover_tip);

                            if resp.double_clicked() {
                                load_item = Some(item.clone());
                            }

                            resp.context_menu(|ui| {
                                if ui.button("回填到编辑器").clicked() {
                                    load_item = Some(item.clone());
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("设为 Diff 基准 A").clicked() {
                                    set_cmp_a = Some(item.id);
                                    ui.close_menu();
                                }
                                if ui.button("设为 Diff 对比 B").clicked() {
                                    set_cmp_b = Some(item.id);
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("复制 cURL").clicked() {
                                    let curl = build_curl_command(
                                        &item.request.method,
                                        &item.request.url,
                                        &item.request.headers,
                                        &item.request.body,
                                        item.request.follow_redirects,
                                    );
                                    copy_item_text = Some((curl, "已复制 cURL 命令"));
                                    ui.close_menu();
                                }
                                if ui.button("复制 URL").clicked() {
                                    copy_item_text =
                                        Some((item.request.url.clone(), "已复制请求 URL"));
                                    ui.close_menu();
                                }
                            });
                        }
                    });
            });

        if let Some(item) = load_item {
            let st = bundle
                .state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            load_history_into_state(st, &item);
            bundle.state.toast_info("已回填历史请求到编辑器");
        }
        if let Some(id) = set_cmp_a {
            let st = bundle
                .state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            st.compare_a_id = Some(id);
            st.resp_view = RespViewMode::Compare;
        }
        if let Some(id) = set_cmp_b {
            let st = bundle
                .state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            st.compare_b_id = Some(id);
            st.resp_view = RespViewMode::Compare;
        }
        if let Some((text, msg)) = copy_item_text {
            copy_to_clipboard(ui.ctx(), &text);
            bundle.state.toast_info(msg);
        }
    });
}
