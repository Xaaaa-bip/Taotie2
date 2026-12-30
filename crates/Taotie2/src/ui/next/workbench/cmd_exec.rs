//! CmdExecTab: slim single-row command bar + full-bleed console output
//! + docked prompt input (cpui port).

use std::time::Instant;

use cpui::{Key, Shortcut, Ui};

use crate::backend::{CmdExecResult, PendingResult, PublicShellProfile, TextEncoding};
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::next::theme::Palette;
use crate::ui::next::workbench::common::{
    format_encoding_label, take_tab_refresh, workbench_toolbar,
};

const SYNTAX_HIGHLIGHT_MAX_BYTES: usize = 64 * 1024;

const QUICK_COMMANDS: &[&str] = &[
    "whoami",
    "id",
    "hostname",
    "pwd",
    "uname -a",
    "env",
    "ip addr",
    "ipconfig /all",
];

const TEMPLATE_PRESETS: &[(&str, &str)] = &[
    ("POSIX sh", "sh -c \"{command}\""),
    ("Bash", "bash -c \"{command}\""),
    ("Windows cmd", "cmd /c \"{command}\""),
    ("PowerShell", "powershell -NoProfile -Command \"{command}\""),
    ("直接执行", "{command}"),
];

const ENCODING_CHOICES: &[TextEncoding] = &[
    TextEncoding::Auto,
    TextEncoding::Utf8,
    TextEncoding::Gbk,
    TextEncoding::Gb2312,
];

struct CmdExecState {
    command: String,
    active_command: String,
    output: String,
    last_exit_code: Option<i32>,
    last_duration_ms: Option<u64>,
    last_cwd: Option<String>,
    history: Vec<String>,
    history_idx: Option<usize>,
    error: Option<String>,
    auto_focus: bool,
    started_at: Option<Instant>,
    pending: Option<PendingResult<CmdExecResult>>,
    pending_encoding: Option<PendingResult<PublicShellProfile>>,
    command_template: String,
    template_customized: bool,
    search_open: bool,
    search_query: String,
    search_focus_requested: bool,
}

impl Default for CmdExecState {
    fn default() -> Self {
        Self {
            command: String::new(),
            active_command: String::new(),
            output: String::new(),
            last_exit_code: None,
            last_duration_ms: None,
            last_cwd: None,
            history: Vec::new(),
            history_idx: None,
            error: None,
            auto_focus: true,
            started_at: None,
            pending: None,
            pending_encoding: None,
            command_template: String::new(),
            template_customized: false,
            search_open: false,
            search_query: String::new(),
            search_focus_requested: false,
        }
    }
}

fn short_encoding_label(enc: TextEncoding) -> &'static str {
    match enc {
        TextEncoding::Auto => "Auto",
        TextEncoding::Utf8 => "UTF-8",
        TextEncoding::Gbk => "GBK",
        TextEncoding::Gb2312 => "GB2312",
    }
}

fn looks_like_path(s: &str) -> bool {
    let b = s.as_bytes();
    s.starts_with('/')
        || s.starts_with("\\\\")
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/'))
}

fn extract_shell_cwd(shell: &PublicShellProfile) -> Option<&str> {
    for key in ["currentDir", "cwd", "webRoot"] {
        if let Some(val) = shell
            .extras
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(val);
        }
    }
    for key in ["PWD", "CD"] {
        if let Some(val) = shell
            .env
            .get(key)
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(val);
        }
    }
    None
}

