//! RepeaterTab: IDEA-style HTTP client with adaptive URL bar, resizable
//! request/response split, raw HTTP preview, cURL copy, semantic diff, and
//! history drawer (cpui port).

use cpui::{Key, Shortcut, Ui};

use crate::backend::{PendingResult, RepeaterHistoryEntry, RepeaterRequest, RepeaterResponse};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::next::theme::Palette;
use crate::ui::next::workbench::common::{
    format_ms_datetime, take_tab_refresh, wb_empty_table_hint, workbench_toolbar,
};

const HTTP_METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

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
    split_req_w: f32,
    split_req_h: f32,
    split_hist_w: f32,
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
            split_req_w: 0.0,
            split_req_h: 0.0,
            split_hist_w: 0.0,
        }
    }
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

fn status_color(palette: &Palette, status: u16) -> cpui::Color {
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

fn method_color(palette: &Palette, method: &str) -> cpui::Color {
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

fn render_pane_section_strip(ui: &mut Ui<'_>, palette: &Palette, title: &str, right_meta: &str) {
    ui.column()
        .w_fill()
        .bg(palette.bg_surface)
        .px(10)
        .py(3)
        .children(|ui| {
            ui.row().fill().items_center().children(|ui| {
                ui.text(title)
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.text_muted);
                ui.spacer();
                if !right_meta.is_empty() {
                    ui.text(right_meta)
                        .mono()
                        .text_sm()
                        .text_color(palette.text_muted);
                }
            });
        });
    components::hline(ui, palette);
}

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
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

    // 1. Top request bar.
    let shell_url_copy = state.find_shell(shell_id).map(|s| s.url.clone());
    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id);
                let sending = st.pending_send.is_some();

                let method_opts: Vec<(String, String)> = HTTP_METHODS
                    .iter()
                    .map(|m| ((*m).to_string(), (*m).to_string()))
                    .collect();
                let mut chosen_method = st.method.clone();
                if !method_opts.iter().any(|(v, _)| *v == chosen_method) {
                    chosen_method = "GET".to_string();
                }
                ui.select(&mut chosen_method, &method_opts)
                    .w(84.0)
                    .small();
                if chosen_method != st.method {
                    st.method = chosen_method;
                }

                let url_resp = ui
                    .text_input(&mut st.url)
                    .mono()
                    .small()
                    .w_fill()
                    .placeholder("http://127.0.0.1:8080/...")
                    .response();
                if !sending && url_resp.submitted() {
                    do_send = true;
                }

                let options_resp = ui.button("选项 ▼").outline().small().response();
                ui.popover(&options_resp).children(|ui| {
                    ui.column().w(260.0).gap(4).children(|ui| {
                        ui.checkbox(&mut st.follow_redirects, "跟随重定向");
                        ui.checkbox(&mut st.use_shell_proxy, "使用目标代理");
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text("超时:")
                                .text_sm()
                                .text_color(palette.text_muted);
                            ui.number_input(&mut st.timeout_ms, 1000..=120_000)
                                .step(500)
                                .w(96.0);
                            ui.text("ms")
                                .text_sm()
                                .text_color(palette.text_muted);
                        });
                        if let Some(u) = &shell_url_copy {
                            components::hline(ui, &palette);
                            if ui
                                .button("填入当前目标地址")
                                .outline()
                                .small()
                                .clicked()
                            {
                                st.url = u.clone();
                                ui.close_popover();
                            }
                        }
                    });
                });

                let hist_lbl = format!("历史 ({})", st.history.len());
                let hist_btn = ui.button(hist_lbl).small();
                let hist_btn = if st.show_history {
                    hist_btn.primary()
                } else {
                    hist_btn.ghost()
                };
                if hist_btn
                    .tooltip("展开/收起右侧重放历史抽屉")
                    .clicked()
                {
                    st.show_history = !st.show_history;
                }

                if sending {
                    ui.spinner();
                }
                if ui
                    .button("发送 (Ctrl+Enter)")
                    .primary()
                    .small()
                    .disabled(sending)
                    .tooltip("Enter（地址栏）或 Ctrl+Enter 发送请求")
                    .clicked()
                {
                    do_send = true;
                }
            });
    });
    if ui.shortcut_pressed(Shortcut::command(Key::Enter)) {
        let sending = state
            .workbench_store
            .get::<RepeaterState>(shell_id)
            .is_some_and(|s| s.pending_send.is_some());
        if !sending {
            do_send = true;
        }
    }

    let err_copy = state
        .workbench_store
        .get::<RepeaterState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        let mut closed = false;
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .px(12)
            .py(4)
            .children(|ui| {
                ui.text(err.as_str()).text_sm().text_color(palette.danger);
                ui.spacer();
                if ui.button("关闭").outline().small().clicked() {
                    closed = true;
                }
            });
        if closed {
            state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id)
                .error = None;
        }
        components::hline(ui, &palette);
    }

    // 2. Main resizable split.
    let (win_w, win_h) = ui.window_size();
    let show_history = state
        .workbench_store
        .get_or_default::<RepeaterState>(shell_id)
        .show_history;

    if show_history {
        let mut hist_w = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id)
            .split_hist_w;
        if hist_w <= 0.0 {
            hist_w = (win_w * 0.24).clamp(210.0, 360.0);
        }
        ui.resizable(&mut hist_w)
            .size_second()
            .min(210.0)
            .min_rest(380.0)
            .first(|ui| {
                render_req_resp_split(ui, &palette, shell_id, state, win_w, win_h);
            })
            .second(|ui| {
                render_history_drawer(ui, &palette, shell_id, state, &mut do_load_hist, &mut do_clear_hist);
            });
        state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id)
            .split_hist_w = hist_w;
    } else {
        ui.column().fill().children(|ui| {
            render_req_resp_split(ui, &palette, shell_id, state, win_w, win_h);
        });
    }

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
    ui: &mut Ui<'_>,
    palette: &Palette,
    shell_id: &str,
    state: &mut DesktopAppState,
    win_w: f32,
    _win_h: f32,
) {
    let show_history = state
        .workbench_store
        .get_or_default::<RepeaterState>(shell_id)
        .show_history;
    let mut req_w = state
        .workbench_store
        .get_or_default::<RepeaterState>(shell_id)
        .split_req_w;
    let available_w = if show_history { win_w * 0.76 } else { win_w };
    if req_w <= 0.0 {
        req_w = (available_w * 0.48).clamp(240.0, 520.0);
    }
    ui.resizable(&mut req_w)
        .min(220.0)
        .min_rest(240.0)
        .first(|ui| {
            render_request_pane(ui, palette, shell_id, state);
        })
        .second(|ui| {
            render_response_pane(ui, palette, shell_id, state);
        });
    state
        .workbench_store
        .get_or_default::<RepeaterState>(shell_id)
        .split_req_w = req_w;
}

