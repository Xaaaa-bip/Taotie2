//! CmdExecTab: Slim single-row command bar + full-bleed console output
//! + docked prompt input with zero badge/button collision.

use std::time::Instant;

use egui::text::LayoutJob;
use egui::{Color32, FontId, Frame, Key, Margin, RichText, Stroke, TextFormat, Ui, Vec2};

use crate::backend::{CmdExecResult, PendingResult, PublicShellProfile, TextEncoding};
use crate::ui::components::{
    copy_to_clipboard, error_banner, hline, secondary_button, status_badge, toolbar_strip,
    BadgeTone, SYNTAX_HIGHLIGHT_MAX_BYTES,
};
use crate::ui::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::theme::{metrics, semibold_font_for, Palette};
use crate::ui::workbench::common::{
    format_encoding_label, set_text_edit_cursor_end, take_tab_refresh, workbench_toolbar,
};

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

fn cmd_toolbar_dropdown_button(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    mono_label: bool,
    hover_tip: &str,
    add_contents: impl FnOnce(&mut Ui),
) {
    let enabled = ui.is_enabled();
    let label_fg = if enabled {
        palette.text_primary
    } else {
        palette.text_disabled
    };
    let caret_fg = if enabled {
        palette.text_muted
    } else {
        palette.text_disabled
    };
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = palette.bg_elevated;
        w.inactive.bg_fill = palette.bg_elevated;
        w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        w.hovered.weak_bg_fill = palette.bg_hover;
        w.hovered.bg_fill = palette.bg_hover;
        w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border_strong);
        w.open.weak_bg_fill = palette.bg_selected;
        w.open.bg_fill = palette.bg_selected;
        w.open.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        ui.spacing_mut().button_padding = Vec2::new(8.0, 3.0);

        let mut job = LayoutJob::default();
        job.append(
            label,
            0.0,
            TextFormat {
                font_id: if mono_label {
                    FontId::monospace(metrics::FONT_SM)
                } else {
                    FontId::proportional(metrics::FONT_SM)
                },
                color: label_fg,
                valign: egui::Align::Center,
                ..Default::default()
            },
        );
        job.append(
            "▼",
            4.0,
            TextFormat {
                font_id: FontId::proportional(metrics::FONT_XS),
                color: caret_fg,
                valign: egui::Align::Center,
                ..Default::default()
            },
        );

        let resp = ui.menu_button(job, add_contents).response;
        if !hover_tip.is_empty() {
            resp.on_hover_text(hover_tip);
        }
    });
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
                // ASCII bytes never occur inside multi-byte UTF-8 sequences,
                // guaranteeing valid UTF-8 char boundaries on both ends.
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

fn classify_line_fg_spans(
    raw_line: &str,
    console_fg: Color32,
    palette: &Palette,
) -> Vec<(usize, usize, Color32)> {
    if raw_line.is_empty() {
        return Vec::new();
    }
    let content_len = if raw_line.ends_with("\r\n") {
        raw_line.len() - 2
    } else if raw_line.ends_with('\n') {
        raw_line.len() - 1
    } else {
        raw_line.len()
    };
    let content = &raw_line[..content_len];

    if content.starts_with("> ") && content.ends_with(']') {
        if let Some(meta_start) = content.rfind("  [exit ") {
            let bracket_pos = meta_start + 2;
            let exit_token_start = bracket_pos + 1;
            let inside_end = content_len - 1;
            let exit_token_end = content[exit_token_start..inside_end]
                .find(" · ")
                .map(|rel| exit_token_start + rel)
                .unwrap_or(inside_end);
            let exit_code = content
                .get(exit_token_start + 5..exit_token_end)
                .and_then(|s| s.trim().parse::<i32>().ok());
            let exit_color = match exit_code {
                Some(0) => palette.success,
                Some(c) if !(0..126).contains(&c) => palette.danger,
                Some(_) => palette.warning,
                None => palette.text_muted,
            };
            return vec![
                (0, meta_start, palette.accent_text),
                (meta_start, exit_token_start, palette.text_muted),
                (exit_token_start, exit_token_end, exit_color),
                (exit_token_end, raw_line.len(), palette.text_muted),
            ];
        }
    }

    if let Some(rest) = content.strip_prefix("(退出码: ") {
        if content.ends_with(')') {
            let exit_code = rest
                .split(',')
                .next()
                .and_then(|s| s.trim().parse::<i32>().ok());
            let color = match exit_code {
                Some(0) => palette.text_muted,
                Some(c) if !(0..126).contains(&c) => palette.danger,
                Some(_) => palette.warning,
                None => palette.text_muted,
            };
            return vec![(0, raw_line.len(), color)];
        }
    }

    vec![(0, raw_line.len(), console_fg)]
}