fn format_session_header(conn_state: &TargetConnState, cwd: Option<&str>) -> String {
    match conn_state {
        TargetConnState::Online { info, .. } => {
            let mut parts: Vec<String> = Vec::with_capacity(3);
            let user = info.user.trim();
            let host = info.hostname.trim();
            if !user.is_empty() && !host.is_empty() {
                parts.push(format!("{user}@{host}"));
            } else if !user.is_empty() {
                parts.push(user.to_string());
            } else if !host.is_empty() {
                parts.push(host.to_string());
            }

            let os = info.os.trim();
            let arch = info.arch.trim();
            if !os.is_empty() && !arch.is_empty() {
                if os.to_ascii_lowercase().contains(&arch.to_ascii_lowercase()) {
                    parts.push(os.to_string());
                } else {
                    parts.push(format!("{os} {arch}"));
                }
            } else if !os.is_empty() {
                parts.push(os.to_string());
            } else if !arch.is_empty() {
                parts.push(arch.to_string());
            }

            if let Some(dir) = cwd.map(str::trim).filter(|s| !s.is_empty()) {
                parts.push(dir.to_string());
            }

            if parts.is_empty() {
                "# 目标已在线，输入命令后按 Enter 执行".to_string()
            } else {
                format!("# {}", parts.join(" · "))
            }
        }
        TargetConnState::Testing => "# 正在检测目标连通性...".to_string(),
        TargetConnState::Unknown => {
            "# 目标尚未检测，可点击顶部「测试」检查连通性 · Enter 执行 · ↑↓ 历史".to_string()
        }
        TargetConnState::Offline { .. } => {
            "# 目标当前离线，可点击顶部「测试」检查连通性".to_string()
        }
    }
}

fn find_ci_ranges(haystack: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() || haystack.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    if needle.is_ascii() {
        let h_bytes = haystack.as_bytes();
        let n_bytes = needle.as_bytes();
        if n_bytes.len() > h_bytes.len() {
            return ranges;
        }
        let mut i = 0;
        let limit = h_bytes.len() - n_bytes.len();
        while i <= limit {
            if h_bytes[i..i + n_bytes.len()].eq_ignore_ascii_case(n_bytes) {
                ranges.push((i, i + n_bytes.len()));
                i += n_bytes.len();
            } else {
                i += 1;
            }
        }
        return ranges;
    }

    let n_chars: Vec<char> = needle.chars().collect();
    let h_chars: Vec<(usize, char)> = haystack.char_indices().collect();
    if n_chars.len() > h_chars.len() {
        return ranges;
    }
    let mut i = 0;
    let limit = h_chars.len() - n_chars.len();
    while i <= limit {
        let matched = n_chars.iter().enumerate().all(|(offset, &nc)| {
            let hc = h_chars[i + offset].1;
            hc == nc || hc.to_lowercase().eq(nc.to_lowercase())
        });
        if matched {
            let start = h_chars[i].0;
            let end = if i + n_chars.len() < h_chars.len() {
                h_chars[i + n_chars.len()].0
            } else {
                haystack.len()
            };
            ranges.push((start, end));
            i += n_chars.len();
        } else {
            i += 1;
        }
    }
    ranges
}

fn count_ci_matches(haystack: &str, needle: &str) -> usize {
    find_ci_ranges(haystack, needle).len()
}