fn render_request_pane(
    ui: &mut Ui<'_>,
    palette: &Palette,
    shell_id: &str,
    state: &mut DesktopAppState,
) {
    ui.column().fill().gap(0).children(|ui| {
        let mut copy_raw = false;
        let mut copy_curl = false;
        let mut format_req_json = false;
        let mut pending_header: Option<(&'static str, &'static str)> = None;

        components::toolbar_strip(ui, palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(8)
                .gap(4)
                .children(|ui| {
                    let st = state
                        .workbench_store
                        .get_or_default::<RepeaterState>(shell_id);
                    for (mode, label) in [
                        (ReqViewMode::Structured, "请求头/体"),
                        (ReqViewMode::RawPreview, "Raw 预览"),
                    ] {
                        let active = st.req_view == mode;
                        let btn = ui.button(label).small();
                        let btn = if active { btn.primary() } else { btn.ghost() };
                        if btn.clicked() {
                            st.req_view = mode;
                        }
                    }
                    ui.spacer();
                    let quick_resp = ui.button("快捷头 ▼").outline().small().response();
                    ui.popover(&quick_resp).children(|ui| {
                        ui.column().w(300.0).gap(2).children(|ui| {
                            for (label, key, value) in [
                                ("Content-Type: application/json", "Content-Type", "application/json"),
                                (
                                    "Content-Type: application/x-www-form-urlencoded",
                                    "Content-Type",
                                    "application/x-www-form-urlencoded",
                                ),
                                ("Cookie: session=", "Cookie", "session="),
                                (
                                    "Authorization: Bearer <token>",
                                    "Authorization",
                                    "Bearer <token>",
                                ),
                                ("X-Forwarded-For: 127.0.0.1", "X-Forwarded-For", "127.0.0.1"),
                            ] {
                                if ui.menu_item(label).clicked() {
                                    pending_header = Some((key, value));
                                }
                            }
                        });
                    });
                    if ui
                        .button("JSON 格式化")
                        .outline()
                        .small()
                        .tooltip("格式化请求体 JSON")
                        .clicked()
                    {
                        format_req_json = true;
                    }
                    if ui
                        .button("复制 Raw")
                        .outline()
                        .small()
                        .tooltip("一键复制只读 HTTP/1.1 原始报文")
                        .clicked()
                    {
                        copy_raw = true;
                    }
                    if ui
                        .button("复制 cURL")
                        .outline()
                        .small()
                        .tooltip("一键复制当前请求的 cURL 命令")
                        .clicked()
                    {
                        copy_curl = true;
                    }
                });
        });
        components::hline(ui, palette);

        if let Some((key, value)) = pending_header {
            let st = state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            upsert_header_line(&mut st.headers_text, key, value);
        }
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
            ui.copy_text(raw);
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
            ui.copy_text(curl);
            state.toast_info("已复制 cURL 命令");
        }

        let req_view = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id)
            .req_view;
        match req_view {
            ReqViewMode::Structured => {
                let mut hdr_h = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id)
                    .split_req_h;
                if hdr_h <= 0.0 {
                    hdr_h = 170.0;
                }
                ui.resizable(&mut hdr_h)
                    .vertical()
                    .min(72.0)
                    .min_rest(96.0)
                    .first(|ui| {
                        ui.column().fill().gap(0).children(|ui| {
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
                            ui.column()
                                .fill()
                                .bg(palette.code_bg)
                                .px(10)
                                .py(6)
                                .children(|ui| {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<RepeaterState>(shell_id);
                                    code_editor::render(
                                        ui,
                                        palette,
                                        &format!("repeater_headers_{shell_id}"),
                                        &mut st.headers_text,
                                        CodeLang::Yaml,
                                        true,
                                        true,
                                        false,
                                        "Header-Name: value",
                                    );
                                });
                        });
                    })
                    .second(|ui| {
                        ui.column().fill().gap(0).children(|ui| {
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
                            ui.column()
                                .fill()
                                .bg(palette.code_bg)
                                .px(10)
                                .py(6)
                                .children(|ui| {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<RepeaterState>(shell_id);
                                    code_editor::render(
                                        ui,
                                        palette,
                                        &format!("repeater_body_{shell_id}"),
                                        &mut st.body_text,
                                        CodeLang::Auto,
                                        true,
                                        true,
                                        false,
                                        "可选请求体内容...",
                                    );
                                });
                        });
                    });
                state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id)
                    .split_req_h = hdr_h;
            }
            ReqViewMode::RawPreview => {
                let display_text = {
                    let st = state
                        .workbench_store
                        .get_or_default::<RepeaterState>(shell_id);
                    build_raw_http_preview(
                        &st.method,
                        &st.url,
                        &parse_headers_lines(&st.headers_text),
                        &st.body_text,
                    )
                    .replace("\r\n", "\n")
                };
                render_pane_section_strip(
                    ui,
                    palette,
                    "只读 HTTP/1.1 报文预览",
                    &format_bytes(display_text.len() as u64),
                );
                let mut buf = display_text;
                ui.column().fill().children(|ui| {
                    ui.column()
                        .fill()
                        .bg(palette.code_bg)
                        .px(10)
                        .py(6)
                        .children(|ui| {
                            ui.textarea(&mut buf)
                                .mono()
                                .unframed()
                                .read_only()
                                .no_wrap()
                                .h_fill()
                                .w_fill();
                        });
                });
            }
        }
    });
}

