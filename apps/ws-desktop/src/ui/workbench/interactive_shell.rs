//! InteractiveShellTab: Slim multi-session terminal header + full-bleed terminal canvas
//! with an inline prompt at the end of the terminal output (same pattern as CmdExec).

use std::time::{Duration, Instant};

use egui::{CornerRadius, Frame, Key, Margin, RichText, Ui, Vec2};
use serde::{Deserialize, Serialize};

use crate::backend::{PendingResult, TerminalPollResult, TerminalSessionInfo};
use crate::ui::components::{
    copy_to_clipboard, error_banner, hline, primary_button, secondary_button, status_badge,
    BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::workbench::common::{take_tab_refresh, workbench_toolbar};

const TERMINAL_PREFS_KEY: &str = "terminal.preferences";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalPrefs {
    font_size: f32,
    scrollback: usize,
    encoding: String,
    echo_local: bool,
    reconnect_delay_ms: u64,
}

impl Default for TerminalPrefs {
    fn default() -> Self {
        Self {
            font_size: 13.0,
            scrollback: 2000,
            encoding: "utf-8".to_string(),
            echo_local: true,
            reconnect_delay_ms: 3000,
        }
    }
}

struct InteractiveShellState {
    initialized: bool,
    program: String,
    workdir: String,
    cols: u16,
    rows: u16,
    sessions: Vec<TerminalSessionInfo>,
    active_terminal_id: Option<String>,
    cwd: String,
    prompt: String,
    running: bool,
    last_exit_code: Option<i64>,
    auto_scroll: bool,
    output_lines: Vec<String>,
    command_input: String,
    history: Vec<String>,
    history_idx: Option<usize>,
    show_settings: bool,
    prefs: TerminalPrefs,
    error: Option<String>,
    pending_initial_cmd: Option<String>,
    auto_focus_cmd: bool,
    last_poll_at: Instant,
    create_started_at: Option<Instant>,
    input_started_at: Option<Instant>,
    interrupt_started_at: Option<Instant>,
    pending_create: Option<PendingResult<TerminalSessionInfo>>,
    pending_list: Option<PendingResult<Vec<TerminalSessionInfo>>>,
    pending_input: Option<PendingResult<TerminalPollResult>>,
    pending_poll: Option<PendingResult<TerminalPollResult>>,
    pending_interrupt: Option<PendingResult<()>>,
    pending_close: Option<PendingResult<()>>,
    pending_resize: Option<PendingResult<()>>,
    pending_history: Option<PendingResult<Vec<String>>>,
    pending_load_prefs: Option<PendingResult<Option<String>>>,
    pending_save_prefs: Option<PendingResult<()>>,
}

impl Default for InteractiveShellState {
    fn default() -> Self {
        Self {
            initialized: false,
            program: String::new(),
            workdir: String::new(),
            cols: 100,
            rows: 28,
            sessions: Vec::new(),
            active_terminal_id: None,
            cwd: String::new(),
            prompt: "$".to_string(),
            running: false,
            last_exit_code: None,
            auto_scroll: true,
            output_lines: Vec::new(),
            command_input: String::new(),
            history: Vec::new(),
            history_idx: None,
            show_settings: false,
            prefs: TerminalPrefs::default(),
            error: None,
            pending_initial_cmd: None,
            auto_focus_cmd: true,
            last_poll_at: Instant::now(),
            create_started_at: None,
            input_started_at: None,
            interrupt_started_at: None,
            pending_create: None,
            pending_list: None,
            pending_input: None,
            pending_poll: None,
            pending_interrupt: None,
            pending_close: None,
            pending_resize: None,
            pending_history: None,
            pending_load_prefs: None,
            pending_save_prefs: None,
        }
    }
}

impl InteractiveShellState {
    fn append_output(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        for line in text.replace("\r\n", "\n").split('\n') {
            if line.is_empty()
                && self
                    .output_lines
                    .last()
                    .map(String::is_empty)
                    .unwrap_or(false)
            {
                continue;
            }
            self.output_lines.push(line.to_string());
        }
        let max_lines = self.prefs.scrollback.clamp(200, 20_000);
        if self.output_lines.len() > max_lines {
            let drain = self.output_lines.len() - max_lines;
            self.output_lines.drain(0..drain);
        }
    }

    fn apply_poll(&mut self, res: TerminalPollResult) {
        self.append_output(&res.output);
        if !res.prompt.is_empty() {
            self.prompt = res.prompt;
        }
        self.running = res.running && !res.closed;
        if let Some(code) = res.exit_code {
            self.last_exit_code = Some(code);
        }
        if res.closed {
            self.append_output(&format!(
                "[会话已关闭{}]",
                res.exit_code
                    .map(|c| format!(" (退出码: {c})"))
                    .unwrap_or_default()
            ));
        }
    }
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::InteractiveShell);

    let mut do_create = false;
    let mut do_list = force_refresh;
    let mut do_send_cmd: Option<String> = None;
    let mut do_interrupt = false;
    let mut do_close = false;
    let mut do_resize = false;
    let mut do_save_prefs = false;
    let mut do_load_history: Option<String> = None;

    {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            st.pending_load_prefs = Some(backend.get_setting(TERMINAL_PREFS_KEY));
            do_list = true;
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;
    {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);

        if let Some(Ok(Some(raw))) = PendingResult::poll_slot(&mut st.pending_load_prefs) {
            if let Ok(parsed) = serde_json::from_str::<TerminalPrefs>(&raw) {
                st.prefs = parsed;
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_save_prefs) {
            match res {
                Ok(()) => toast_ok = Some("终端设置已保存".to_string()),
                Err(e) => toast_err = Some(format!("保存终端设置失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_list) {
            match res {
                Ok(list) => {
                    st.sessions = list;
                    if st.active_terminal_id.is_none() {
                        if let Some(first) = st.sessions.first().cloned() {
                            st.active_terminal_id = Some(first.terminal_id.clone());
                            st.cwd = first.cwd;
                            st.prompt = if first.prompt.is_empty() {
                                "$".into()
                            } else {
                                first.prompt
                            };
                            st.running = first.running;
                            if !first.initial_output.is_empty() {
                                st.append_output(&first.initial_output);
                            }
                            do_load_history = Some(first.terminal_id);
                        }
                    }
                }
                Err(e) => st.error = Some(format!("获取终端会话列表失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_create) {
            let ms = st
                .create_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(info) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.active_terminal_id = Some(info.terminal_id.clone());
                    st.cwd = info.cwd.clone();
                    st.prompt = if info.prompt.is_empty() {
                        "$".into()
                    } else {
                        info.prompt.clone()
                    };
                    st.running = info.running;
                    st.last_exit_code = None;
                    st.auto_focus_cmd = true;
                    st.append_output(&format!(
                        "[已启动会话 {} | 目录: {}]",
                        info.terminal_id,
                        if info.cwd.is_empty() { "-" } else { &info.cwd }
                    ));
                    if !info.initial_output.is_empty() {
                        st.append_output(&info.initial_output);
                    }
                    if let Some(queued) = st.pending_initial_cmd.take() {
                        if st.prefs.echo_local {
                            let p = st.prompt.clone();
                            st.append_output(&format!("{p} {queued}"));
                        }
                        if st.history.last().map(String::as_str) != Some(queued.as_str()) {
                            st.history.push(queued.clone());
                        }
                        st.history_idx = None;
                        st.input_started_at = Some(Instant::now());
                        st.pending_input = Some(
                            backend.terminal_input(info.terminal_id.clone(), format!("{queued}\n")),
                        );
                    }
                    do_list = true;
                    do_load_history = Some(info.terminal_id);
                }
                Err(e) => {
                    st.pending_initial_cmd = None;
                    let msg = format!("创建交互终端失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_input) {
            let ms = st
                .input_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(poll) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.apply_poll(poll);
                    st.last_poll_at = Instant::now();
                }
                Err(e) => {
                    let msg = format!("发送终端输入失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_poll) {
            match res {
                Ok(poll) => {
                    if !poll.output.is_empty() {
                        mark_online = true;
                    }
                    st.apply_poll(poll);
                }
                Err(e) => {
                    st.error = Some(format!("轮询终端输出失败: {e}"));
                    st.running = false;
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_interrupt) {
            let ms = st
                .interrupt_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(()) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.append_output("^C");
                    toast_ok = Some("已发送中断信号".to_string());
                }
                Err(e) => toast_err = Some(format!("发送中断失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_close) {
            match res {
                Ok(()) => {
                    st.running = false;
                    st.active_terminal_id = None;
                    st.append_output("[终端已断开]");
                    do_list = true;
                    toast_ok = Some("终端会话已关闭".to_string());
                }
                Err(e) => toast_err = Some(format!("关闭终端失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_resize) {
            if let Err(e) = res {
                toast_err = Some(format!("调整尺寸失败: {e}"));
            } else {
                toast_ok = Some("已调整终端窗口尺寸".to_string());
            }
        }
        if let Some(Ok(hist)) = PendingResult::poll_slot(&mut st.pending_history) {
            for h in hist {
                if !st.history.contains(&h) {
                    st.history.push(h);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let conn_state = state
        .shell_states
        .get(shell_id)
        .cloned()
        .unwrap_or_default();
    let is_offline = matches!(conn_state, TargetConnState::Offline { .. });
    let mut cancel_creating = false;

    let term_cmd_id = egui::Id::new(("term_cmd_input", shell_id));
    let term_out_id = egui::Id::new(("term_out_edit", shell_id));

    // 1. Slim Multi-Session Terminal Header Bar
    let mut copied_all = false;
    let mut close_session_id: Option<String> = None;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        let creating = st.pending_create.is_some();
        let has_active = st.active_terminal_id.is_some();
        let has_output = !st.output_lines.is_empty();

        ui.horizontal(|ui| {
            let sessions_clone = st.sessions.clone();
            if sessions_clone.is_empty() {
                status_badge(ui, &palette, "未连接", BadgeTone::Neutral);
            } else {
                for (idx, sess) in sessions_clone.iter().enumerate() {
                    let is_sel =
                        st.active_terminal_id.as_deref() == Some(sess.terminal_id.as_str());
                    let tab_bg = if is_sel {
                        palette.bg_selected
                    } else {
                        palette.bg_elevated
                    };
                    Frame::NONE
                        .fill(tab_bg)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                            let label = format!("会话 {}", idx + 1);
                            let resp = ui
                                .selectable_label(
                                    is_sel,
                                    RichText::new(label).size(12.0).color(if is_sel {
                                        palette.text_primary
                                    } else {
                                        palette.text_muted
                                    }),
                                )
                                .on_hover_text(&sess.terminal_id);
                            if resp.clicked() {
                                st.active_terminal_id = Some(sess.terminal_id.clone());
                                st.cwd = sess.cwd.clone();
                                st.prompt = if sess.prompt.is_empty() {
                                    "$".into()
                                } else {
                                    sess.prompt.clone()
                                };
                                st.running = sess.running;
                                do_load_history = Some(sess.terminal_id.clone());
                            }
                            if ui
                                .small_button(
                                    RichText::new("×").size(11.5).color(palette.text_muted),
                                )
                                .on_hover_text("关闭该终端会话")
                                .clicked()
                            {
                                close_session_id = Some(sess.terminal_id.clone());
                            }
                        });
                }
                status_badge(
                    ui,
                    &palette,
                    if st.running { "运行中" } else { "已连接" },
                    BadgeTone::Success,
                );
            }

            let create_clicked = ui
                .add_enabled_ui(!creating, |ui| {
                    if has_active {
                        secondary_button(ui, &palette, "+ 新建")
                    } else {
                        primary_button(ui, &palette, "新建会话")
                    }
                })
                .inner
                .clicked();
            if create_clicked {
                do_create = true;
            }
            if creating {
                ui.spinner();
            }
            if let Some(code) = st.last_exit_code {
                status_badge(
                    ui,
                    &palette,
                    &format!("exit {code}"),
                    if code == 0 {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                if secondary_button(ui, &palette, "设置").clicked() {
                    st.show_settings = !st.show_settings;
                }
                if ui
                    .add_enabled_ui(has_output, |ui| secondary_button(ui, &palette, "清屏"))
                    .inner
                    .clicked()
                {
                    st.output_lines.clear();
                }
                if ui
                    .add_enabled_ui(has_output, |ui| secondary_button(ui, &palette, "复制"))
                    .inner
                    .clicked()
                {
                    let text = st.output_lines.join("\n");
                    copy_to_clipboard(ui.ctx(), &text);
                    copied_all = true;
                }
                if secondary_button(ui, &palette, "刷新").clicked() {
                    do_list = true;
                }
                if has_active && secondary_button(ui, &palette, "中断").clicked() {
                    do_interrupt = true;
                }
            });
        });

        if st.show_settings {
            ui.add_space(4.0);
            hline(ui, &palette);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("程序:").size(12.0).color(palette.text_muted));
                ui.add(
                    egui::TextEdit::singleline(&mut st.program)
                        .id(egui::Id::new(("term_prog", shell_id)))
                        .desired_width(88.0)
                        .hint_text("默认终端"),
                );
                ui.label(RichText::new("目录:").size(12.0).color(palette.text_muted));
                ui.add(
                    egui::TextEdit::singleline(&mut st.workdir)
                        .id(egui::Id::new(("term_wd", shell_id)))
                        .desired_width(110.0)
                        .hint_text("工作目录"),
                );
                ui.label(RichText::new("字号:").size(12.0).color(palette.text_muted));
                ui.add(
                    egui::DragValue::new(&mut st.prefs.font_size)
                        .range(10.0..=24.0)
                        .speed(0.5),
                );
                ui.label(
                    RichText::new("回滚行:")
                        .size(12.0)
                        .color(palette.text_muted),
                );
                ui.add(
                    egui::DragValue::new(&mut st.prefs.scrollback)
                        .range(200..=20000)
                        .speed(100),
                );
                ui.label(RichText::new("编码:").size(12.0).color(palette.text_muted));
                egui::ComboBox::from_id_salt(("term_enc", shell_id))
                    .selected_text(&st.prefs.encoding)
                    .width(86.0)
                    .show_ui(ui, |ui| {
                        for enc in ["utf-8", "gbk", "gb2312"] {
                            ui.selectable_value(
                                &mut st.prefs.encoding,
                                enc.to_string(),
                                enc.to_ascii_uppercase(),
                            );
                        }
                    });
                ui.label(RichText::new("列/行:").size(12.0).color(palette.text_muted));
                ui.add(egui::DragValue::new(&mut st.cols).range(40..=240));
                ui.add(egui::DragValue::new(&mut st.rows).range(12..=80));
                if ui
                    .add_enabled_ui(has_active, |ui| secondary_button(ui, &palette, "调整尺寸"))
                    .inner
                    .clicked()
                {
                    do_resize = true;
                }
                ui.checkbox(&mut st.auto_scroll, "自动滚底");
                ui.checkbox(&mut st.prefs.echo_local, "本地回显");
                if primary_button(ui, &palette, "保存设置").clicked() {
                    do_save_prefs = true;
                }
            });
        }
    });
    if let Some(tid) = close_session_id {
        state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id)
            .active_terminal_id = Some(tid);
        do_close = true;
    }
    if copied_all {
        state.toast_info("终端输出已复制");
    }

    let err_copy = state
        .workbench_store
        .get::<InteractiveShellState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<InteractiveShellState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    let (term_bg, term_fg) = if palette.mode.is_dark() {
        (palette.terminal_bg, palette.terminal_fg)
    } else {
        (palette.code_bg, palette.code_fg)
    };

    // 2. Full-bleed terminal canvas with inline prompt at the end of the scrollback
    egui::CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(term_bg)
                .inner_margin(Margin::symmetric(12, 8)),
        )
        .show_inside(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let st = state
                .workbench_store
                .get_or_default::<InteractiveShellState>(shell_id);
            let has_active = st.active_terminal_id.is_some();
            let creating = st.pending_create.is_some();
            let sending = st.pending_input.is_some();
            let input_enabled = !(is_offline && !has_active);
            let body_h = ui.available_height().max(120.0);

            if has_active || creating {
                ui.horizontal(|ui| {
                    let cwd_txt = if st.cwd.is_empty() { "~" } else { &st.cwd };
                    ui.label(
                        RichText::new(format!(
                            "工作目录: {cwd_txt}  ·  提示符: {}",
                            st.prompt
                        ))
                        .size(11.0)
                        .monospace()
                        .color(palette.text_muted),
                    );
                    if st.pending_poll.is_some() || st.pending_input.is_some() || creating {
                        ui.spinner();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if has_active && secondary_button(ui, &palette, "拉取输出").clicked() {
                            if let Some(tid) = &st.active_terminal_id {
                                st.pending_poll = Some(backend.terminal_poll(tid.clone()));
                            }
                        }
                    });
                });
                ui.add_space(4.0);
                hline(ui, &palette);
                ui.add_space(4.0);
            }

            egui::ScrollArea::both()
                .id_salt(("term_out_scroll", shell_id))
                .max_height(body_h)
                .min_scrolled_height(body_h)
                .auto_shrink([false, false])
                .stick_to_bottom(st.auto_scroll)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if !has_active && st.output_lines.is_empty() {
                        if creating {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new(
                                        "正在建立交互终端会话，初始化远端 PTY / 交互进程...",
                                    )
                                    .monospace()
                                    .size(12.5)
                                    .color(palette.text_muted),
                                );
                                if secondary_button(ui, &palette, "取消等待").clicked() {
                                    cancel_creating = true;
                                }
                            });
                        } else {
                            let hint = if is_offline {
                                "# 当前目标离线，请先点击顶部「测试」检查连通性后再新建交互终端。"
                            } else {
                                "# 尚未建立交互终端会话 — 点击上方「新建会话」，或直接在终端中输入首条命令按 Enter 自动建连。"
                            };
                            ui.label(
                                RichText::new(hint)
                                    .monospace()
                                    .size(12.0)
                                    .color(palette.text_muted),
                            );
                        }
                    }

                    if !st.output_lines.is_empty() {
                        let text_body = st.output_lines.join("\n");
                        let line_count = st.output_lines.len().max(1);
                        let max_rows =
                            ((body_h / (st.prefs.font_size + 4.0)).floor() as usize).max(12);
                        let rows = line_count.min(max_rows);
                        let mut text_ref = text_body.as_str();
                        ui.add(
                            egui::TextEdit::multiline(&mut text_ref)
                                .id(term_out_id)
                                .font(egui::FontId::monospace(st.prefs.font_size))
                                .text_color(term_fg)
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(rows),
                        );
                    }

                    // Inline terminal prompt as the last line of the console document.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        let cwd_trim = st.cwd.trim();
                        let cwd_norm = cwd_trim
                            .trim_end_matches(['\x5c', '/'])
                            .to_ascii_lowercase();
                        let prompt_trim = st.prompt.trim_start();
                        let prompt_norm = prompt_trim.to_ascii_lowercase();
                        let prompt_str = if cwd_trim.is_empty()
                            || cwd_trim == "~"
                            || (!cwd_norm.is_empty() && prompt_norm.contains(&cwd_norm))
                        {
                            st.prompt.clone()
                        } else {
                            format!("{cwd_trim} {}", st.prompt)
                        };
                        let prompt_col = if input_enabled {
                            if palette.mode.is_dark() {
                                egui::Color32::from_rgb(0x4e, 0xc9, 0x6a)
                            } else {
                                palette.accent
                            }
                        } else {
                            palette.text_disabled
                        };
                        let prompt_resp = ui.label(
                            RichText::new(&prompt_str)
                                .monospace()
                                .strong()
                                .size(st.prefs.font_size)
                                .color(prompt_col),
                        );
                        let edit_w =
                            (ui.available_width() - prompt_resp.rect.width() - 10.0).max(120.0);
                        let hint = if !input_enabled {
                            "目标处于离线状态，请先测试连接..."
                        } else if !has_active {
                            "输入命令按 Enter 自动新建会话并发送..."
                        } else {
                            ""
                        };
                        let edit = ui
                            .add_enabled(
                                input_enabled,
                                egui::TextEdit::singleline(&mut st.command_input)
                                    .id(term_cmd_id)
                                    .font(egui::FontId::monospace(st.prefs.font_size))
                                    .text_color(if input_enabled {
                                        term_fg
                                    } else {
                                        palette.text_disabled
                                    })
                                    .frame(false)
                                    .desired_width(edit_w)
                                    .hint_text(hint),
                            )
                            .on_hover_text("Enter 发送，↑/↓ 切换历史，Ctrl+C 中断");

                        if input_enabled && st.auto_focus_cmd && !ui.ctx().wants_keyboard_input() {
                            edit.request_focus();
                            st.auto_focus_cmd = false;
                        }

                        let out_focused = ui.ctx().memory(|m| m.has_focus(term_out_id));
                        let has_or_lost_focus = edit.has_focus() || edit.lost_focus();
                        let ctrl_c = ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::C));
                        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                        let text_has_sel = |id: egui::Id| -> bool {
                            egui::TextEdit::load_state(ui.ctx(), id)
                                .and_then(|s| s.cursor.char_range())
                                .map(|r| r.primary.index != r.secondary.index)
                                .unwrap_or(false)
                        };
                        let any_term_selection =
                            text_has_sel(edit.id) || text_has_sel(term_out_id);
                        let interrupt_context = has_or_lost_focus
                            || out_focused
                            || !ui.ctx().wants_keyboard_input();

                        if interrupt_context
                            && ctrl_c
                            && !any_term_selection
                            && st.active_terminal_id.is_some()
                        {
                            do_interrupt = true;
                        } else if input_enabled
                            && (has_or_lost_focus || out_focused)
                            && enter_pressed
                            && !sending
                        {
                            do_send_cmd = Some(st.command_input.clone());
                            edit.request_focus();
                        } else if edit.has_focus() {
                            if ui.input(|i| i.key_pressed(Key::ArrowUp))
                                && !st.history.is_empty()
                            {
                                let next = match st.history_idx {
                                    None => st.history.len() - 1,
                                    Some(idx) => idx.saturating_sub(1),
                                };
                                st.history_idx = Some(next);
                                st.command_input = st.history[next].clone();
                                crate::ui::workbench::common::set_text_edit_cursor_end(
                                    ui.ctx(),
                                    edit.id,
                                    &st.command_input,
                                );
                            } else if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                                if let Some(idx) = st.history_idx {
                                    if idx + 1 < st.history.len() {
                                        st.history_idx = Some(idx + 1);
                                        st.command_input = st.history[idx + 1].clone();
                                        crate::ui::workbench::common::set_text_edit_cursor_end(
                                            ui.ctx(),
                                            edit.id,
                                            &st.command_input,
                                        );
                                    } else {
                                        st.history_idx = None;
                                        st.command_input.clear();
                                    }
                                }
                            }
                        }
                    });
                });
        });

    if cancel_creating {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        st.pending_create = None;
        st.pending_initial_cmd = None;
        st.create_started_at = None;
    }

    // Execute deferred backend calls
    let st = state
        .workbench_store
        .get_or_default::<InteractiveShellState>(shell_id);
    if do_list && st.pending_list.is_none() {
        st.pending_list = Some(backend.terminal_list(Some(shell_id.to_string())));
    }
    if do_create && st.pending_create.is_none() {
        let prog = (!st.program.trim().is_empty()).then(|| st.program.trim().to_string());
        let wd = (!st.workdir.trim().is_empty()).then(|| st.workdir.trim().to_string());
        st.create_started_at = Some(Instant::now());
        st.pending_create = Some(backend.terminal_create(shell_id, prog, wd, st.cols, st.rows));
    }
    if let Some(tid) = do_load_history {
        if st.pending_history.is_none() {
            st.pending_history = Some(backend.terminal_history(tid));
        }
    }
    if let Some(raw_cmd) = do_send_cmd {
        let cmd = raw_cmd.trim_end_matches(['\r', '\n']).to_string();
        if cmd.trim().is_empty() {
            if let Some(tid) = st.active_terminal_id.clone() {
                st.input_started_at = Some(Instant::now());
                st.pending_input = Some(backend.terminal_input(tid, "\n"));
                st.command_input.clear();
            }
        } else if let Some(tid) = st.active_terminal_id.clone() {
            if st.prefs.echo_local {
                let p = st.prompt.clone();
                st.append_output(&format!("{p} {cmd}"));
            }
            if st.history.last().map(String::as_str) != Some(cmd.as_str()) {
                st.history.push(cmd.clone());
            }
            st.history_idx = None;
            st.command_input.clear();
            st.input_started_at = Some(Instant::now());
            st.pending_input = Some(backend.terminal_input(tid, format!("{cmd}\n")));
        } else {
            st.error = None;
            st.pending_initial_cmd = Some(cmd.clone());
            if st.history.last().map(String::as_str) != Some(cmd.as_str()) {
                st.history.push(cmd);
            }
            st.history_idx = None;
            st.command_input.clear();
            let prog = (!st.program.trim().is_empty()).then(|| st.program.trim().to_string());
            let wd = (!st.workdir.trim().is_empty()).then(|| st.workdir.trim().to_string());
            if st.pending_create.is_none() {
                st.create_started_at = Some(Instant::now());
                st.pending_create =
                    Some(backend.terminal_create(shell_id, prog, wd, st.cols, st.rows));
            }
        }
    }
    if do_interrupt {
        if let Some(tid) = st.active_terminal_id.clone() {
            st.interrupt_started_at = Some(Instant::now());
            st.pending_interrupt = Some(backend.terminal_interrupt(tid));
        }
    }
    if do_close {
        if let Some(tid) = st.active_terminal_id.clone() {
            st.pending_close = Some(backend.terminal_close(tid));
        }
    }
    if do_resize {
        if let Some(tid) = st.active_terminal_id.clone() {
            st.pending_resize = Some(backend.terminal_resize(tid, st.cols, st.rows));
        }
    }
    if do_save_prefs {
        if let Ok(json_str) = serde_json::to_string(&st.prefs) {
            st.pending_save_prefs = Some(backend.set_setting(TERMINAL_PREFS_KEY, json_str));
        }
    }

    if st.running {
        if let Some(tid) = st.active_terminal_id.clone() {
            if st.pending_poll.is_none()
                && st.pending_input.is_none()
                && st.last_poll_at.elapsed() >= Duration::from_millis(250)
            {
                st.last_poll_at = Instant::now();
                st.pending_poll = Some(backend.terminal_poll(tid));
            }
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
pub(crate) fn pending_state_for_test(
    state: &DesktopAppState,
    shell_id: &str,
) -> (Option<String>, Option<String>, bool) {
    state
        .workbench_store
        .get::<InteractiveShellState>(shell_id)
        .map(|s| {
            (
                s.pending_initial_cmd.clone(),
                s.error.clone(),
                s.pending_create.is_some(),
            )
        })
        .unwrap_or((None, None, false))
}