fn append_line_with_highlights(
    job: &mut LayoutJob,
    raw_line: &str,
    font: &FontId,
    console_fg: Color32,
    palette: &Palette,
    search_query: &str,
) {
    if raw_line.is_empty() {
        return;
    }
    let fg_spans = classify_line_fg_spans(raw_line, console_fg, palette);
    let matches = if search_query.is_empty() {
        Vec::new()
    } else {
        find_ci_ranges(raw_line, search_query)
    };
    if matches.is_empty() {
        for (start, end, color) in fg_spans {
            if start < end {
                job.append(
                    &raw_line[start..end],
                    0.0,
                    TextFormat {
                        font_id: font.clone(),
                        color,
                        ..Default::default()
                    },
                );
            }
        }
        return;
    }

    let mut pos = 0usize;
    let mut fg_idx = 0usize;
    let mut m_idx = 0usize;
    while pos < raw_line.len() {
        while fg_idx < fg_spans.len() && fg_spans[fg_idx].1 <= pos {
            fg_idx += 1;
        }
        while m_idx < matches.len() && matches[m_idx].1 <= pos {
            m_idx += 1;
        }
        let (fg_end, fg_color) = if fg_idx < fg_spans.len() {
            (fg_spans[fg_idx].1, fg_spans[fg_idx].2)
        } else {
            (raw_line.len(), console_fg)
        };
        let (next_m_boundary, in_match) = if m_idx < matches.len() {
            let (ms, me) = matches[m_idx];
            if pos < ms {
                (ms, false)
            } else {
                (me, true)
            }
        } else {
            (raw_line.len(), false)
        };
        let next = fg_end.min(next_m_boundary).min(raw_line.len());
        let format = if in_match {
            TextFormat {
                font_id: font.clone(),
                color: console_fg,
                background: palette.warning_soft,
                ..Default::default()
            }
        } else {
            TextFormat {
                font_id: font.clone(),
                color: fg_color,
                ..Default::default()
            }
        };
        job.append(&raw_line[pos..next], 0.0, format);
        pos = next;
    }
}