fn console_line_color(line: &str, console_fg: cpui::Color, palette: &Palette) -> cpui::Color {
    let content = line.trim_end_matches(['\r', '\n']);
    if content.starts_with("> ") {
        if let Some(meta_start) = content.rfind("  [exit ") {
            let inside = &content[meta_start + 2..];
            let exit_code = inside
                .strip_prefix("[exit ")
                .and_then(|rest| rest.split([' ', '·']).next())
                .and_then(|s| s.trim().parse::<i32>().ok());
            return match exit_code {
                Some(0) => palette.success,
                Some(c) if !(0..126).contains(&c) => palette.danger,
                Some(_) => palette.warning,
                None => palette.text_muted,
            };
        }
        return palette.accent_text;
    }
    if content.starts_with("(退出码: ") {
        return palette.text_muted;
    }
    console_fg
}

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let refresh_requested = take_tab_refresh(state, shell_id, WorkbenchTab::CmdExec);
    let mut shell_opt = state.find_shell(shell_id).cloned();
    let conn_state = state
        .shell_states
        .get(shell_id)
        .cloned()
        .unwrap_or_default();

    let mut run_command: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut finished_meta: Option<(i32, u64)> = None;
    let mut saved_encoding_profile: Option<PublicShellProfile> = None;
    let mut encoding_err: Option<String> = None;

    {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let elapsed_ms = st
                .started_at
                .take()
                .map(|t| t.elapsed().as_millis() as u64)
                .unwrap_or(0);
            let cmd_label = std::mem::take(&mut st.active_command);
            match res {
                Ok(out) => {
                    st.last_exit_code = Some(out.exit_code);
                    st.last_duration_ms = Some(elapsed_ms);
                    st.error = None;
                    let cmd_lc = cmd_label.trim().to_ascii_lowercase();
                    if out.exit_code == 0 && (cmd_lc == "pwd" || cmd_lc == "cd") {
                        if let Some(dir) = out
                            .stdout
                            .lines()
                            .map(str::trim)
                            .find(|l| !l.is_empty() && looks_like_path(l))
                        {
                            st.last_cwd = Some(dir.to_string());
                        }
                    }
                    let body = if out.stdout.trim_end().is_empty() {
                        format!("(退出码: {}, 无标准输出)", out.exit_code)
                    } else {
                        out.stdout.trim_end().to_string()
                    };
                    let header =
                        format!("> {cmd_label}  [exit {} · {elapsed_ms} ms]", out.exit_code);
                    if !st.output.is_empty() {
                        st.output.push_str("\n\n");
                    }
                    st.output.push_str(&header);
                    st.output.push('\n');
                    st.output.push_str(&body);
                    finished_meta = Some((out.exit_code, elapsed_ms));
                }
                Err(e) => {
                    let msg = format!("命令执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_encoding) {
            match res {
                Ok(saved) => saved_encoding_profile = Some(saved),
                Err(e) => encoding_err = Some(format!("切换编码失败: {e}")),
            }
        }
    }

    if let Some((code, ms)) = finished_meta {
        state.record_op(format!("cmd ({code})"), ms);
        state.mark_shell_online(shell_id, None, Some(ms));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }
    if let Some(saved) = saved_encoding_profile {
        if let Some(slot) = state.shells.iter_mut().find(|s| s.id == saved.id) {
            *slot = saved.clone();
        }
        state.toast_info(format!(
            "编码已切换为 {}",
            format_encoding_label(saved.encoding)
        ));
        shell_opt = Some(saved);
    }
    if let Some(err) = encoding_err {
        state.toast_error(err);
    }

    // Scoped workbench shortcuts.
    if ui.shortcut_pressed(Shortcut::command('f')) {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        st.search_open = !st.search_open;
        if st.search_open {
            st.search_focus_requested = true;
        }
    }
    if ui.shortcut_pressed(Shortcut::command('l')) {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        st.output.clear();
        st.last_exit_code = None;
        st.last_duration_ms = None;
        st.error = None;
    }
    if ui.shortcut_pressed(Shortcut::new('u').ctrl()) {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        st.command.clear();
        st.history_idx = None;
    }
    let search_is_open = state
        .workbench_store
        .get::<CmdExecState>(shell_id)
        .map(|s| s.search_open)
        .unwrap_or(false);
    if search_is_open && ui.key_pressed(Key::Escape) {
        state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id)
            .search_open = false;
    }

    let current_encoding = shell_opt
        .as_ref()
        .map(|s| s.encoding)
        .unwrap_or(TextEncoding::Utf8);

    // Default command template (cmd /c on Windows targets, sh -c otherwise).
    {
        let os_is_windows = matches!(
            &conn_state,
            TargetConnState::Online { info, .. }
                if info.os.to_ascii_lowercase().contains("windows")
        );
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        if !st.template_customized {
            let default_tpl = if os_is_windows {
                "cmd /c \"{command}\""
            } else {
                "sh -c \"{command}\""
            };
            if st.command_template != default_tpl {
                st.command_template = default_tpl.to_string();
            }
        }
    }

    // 1. Slim single-row utility bar.
    let mut switch_encoding_to: Option<TextEncoding> = None;
    let mut focus_input_after_hist = false;
    workbench_toolbar(ui, &palette, |ui| {
        let mut clear_clicked = false;
        let mut cancel_clicked = false;

        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<CmdExecState>(shell_id);
                let running = st.pending.is_some();
                let encoding_busy = st.pending_encoding.is_some();
                let last_exit_code = st.last_exit_code;
                let last_duration_ms = st.last_duration_ms;
                let copy_out = if st.output.is_empty() {
                    None
                } else {
                    Some(st.output.clone())
                };

                // Encoding switcher.
                let enc_label = format!("{} ▼", short_encoding_label(current_encoding));
                let enc_tip = format!(
                    "当前编码: {}（点击快速切换）",
                    format_encoding_label(current_encoding)
                );
                let enc_resp = ui
                    .button(enc_label)
                    .outline()
                    .small()
                    .disabled(shell_opt.is_none() || encoding_busy)
                    .tooltip(enc_tip)
                    .response();
                ui.popover(&enc_resp).children(|ui| {
                    ui.column().w_fill().gap(2).children(|ui| {
                        ui.text("输出字符编码")
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_muted);
                        for &enc in ENCODING_CHOICES {
                            let selected = enc == current_encoding;
                            if ui
                                .menu_item(format_encoding_label(enc))
                                .checked(selected)
                                .clicked()
                            {
                                if !selected {
                                    switch_encoding_to = Some(enc);
                                }
                                ui.close_popover();
                            }
                        }
                    });
                });

                // Quick commands.
                let quick_resp = ui
                    .button("常用命令 ▼")
                    .outline()
                    .small()
                    .disabled(running)
                    .tooltip("快速选择并执行常用探测命令")
                    .response();
                ui.popover(&quick_resp).children(|ui| {
                    ui.column().w(220.0).gap(2).children(|ui| {
                        for cmd in QUICK_COMMANDS {
                            if ui.menu_item(*cmd).clicked() {
                                st.command = (*cmd).to_string();
                                run_command = Some((*cmd).to_string());
                            }
                        }
                    });
                });

                // History dropdown.
                if !st.history.is_empty() {
                    let hist_resp = ui
                        .button(format!("历史 ({}) ▼", st.history.len()))
                        .outline()
                        .small()
                        .response();
                    let hist_clone = st.history.clone();
                    ui.popover(&hist_resp).children(|ui| {
                        ui.column().w(260.0).gap(2).children(|ui| {
                            for h in hist_clone.iter().rev() {
                                if ui.menu_item(h.as_str()).clicked() {
                                    st.command = h.clone();
                                    focus_input_after_hist = true;
                                }
                            }
                        });
                    });
                }

                // Command template popover.
                let tpl_resp = ui
                    .button("执行模板 ▼")
                    .outline()
                    .small()
                    .response();
                ui.popover(&tpl_resp).w(360.0).children(|ui| {
                    ui.column().w_fill().gap(4).children(|ui| {
                        ui.text("命令执行模板（{command} 为命令占位符）")
                            .text_sm()
                            .text_color(palette.text_muted);
                        if ui
                            .text_input(&mut st.command_template)
                            .mono()
                            .small()
                            .w_fill()
                            .changed()
                        {
                            st.template_customized = true;
                        }
                        components::hline(ui, &palette);
                        ui.text("常用 Shell 预设")
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_muted);
                        for (name, tpl) in TEMPLATE_PRESETS {
                            let active = st.command_template == *tpl;
                            if ui
                                .menu_item(format!("{name}  —  {tpl}"))
                                .checked(active)
                                .clicked()
                            {
                                st.command_template = (*tpl).to_string();
                                st.template_customized = true;
                                ui.close_popover();
                            }
                        }
                    });
                });

                ui.spacer();

                if let Some(c) = last_exit_code {
                    components::status_badge(
                        ui,
                        format!("exit {c}"),
                        if c == 0 {
                            BadgeTone::Success
                        } else {
                            BadgeTone::Warning
                        },
                    );
                }
                if let Some(ms) = last_duration_ms {
                    components::status_badge(ui, format!("{ms} ms"), BadgeTone::Neutral);
                }
                if running
                    && ui
                        .button("中断等待")
                        .outline()
                        .small()
                        .tooltip("放弃等待当前命令响应")
                        .clicked()
                {
                    cancel_clicked = true;
                }
                if ui
                    .button("复制输出")
                    .outline()
                    .small()
                    .disabled(copy_out.is_none())
                    .tooltip("复制控制台全部输出")
                    .clicked()
                {
                    if let Some(out) = copy_out {
                        ui.copy_text(out);
                        state.toast_info("输出已复制到剪贴板");
                    }
                }
                if ui
                    .button("清屏")
                    .outline()
                    .small()
                    .tooltip("清空控制台输出 (Ctrl+L)")
                    .clicked()
                {
                    clear_clicked = true;
                }
            });

        if clear_clicked {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            st.output.clear();
            st.last_exit_code = None;
            st.last_duration_ms = None;
            st.error = None;
        }
        if cancel_clicked {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            st.pending = None;
            st.started_at = None;
            st.active_command.clear();
        }
    });

    if let (Some(new_enc), Some(_shell)) = (switch_encoding_to, shell_opt.as_ref()) {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        st.pending_encoding = Some(backend.update_shell_encoding(shell_id, new_enc));
    }

    if refresh_requested {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        if st.pending.is_none() && !st.command.trim().is_empty() {
            run_command = Some(st.command.clone());
        }
    }

    let err_copy = state
        .workbench_store
        .get::<CmdExecState>(shell_id)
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
                .get_or_default::<CmdExecState>(shell_id)
                .error = None;
        }
        components::hline(ui, &palette);
    }

    // Collapsible Ctrl+F search strip.
    let search_open_now = state
        .workbench_store
        .get::<CmdExecState>(shell_id)
        .map(|s| s.search_open)
        .unwrap_or(false);
    if search_open_now {
        components::toolbar_strip(ui, &palette, |ui| {
            ui.row()
                .fill()
                .items_center()
                .px(10)
                .gap(6)
                .children(|ui| {
                    ui.text("检索")
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_muted);
                    let st = state
                        .workbench_store
                        .get_or_default::<CmdExecState>(shell_id);
                    let focus_req = st.search_focus_requested;
                    let search_resp = ui
                        .text_input(&mut st.search_query)
                        .mono()
                        .small()
                        .w(220.0)
                        .placeholder("检索并高亮控制台输出...")
                        .response();
                    if focus_req {
                        ui.focus(&search_resp);
                        st.search_focus_requested = false;
                    }
                    if !st.search_query.is_empty() {
                        let matches = count_ci_matches(&st.output, &st.search_query);
                        let (count_text, count_color) = if st.output.len() > SYNTAX_HIGHLIGHT_MAX_BYTES
                        {
                            (
                                format!("{matches} 处匹配（>64KB 仅计数）"),
                                palette.text_muted,
                            )
                        } else if matches > 0 {
                            (format!("{matches} 处匹配"), palette.accent_text)
                        } else {
                            ("0 处匹配".to_string(), palette.warning)
                        };
                        ui.text(count_text)
                            .text_sm()
                            .text_color(count_color);
                        if ui.button("清空").outline().small().clicked() {
                            st.search_query.clear();
                        }
                    } else {
                        ui.text("Esc 关闭")
                            .text_sm()
                            .text_color(palette.text_muted);
                    }
                    ui.spacer();
                    if ui
                        .button("关闭")
                        .outline()
                        .small()
                        .tooltip("关闭检索条 (Esc)")
                        .clicked()
                    {
                        st.search_open = false;
                    }
                });
        });
    }

    let prompt_label = match &conn_state {
        TargetConnState::Online { info, .. }
            if !info.user.trim().is_empty() && !info.hostname.trim().is_empty() =>
        {
            format!("{}@{} $", info.user.trim(), info.hostname.trim())
        }
        TargetConnState::Online { info, .. } if !info.user.trim().is_empty() => {
            format!("{} $", info.user.trim())
        }
        _ => "$".to_string(),
    };
    let (console_bg, console_fg) = if palette.mode.is_dark() {
        (palette.terminal_bg, palette.terminal_fg)
    } else {
        (palette.code_bg, palette.code_fg)
    };
    let prompt_color = if palette.mode.is_dark() {
        palette.success
    } else {
        palette.accent_text
    };
    let session_header = {
        let last_cwd = state
            .workbench_store
            .get::<CmdExecState>(shell_id)
            .and_then(|s| s.last_cwd.as_deref());
        let effective_cwd = last_cwd.or_else(|| shell_opt.as_ref().and_then(extract_shell_cwd));
        format_session_header(&conn_state, effective_cwd)
    };

    // 2. Console: session header + colorized output + docked inline prompt.
    let mut submit_from_console = false;
    let mut input_resp: Option<cpui::Response> = None;
    ui.column()
        .fill()
        .bg(console_bg)
        .px(12)
        .py(8)
        .gap(0)
        .children(|ui| {
            ui.text(session_header.as_str())
                .mono()
                .text_sm()
                .text_color(palette.text_muted)
                .truncate()
                .w_fill();
            ui.column().h(2).w_fill();
            components::hline(ui, &palette);
            ui.column().h(4).w_fill();

            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            let running = st.pending.is_some();
            let output_nonempty = !st.output.is_empty();
            let output_lines: Vec<String> = if output_nonempty {
                st.output.split('\n').map(str::to_string).collect()
            } else {
                Vec::new()
            };
            let active = st.active_command.clone();

            ui.scroll()
                .fill()
                .both_axes()
                .stick_to_end()
                .children(|ui| {
                    ui.column().w_fill().gap(0).children(|ui| {
                        for line in &output_lines {
                            let color = console_line_color(line, console_fg, &palette);
                            ui.text(line.as_str())
                                .mono()
                                .text_sm()
                                .text_color(color);
                        }
                        if running {
                            ui.row().items_center().gap(6).children(|ui| {
                                ui.spinner();
                                ui.text(format!("正在执行: {active} ..."))
                                    .mono()
                                    .text_sm()
                                    .text_color(palette.text_muted);
                            });
                        }

                        // Inline terminal prompt as the last line of the console document.
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text(prompt_label.as_str())
                                .mono()
                                .text_sm()
                                .text_color(prompt_color);
                            let resp = ui
                                .text_input(&mut st.command)
                                .mono()
                                .unframed()
                                .small()
                                .w_fill()
                                .tooltip("Enter 执行，↑/↓ 切换历史，Ctrl+U 清空当前行")
                                .response();
                            input_resp = Some(resp);
                            if resp.submitted() && !running {
                                submit_from_console = true;
                            } else if resp.focused() {
                                if ui.key_pressed(Key::Up) && !st.history.is_empty() {
                                    let next = match st.history_idx {
                                        None => st.history.len() - 1,
                                        Some(idx) => idx.saturating_sub(1),
                                    };
                                    st.history_idx = Some(next);
                                    st.command = st.history[next].clone();
                                } else if ui.key_pressed(Key::Down) {
                                    if let Some(idx) = st.history_idx {
                                        if idx + 1 < st.history.len() {
                                            st.history_idx = Some(idx + 1);
                                            st.command = st.history[idx + 1].clone();
                                        } else {
                                            st.history_idx = None;
                                            st.command.clear();
                                        }
                                    }
                                }
                            }
                        });
                    });
                });
        });

    if let Some(resp) = input_resp {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        if st.auto_focus && !st.search_open && !submit_from_console {
            ui.focus(&resp);
            st.auto_focus = false;
        }
        if focus_input_after_hist {
            ui.focus(&resp);
        }
    }

    if submit_from_console {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        run_command = Some(st.command.clone());
    }

    if let Some(raw_cmd) = run_command {
        let trimmed = raw_cmd.trim().to_string();
        if !trimmed.is_empty() {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            if trimmed.eq_ignore_ascii_case("cls") || trimmed.eq_ignore_ascii_case("clear") {
                st.output.clear();
                st.last_exit_code = None;
                st.last_duration_ms = None;
                st.error = None;
                st.command.clear();
                st.history_idx = None;
            } else {
                if st.history.last().map(String::as_str) != Some(trimmed.as_str()) {
                    st.history.push(trimmed.clone());
                    if st.history.len() > 100 {
                        st.history.remove(0);
                    }
                }
                st.history_idx = None;
                st.active_command = trimmed.clone();
                st.command.clear();
                st.started_at = Some(Instant::now());
                st.error = None;
                let effective = if st.command_template.contains("{command}") {
                    st.command_template.replace("{command}", &trimmed)
                } else {
                    trimmed.clone()
                };
                st.pending = Some(backend.exec_cmd(shell_id, effective));
            }
        } else {
            state.toast_warning("请输入要执行的命令");
        }
    }
}