fn render_response_pane(
    ui: &mut Ui<'_>,
    palette: &Palette,
    shell_id: &str,
    state: &mut DesktopAppState,
) {
    ui.column().fill().gap(0).children(|ui| {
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

        components::toolbar_strip(ui, palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(8)
                .gap(4)
                .children(|ui| {
                    let st = state
                        .workbench_store
                        .get_or_default::<RepeaterState>(shell_id);
                    for (mode, label) in [
                        (RespViewMode::Body, "响应体"),
                        (RespViewMode::Headers, "响应头"),
                        (RespViewMode::Compare, "Diff"),
                    ] {
                        let active = st.resp_view == mode;
                        let btn = ui.button(label).small();
                        let btn = if active { btn.primary() } else { btn.ghost() };
                        if btn.clicked() {
                            st.resp_view = mode;
                        }
                    }
                    if st.resp_view != RespViewMode::Compare {
                        if let Some(resp) = &resp_opt {
                            ui.text(format!("{} {}", resp.status, resp.status_text))
                                .text_sm()
                                .font_semibold()
                                .text_color(status_color(palette, resp.status));
                            ui.text(format!(
                                "{} ms · {}",
                                resp.duration_ms,
                                format_bytes(resp.body_size as u64)
                            ))
                            .mono()
                            .text_sm()
                            .text_color(palette.text_muted);
                        }
                    }
                    ui.spacer();
                    match st.resp_view {
                        RespViewMode::Body => {
                            if let Some(resp) = &resp_opt {
                                if ui
                                    .button("换行")
                                    .ghost()
                                    .small()
                                    .tooltip("切换响应自动换行")
                                    .clicked()
                                {
                                    st.resp_wrap = !st.resp_wrap;
                                }
                                if ui
                                    .button("格式化")
                                    .outline()
                                    .small()
                                    .tooltip("按 JSON 格式化响应体")
                                    .clicked()
                                {
                                    format_resp_json = true;
                                }
                                if ui
                                    .button("复制")
                                    .outline()
                                    .small()
                                    .tooltip("复制响应体")
                                    .clicked()
                                {
                                    copy_payload = Some(resp.body_text.clone());
                                }
                            }
                        }
                        RespViewMode::Headers => {
                            if let Some(resp) = &resp_opt {
                                if ui
                                    .button("换行")
                                    .ghost()
                                    .small()
                                    .tooltip("切换自动换行")
                                    .clicked()
                                {
                                    st.resp_wrap = !st.resp_wrap;
                                }
                                if ui
                                    .button("复制")
                                    .outline()
                                    .small()
                                    .tooltip("复制响应头")
                                    .clicked()
                                {
                                    copy_payload = Some(format_headers_lines(&resp.headers));
                                }
                            }
                        }
                        RespViewMode::Compare => {
                            if let Some(diff) = &diff_summary_opt {
                                if ui
                                    .button("复制")
                                    .outline()
                                    .small()
                                    .tooltip("复制差异摘要")
                                    .clicked()
                                {
                                    copy_payload = Some(diff.clone());
                                }
                            }
                        }
                    }
                });
        });
        components::hline(ui, palette);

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
            ui.copy_text(text);
            state.toast_info("已复制到剪贴板");
        }

        let active_view = state
            .workbench_store
            .get_or_default::<RepeaterState>(shell_id)
            .resp_view;

        if active_view == RespViewMode::Compare {
            if history_clone.len() < 2 {
                wb_empty_table_hint(ui, palette, "历史记录不足两条，无法对比。");
            } else {
                components::toolbar_strip(ui, palette, |ui| {
                    ui.row()
                        .fill()
                        .items_center()
                        .px(8)
                        .gap(6)
                        .children(|ui| {
                            ui.text("基准 A:")
                                .text_sm()
                                .text_color(palette.text_muted);
                            let mut a_sel = cmp_a.unwrap_or(0);
                            let opts: Vec<(u64, String)> = std::iter::once((0u64, "选择".to_string()))
                                .chain(history_clone.iter().map(|h| {
                                    (
                                        h.id,
                                        format!("#{} {} {}", h.id, h.request.method, h.status_text),
                                    )
                                }))
                                .collect();
                            ui.select(&mut a_sel, &opts).w(120.0).small();
                            cmp_a = (a_sel != 0).then_some(a_sel);

                            if ui
                                .button("⇄")
                                .ghost()
                                .small()
                                .tooltip("交换基准 A 与对比 B")
                                .clicked()
                            {
                                std::mem::swap(&mut cmp_a, &mut cmp_b);
                            }

                            ui.text("对比 B:")
                                .text_sm()
                                .text_color(palette.text_muted);
                            let mut b_sel = cmp_b.unwrap_or(0);
                            ui.select(&mut b_sel, &opts).w(120.0).small();
                            cmp_b = (b_sel != 0).then_some(b_sel);

                            let item_a =
                                cmp_a.and_then(|id| history_clone.iter().find(|h| h.id == id));
                            let item_b =
                                cmp_b.and_then(|id| history_clone.iter().find(|h| h.id == id));
                            if let (Some(a), Some(b)) = (item_a, item_b) {
                                ui.spacer();
                                let a_st = a
                                    .status
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| "ERR".into());
                                let b_st = b
                                    .status
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| "ERR".into());
                                ui.text(format!(
                                    "#{} {} ({}ms) → #{} {} ({}ms)",
                                    a.id, a_st, a.duration_ms, b.id, b_st, b.duration_ms
                                ))
                                .mono()
                                .text_sm()
                                .text_color(palette.text_muted);
                            }
                        });
                });
                components::hline(ui, palette);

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
                    render_diff_lines_view(ui, palette, state, &diff);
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
                let wrap = state
                    .workbench_store
                    .get_or_default::<RepeaterState>(shell_id)
                    .resp_wrap;
                let mut buf = text;
                ui.column().fill().children(|ui| {
                    ui.column()
                        .fill()
                        .bg(palette.code_bg)
                        .px(10)
                        .py(6)
                        .children(|ui| {
                            let mut input = ui
                                .textarea(&mut buf)
                                .mono()
                                .unframed()
                                .read_only()
                                .h_fill()
                                .w_fill();
                            if !wrap {
                                input = input.no_wrap();
                            }
                            let _ = input;
                        });
                });
            } else {
                wb_empty_table_hint(
                    ui,
                    palette,
                    "等待响应 — 点击上方「发送」（或 Ctrl+Enter）发起请求",
                );
            }
        }
    });
}