/// Strictly byte-preserving monospace `LayoutJob` for command output.
/// Falls back to plain single-section monospace above 64KB (`SYNTAX_HIGHLIGHT_MAX_BYTES`).
fn build_cmd_output_layout_job(
    text: &str,
    font: FontId,
    console_fg: Color32,
    palette: &Palette,
    search_query: &str,
    wrap_width: f32,
) -> LayoutJob {
    if text.len() > SYNTAX_HIGHLIGHT_MAX_BYTES {
        let mut job = LayoutJob::simple(text.to_owned(), font, console_fg, wrap_width);
        job.wrap.max_width = wrap_width;
        return job;
    }
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    for raw_line in text.split_inclusive('\n') {
        append_line_with_highlights(&mut job, raw_line, &font, console_fg, palette, search_query);
    }
    job
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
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

    let input_id = egui::Id::new(("cmd_exec_input", shell_id));
    let out_id = egui::Id::new(("cmd_exec_out", shell_id));
    let search_id = egui::Id::new(("cmd_exec_search", shell_id));
    let popup_open = ui.memory(|m| m.any_popup_open());

    // Scoped workbench shortcuts (Ctrl+F search, Ctrl+L clear, Ctrl+U clear line, Esc close search)
    if !popup_open {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::F)) {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            st.search_open = !st.search_open;
            if st.search_open {
                st.search_focus_requested = true;
            } else if ui.memory(|m| m.has_focus(search_id)) {
                ui.ctx().memory_mut(|m| m.request_focus(input_id));
            }
        }
        let search_is_open = state
            .workbench_store
            .get::<CmdExecState>(shell_id)
            .map(|s| s.search_open)
            .unwrap_or(false);
        if search_is_open && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            st.search_open = false;
            ui.ctx().memory_mut(|m| m.request_focus(input_id));
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::L)) {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            st.output.clear();
            st.last_exit_code = None;
            st.last_duration_ms = None;
            st.error = None;
        }
        if ui.memory(|m| m.has_focus(input_id))
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::U))
        {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            st.command.clear();
            st.history_idx = None;
            set_text_edit_cursor_end(ui.ctx(), input_id, "");
        }
    }

    let current_encoding = shell_opt
        .as_ref()
        .map(|s| s.encoding)
        .unwrap_or(TextEncoding::Utf8);

    // Default command template (cmd /c on Windows targets, sh -c otherwise)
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

    // 1. Slim Single-Row Utility Bar (strict right_to_left status + actions -> zero collision)
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let mut switch_encoding_to: Option<TextEncoding> = None;
    workbench_toolbar(ui, &palette, |ui| {
        let mut focus_input_after_hist = false;
        let mut clear_clicked = false;
        let mut cancel_clicked = false;

        let (running_now, encoding_busy, last_exit_code, last_duration_ms, copy_out) = {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            (
                st.pending.is_some(),
                st.pending_encoding.is_some(),
                st.last_exit_code,
                st.last_duration_ms,
                if st.output.is_empty() {
                    None
                } else {
                    Some(st.output.clone())
                },
            )
        };

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            let running = st.pending.is_some();

            // Unified toolbar dropdown buttons (UTF-8 / 常用命令 / 执行模板)
            let enc_label = short_encoding_label(current_encoding);
            let enc_tip = format!(
                "当前编码: {}（点击快速切换）",
                format_encoding_label(current_encoding)
            );
            ui.add_enabled_ui(shell_opt.is_some() && !encoding_busy, |ui| {
                cmd_toolbar_dropdown_button(ui, &palette, enc_label, true, &enc_tip, |ui| {
                    ui.label(
                        RichText::new("输出字符编码")
                            .font(semibold_font_for(ui, metrics::FONT_XS))
                            .color(palette.text_muted),
                    );
                    for &enc in ENCODING_CHOICES {
                        let selected = enc == current_encoding;
                        if ui
                            .selectable_label(
                                selected,
                                RichText::new(format_encoding_label(enc))
                                    .font(FontId::monospace(metrics::FONT_SM))
                                    .color(if selected {
                                        palette.accent_text
                                    } else {
                                        palette.text_primary
                                    }),
                            )
                            .clicked()
                        {
                            if !selected {
                                switch_encoding_to = Some(enc);
                            }
                            ui.close_menu();
                        }
                    }
                });
            });

            ui.add_enabled_ui(!running, |ui| {
                cmd_toolbar_dropdown_button(
                    ui,
                    &palette,
                    "常用命令",
                    false,
                    "快速选择并执行常用探测命令",
                    |ui| {
                        for cmd in QUICK_COMMANDS {
                            if ui
                                .button(
                                    RichText::new(*cmd)
                                        .font(FontId::monospace(metrics::FONT_SM))
                                        .color(palette.text_primary),
                                )
                                .clicked()
                            {
                                st.command = (*cmd).to_string();
                                run_command = Some((*cmd).to_string());
                                ui.close_menu();
                            }
                        }
                    },
                );
            });

            if !st.history.is_empty() {
                egui::ComboBox::from_id_salt(("cmd_hist", shell_id))
                    .selected_text(format!("历史 ({})", st.history.len()))
                    .width(108.0)
                    .show_ui(ui, |ui| {
                        let hist_clone = st.history.clone();
                        for h in hist_clone.iter().rev() {
                            if ui.selectable_label(false, h).clicked() {
                                st.command = h.clone();
                                focus_input_after_hist = true;
                            }
                        }
                    });
            }

            if focus_input_after_hist {
                ui.ctx().memory_mut(|m| m.request_focus(input_id));
                set_text_edit_cursor_end(ui.ctx(), input_id, &st.command);
            }
            cmd_toolbar_dropdown_button(ui, &palette, "执行模板", false, "", |ui| {
                ui.set_min_width(360.0);
                ui.label(
                    RichText::new("命令执行模板（{command} 为命令占位符）")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut st.command_template)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(344.0),
                    )
                    .changed()
                {
                    st.template_customized = true;
                }
                ui.add_space(4.0);
                hline(ui, &palette);
                ui.add_space(4.0);
                ui.label(
                    RichText::new("常用 Shell 预设")
                        .font(semibold_font_for(ui, metrics::FONT_XS))
                        .color(palette.text_muted),
                );
                for (name, tpl) in TEMPLATE_PRESETS {
                    let active = st.command_template == *tpl;
                    let resp = ui.selectable_label(
                        active,
                        RichText::new(format!("{name}  —  {tpl}"))
                            .font(FontId::monospace(metrics::FONT_SM))
                            .color(if active {
                                palette.accent_text
                            } else {
                                palette.text_primary
                            }),
                    );
                    if resp.clicked() {
                        st.command_template = (*tpl).to_string();
                        st.template_customized = true;
                        ui.close_menu();
                    }
                }
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                if secondary_button(ui, &palette, "清屏")
                    .on_hover_text("清空控制台输出 (Ctrl+L)")
                    .clicked()
                {
                    clear_clicked = true;
                }
                let has_out = copy_out.is_some();
                if ui
                    .add_enabled_ui(has_out, |ui| secondary_button(ui, &palette, "复制输出"))
                    .inner
                    .on_hover_text("复制控制台全部输出")
                    .clicked()
                {
                    if let Some(out) = copy_out {
                        copy_to_clipboard(ui.ctx(), &out);
                        state.toast_info("输出已复制到剪贴板");
                    }
                }
                if running_now
                    && secondary_button(ui, &palette, "中断等待")
                        .on_hover_text("放弃等待当前命令响应")
                        .clicked()
                {
                    cancel_clicked = true;
                }
                if let Some(ms) = last_duration_ms {
                    status_badge(ui, &palette, &format!("{ms} ms"), BadgeTone::Neutral);
                }
                if let Some(c) = last_exit_code {
                    status_badge(
                        ui,
                        &palette,
                        &format!("exit {c}"),
                        if c == 0 {
                            BadgeTone::Success
                        } else {
                            BadgeTone::Warning
                        },
                    );
                }
            });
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
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    // Collapsible Ctrl+F search strip (default collapsed = 0px)
    let search_open_now = state
        .workbench_store
        .get::<CmdExecState>(shell_id)
        .map(|s| s.search_open)
        .unwrap_or(false);
    if search_open_now {
        toolbar_strip(ui, &palette, metrics::SUB_BAR_H, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                ui.label(
                    RichText::new("检索")
                        .font(semibold_font_for(ui, metrics::FONT_SM))
                        .color(palette.text_muted),
                );
                let st = state
                    .workbench_store
                    .get_or_default::<CmdExecState>(shell_id);
                let search_resp = ui.add(
                    egui::TextEdit::singleline(&mut st.search_query)
                        .id(search_id)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(220.0)
                        .hint_text("检索并高亮控制台输出..."),
                );
                if st.search_focus_requested {
                    search_resp.request_focus();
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
                    ui.label(
                        RichText::new(count_text)
                            .size(metrics::FONT_SM)
                            .color(count_color),
                    );
                    if secondary_button(ui, &palette, "清空").clicked() {
                        st.search_query.clear();
                        search_resp.request_focus();
                    }
                } else {
                    ui.label(
                        RichText::new("Esc 关闭")
                            .size(metrics::FONT_XS)
                            .color(palette.text_muted),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, &palette, "关闭")
                        .on_hover_text("关闭检索条 (Esc)")
                        .clicked()
                    {
                        st.search_open = false;
                        ui.ctx().memory_mut(|m| m.request_focus(input_id));
                    }
                });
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

    // 2. Console: sleek single-line session header + colorized output + docked inline prompt
    let mut submit_from_console = false;
    let mut focus_input_from_click = false;
    egui::CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(console_bg)
                .inner_margin(Margin::symmetric(12, 8)),
        )
        .show_inside(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;

            // Sleek 22px low-saturation single-line session header strip
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 22.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&session_header)
                                .font(FontId::monospace(metrics::FONT_SM))
                                .color(palette.text_muted),
                        )
                        .truncate(),
                    );
                },
            );
            ui.add_space(2.0);
            hline(ui, &palette);
            ui.add_space(4.0);

            let mono_font = ui
                .style()
                .text_styles
                .get(&egui::TextStyle::Monospace)
                .cloned()
                .unwrap_or_else(|| FontId::monospace(metrics::FONT_SM));
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            let running = st.pending.is_some();
            let active_search_query = if st.search_open {
                st.search_query.clone()
            } else {
                String::new()
            };
            let body_h = ui.available_height().max(120.0);

            egui::ScrollArea::both()
                .id_salt(("cmd_exec_out_scroll", shell_id))
                .max_height(body_h)
                .min_scrolled_height(body_h)
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if !st.output.is_empty() {
                        let line_count = st.output.lines().count().max(1);
                        let max_rows = ((body_h / 16.0).floor() as usize).max(8);
                        let rows = line_count.min(max_rows);
                        let mut ro = st.output.as_str();
                        let font_for_layout = mono_font.clone();
                        let query_for_layout = active_search_query.as_str();
                        let mut layouter = |ui: &egui::Ui, string: &str, wrap_width: f32| {
                            let job = build_cmd_output_layout_job(
                                string,
                                font_for_layout.clone(),
                                console_fg,
                                &palette,
                                query_for_layout,
                                wrap_width,
                            );
                            ui.fonts(|f| f.layout_job(job))
                        };
                        let out_resp = ui.add(
                            egui::TextEdit::multiline(&mut ro)
                                .id(out_id)
                                .font(egui::TextStyle::Monospace)
                                .text_color(console_fg)
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(rows)
                                .layouter(&mut layouter),
                        );
                        // Review #3: never hijack focus while drag-selecting, double/triple-clicking,
                        // holding Shift, or when a non-empty text selection exists in output.
                        let out_has_selection = egui::TextEdit::load_state(ui.ctx(), out_id)
                            .and_then(|s| s.cursor.char_range())
                            .map(|r| r.primary.index != r.secondary.index)
                            .unwrap_or(false);
                        if out_resp.clicked()
                            && !out_resp.double_clicked()
                            && !out_resp.triple_clicked()
                            && !out_resp.dragged()
                            && !out_resp.drag_stopped()
                            && !out_has_selection
                            && !ui.input(|i| i.modifiers.shift)
                        {
                            focus_input_from_click = true;
                        }
                    }
                    if running {
                        let active = st.active_command.clone();
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            ui.spinner();
                            ui.label(
                                RichText::new(format!("正在执行: {active} ..."))
                                    .font(FontId::monospace(metrics::FONT_SM))
                                    .color(palette.text_muted),
                            );
                        });
                    }

                    // Inline terminal prompt as the last line of the console document.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        let prompt_resp = ui.label(
                            RichText::new(&prompt_label)
                                .font(FontId::monospace(metrics::FONT_SM))
                                .color(prompt_color),
                        );
                        let edit_w =
                            (ui.available_width() - prompt_resp.rect.width() - 10.0).max(120.0);
                        let edit = ui
                            .add(
                                egui::TextEdit::singleline(&mut st.command)
                                    .id(input_id)
                                    .font(egui::TextStyle::Monospace)
                                    .text_color(console_fg)
                                    .frame(false)
                                    .desired_width(edit_w)
                                    .hint_text(""),
                            )
                            .on_hover_text("Enter 执行，↑/↓ 切换历史，Ctrl+U 清空当前行");

                        if st.auto_focus && !st.search_open && !ui.ctx().wants_keyboard_input() {
                            edit.request_focus();
                            st.auto_focus = false;
                        }

                        let enter_pressed = (edit.lost_focus() || edit.has_focus())
                            && ui.input(|i| i.key_pressed(Key::Enter));
                        if enter_pressed && !running {
                            submit_from_console = true;
                            edit.request_focus();
                        } else if edit.has_focus() {
                            if ui.input(|i| i.key_pressed(Key::ArrowUp)) && !st.history.is_empty() {
                                let next = match st.history_idx {
                                    None => st.history.len() - 1,
                                    Some(idx) => idx.saturating_sub(1),
                                };
                                st.history_idx = Some(next);
                                st.command = st.history[next].clone();
                                set_text_edit_cursor_end(ui.ctx(), edit.id, &st.command);
                            } else if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                                if let Some(idx) = st.history_idx {
                                    if idx + 1 < st.history.len() {
                                        st.history_idx = Some(idx + 1);
                                        st.command = st.history[idx + 1].clone();
                                        set_text_edit_cursor_end(ui.ctx(), edit.id, &st.command);
                                    } else {
                                        st.history_idx = None;
                                        st.command.clear();
                                    }
                                }
                            }
                        }
                    });

                    // Click empty canvas space below output/prompt to focus command input cleanly.
                    let remain_h = (ui.available_height() - 4.0).max(0.0);
                    if remain_h > 4.0 {
                        let (_, empty_resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width().max(1.0), remain_h),
                            egui::Sense::click(),
                        );
                        if empty_resp.clicked() {
                            focus_input_from_click = true;
                        }
                    }
                });
            if focus_input_from_click {
                ui.ctx().memory_mut(|m| m.request_focus(input_id));
            }
            if submit_from_console {
                let st = state
                    .workbench_store
                    .get_or_default::<CmdExecState>(shell_id);
                run_command = Some(st.command.clone());
            }
        });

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
    use crate::ui::theme::{palette, ThemeMode};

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
    fn layouter_preserves_exact_bytes_colors_echoes_and_highlights_search() {
        let pal = palette(ThemeMode::Dark);
        let sample = "> whoami  [exit 0 · 42 ms]\nroot\r\n> badcmd  [exit 127 · 5 ms]\n(退出码: 127, 无标准输出)\n中文输出 WHOAMI\n";
        let job = build_cmd_output_layout_job(
            sample,
            FontId::monospace(metrics::FONT_SM),
            pal.terminal_fg,
            &pal,
            "whoami",
            600.0,
        );
        assert_eq!(job.text, sample);
        assert!(job.sections.iter().any(|s| s.format.color == pal.success));
        assert!(job.sections.iter().any(|s| s.format.color == pal.danger));
        assert!(job
            .sections
            .iter()
            .any(|s| s.format.background == pal.warning_soft));
        assert_eq!(count_ci_matches(sample, "whoami"), 2);
        assert_eq!(count_ci_matches(sample, "中文输出"), 1);

        let huge = "x".repeat(SYNTAX_HIGHLIGHT_MAX_BYTES + 128);
        let huge_job = build_cmd_output_layout_job(
            &huge,
            FontId::monospace(metrics::FONT_SM),
            pal.terminal_fg,
            &pal,
            "x",
            600.0,
        );
        assert_eq!(huge_job.text, huge);
        assert_eq!(huge_job.sections.len(), 1);
    }
}