#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn seed_output_for_test(state: &mut DesktopAppState, shell_id: &str, output: &str) {
    let st = state
        .workbench_store
        .get_or_default::<CmdExecState>(shell_id);
    st.output = output.to_string();
    st.last_exit_code = Some(0);
    st.last_duration_ms = Some(67);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BasicInfo;

    #[test]
    fn session_header_omits_empty_parts_and_never_emits_bare_at_sign() {
        let full = TargetConnState::Online {
            info: BasicInfo {
                os: "Linux".into(),
                user: "root".into(),
                arch: "x86_64".into(),
                hostname: "prod-web".into(),
            },
            latency_ms: Some(18),
            checked_at_ms: 0,
        };
        assert_eq!(
            format_session_header(&full, Some("/var/www/html")),
            "# root@prod-web · Linux x86_64 · /var/www/html"
        );

        let user_only = TargetConnState::Online {
            info: BasicInfo {
                os: "Linux x86_64".into(),
                user: "www-data".into(),
                arch: "x86_64".into(),
                hostname: String::new(),
            },
            latency_ms: None,
            checked_at_ms: 0,
        };
        assert_eq!(
            format_session_header(&user_only, None),
            "# www-data · Linux x86_64"
        );

        let empty_online = TargetConnState::Online {
            info: BasicInfo {
                os: String::new(),
                user: String::new(),
                arch: String::new(),
                hostname: String::new(),
            },
            latency_ms: None,
            checked_at_ms: 0,
        };
        let hdr = format_session_header(&empty_online, None);
        assert!(!hdr.contains('@'));
        assert!(format_session_header(&TargetConnState::Unknown, None).contains("目标尚未检测"));
        assert!(format_session_header(
            &TargetConnState::Offline {
                error: "timeout".to_string(),
                checked_at_ms: 0,
            },
            None,
        )
        .contains("目标当前离线"));
    }

    #[test]
    fn ci_match_count_handles_ascii_and_chinese() {
        let sample = "> whoami  [exit 0 · 42 ms]\nroot\r\n中文输出 WHOAMI\n";
        assert_eq!(count_ci_matches(sample, "whoami"), 2);
        assert_eq!(count_ci_matches(sample, "中文输出"), 1);
        assert_eq!(count_ci_matches(sample, "not-here"), 0);
    }
}