fn render_diff_lines_view(ui: &mut Ui<'_>, palette: &Palette, state: &mut DesktopAppState, diff: &str) {
    let mut lines_iter = diff.lines();
    let summary_line = lines_iter.next().unwrap_or("");
    let detail_lines: Vec<&str> = lines_iter.collect();
    let is_identical = detail_lines.is_empty();

    ui.column()
        .w_fill()
        .bg(palette.bg_surface)
        .px(10)
        .py(4)
        .children(|ui| {
            ui.text(summary_line)
                .text_sm()
                .font_semibold()
                .text_color(if is_identical {
                    palette.success
                } else {
                    palette.text_primary
                });
        });
    components::hline(ui, palette);

    let mut copy_text: Option<String> = None;
    if is_identical {
        wb_empty_table_hint(ui, palette, "基准 A 与对比 B 响应内容无差异。");
        return;
    }
    ui.column()
        .fill()
        .bg(palette.code_bg)
        .px(8)
        .py(6)
        .children(|ui| {
            ui.scroll().fill().both_axes().children(|ui| {
                ui.column().w_fill().gap(2).children(|ui| {
                    for line in &detail_lines {
                        let (bg, fg) = if line.starts_with("+ ") {
                            (Some(palette.success_soft), palette.success)
                        } else if line.starts_with("- ") {
                            (Some(palette.danger_soft), palette.danger)
                        } else {
                            (None, palette.code_fg)
                        };
                        let mut row = ui.column().w_fill().px(6).py(1);
                        if let Some(bg) = bg {
                            row = row.bg(bg);
                        }
                        let (_, resp) = row.children_with_response(|ui| {
                            ui.text(*line).mono().text_sm().text_color(fg);
                        });
                        if resp.secondary_clicked() {
                            copy_text = Some((*line).to_string());
                        }
                    }
                });
            });
        });
    if let Some(text) = copy_text {
        ui.copy_text(text);
        state.toast_info("已复制到剪贴板");
    }
}

fn render_history_drawer(
    ui: &mut Ui<'_>,
    palette: &Palette,
    shell_id: &str,
    state: &mut DesktopAppState,
    do_load_hist: &mut bool,
    do_clear_hist: &mut bool,
) {
    ui.column().fill().gap(0).children(|ui| {
        let (total_count, filter_snapshot, cmp_a, cmp_b, hist_all) = {
            let st = state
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

        components::toolbar_strip(ui, palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(8)
                .gap(4)
                .children(|ui| {
                    let title = if filter_snapshot.trim().is_empty() {
                        format!("重放历史 ({total_count})")
                    } else {
                        format!("重放历史 ({}/{total_count})", filtered.len())
                    };
                    ui.text(title)
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_primary);
                    ui.spacer();
                    if ui.button("刷新").ghost().small().clicked() {
                        *do_load_hist = true;
                    }
                    if ui.button("清空").ghost().small().clicked() {
                        *do_clear_hist = true;
                    }
                });
        });

        ui.column()
            .w_fill()
            .bg(palette.bg_surface)
            .px(8)
            .py(4)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(4).children(|ui| {
                    let st = state
                        .workbench_store
                        .get_or_default::<RepeaterState>(shell_id);
                    let resp = ui
                        .text_input(&mut st.history_filter)
                        .small()
                        .w_fill()
                        .placeholder("筛选方法 / URL / 状态码...")
                        .response();
                    if !st.history_filter.is_empty()
                        && ui
                            .button("×")
                            .ghost()
                            .small()
                            .w(22.0)
                            .clicked()
                    {
                        st.history_filter.clear();
                    }
                    let _ = resp;
                });
            });
        components::hline(ui, palette);

        let mut load_item: Option<RepeaterHistoryEntry> = None;
        let mut set_cmp_a: Option<u64> = None;
        let mut set_cmp_b: Option<u64> = None;
        let mut copy_item_text: Option<(String, &'static str)> = None;

        if filtered.is_empty() {
            wb_empty_table_hint(
                ui,
                palette,
                if total_count == 0 {
                    "暂无重放历史记录"
                } else {
                    "无匹配的历史记录"
                },
            );
        } else {
            ui.column()
                .fill()
                .bg(palette.bg_surface)
                .gap(0)
                .children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(0).children(|ui| {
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
                                let marker = match (is_a, is_b) {
                                    (true, true) => "  [A/B]",
                                    (true, false) => "  [A]",
                                    (false, true) => "  [B]",
                                    (false, false) => "",
                                };
                                let hover_tip = if let Some(err) = &item.error {
                                    format!(
                                        "{} {}\n错误: {err}\n右键更多操作",
                                        item.request.method, item.request.url
                                    )
                                } else {
                                    format!(
                                        "{} {} ({})\n右键更多操作",
                                        item.request.method, item.request.url, item.status_text
                                    )
                                };
                                let mut bg = palette.bg_surface;
                                if is_a || is_b {
                                    bg = palette.bg_selected;
                                }
                                let (_, resp) = ui
                                    .column()
                                    .w_fill()
                                    .bg(bg)
                                    .px(8)
                                    .py(4)
                                    .gap(1)
                                    .hover(|s| s.bg(palette.bg_hover))
                                    .children_with_response(|ui| {
                                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                                            ui.text(item.request.method.as_str())
                                                .text_sm()
                                                .font_semibold()
                                                .text_color(method_color(palette, &item.request.method));
                                            ui.text(status_str.as_str())
                                                .mono()
                                                .text_sm()
                                                .text_color(status_fg);
                                            ui.text(compact_url_display(&item.request.url))
                                                .mono()
                                                .text_sm()
                                                .text_color(palette.text_primary)
                                                .truncate()
                                                .w_fill();
                                            if !marker.is_empty() {
                                                ui.text(marker.trim())
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(palette.accent_text);
                                            }
                                        });
                                        ui.text(format!(
                                            "{} · {} ms · {}",
                                            format_ms_datetime(item.ts_ms),
                                            item.duration_ms,
                                            format_bytes(item.response_preview.len() as u64)
                                        ))
                                        .mono()
                                        .text_sm()
                                        .text_color(palette.text_muted);
                                    });
                                components::hline(ui, palette);
                                ui.context_menu(&resp).children(|ui| {
                                    if ui.menu_item("回填到编辑器").clicked() {
                                        load_item = Some(item.clone());
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item("设为 Diff 基准 A").clicked() {
                                        set_cmp_a = Some(item.id);
                                    }
                                    if ui.menu_item("设为 Diff 对比 B").clicked() {
                                        set_cmp_b = Some(item.id);
                                    }
                                    ui.menu_separator();
                                    if ui.menu_item("复制 cURL").clicked() {
                                        let curl = build_curl_command(
                                            &item.request.method,
                                            &item.request.url,
                                            &item.request.headers,
                                            &item.request.body,
                                            item.request.follow_redirects,
                                        );
                                        copy_item_text = Some((curl, "已复制 cURL 命令"));
                                    }
                                    if ui.menu_item("复制 URL").clicked() {
                                        copy_item_text =
                                            Some((item.request.url.clone(), "已复制请求 URL"));
                                    }
                                });
                                ui.tooltip(&resp, hover_tip);
                                if resp.double_clicked() {
                                    load_item = Some(item.clone());
                                }
                            }
                        });
                    });
                });
        }

        if let Some(item) = load_item {
            let st = state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            load_history_into_state(st, &item);
            state.toast_info("已回填历史请求到编辑器");
        }
        if let Some(id) = set_cmp_a {
            let st = state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            st.compare_a_id = Some(id);
            st.resp_view = RespViewMode::Compare;
        }
        if let Some(id) = set_cmp_b {
            let st = state
                .workbench_store
                .get_or_default::<RepeaterState>(shell_id);
            st.compare_b_id = Some(id);
            st.resp_view = RespViewMode::Compare;
        }
        if let Some((text, msg)) = copy_item_text {
            ui.copy_text(text);
            state.toast_info(msg);
        }
    });
}
