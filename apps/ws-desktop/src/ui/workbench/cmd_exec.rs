//! CmdExecTab: Slim single-row command bar + full-bleed console output
//! + docked prompt input with zero badge/button collision.

use std::time::Instant;

use egui::{Frame, Key, Margin, RichText, Ui, Vec2};

use crate::backend::{CmdExecResult, PendingResult};
use crate::ui::components::{
    copy_to_clipboard, error_banner, hline, secondary_button, status_badge, BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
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

struct CmdExecState {
    command: String,
    active_command: String,
    output: String,
    last_exit_code: Option<i32>,
    last_duration_ms: Option<u64>,
    history: Vec<String>,
    history_idx: Option<usize>,
    error: Option<String>,
    auto_focus: bool,
    started_at: Option<Instant>,
    pending: Option<PendingResult<CmdExecResult>>,
    command_template: String,
    template_customized: bool,
}

impl Default for CmdExecState {
    fn default() -> Self {
        Self {
            command: String::new(),
            active_command: String::new(),
            output: String::new(),
            last_exit_code: None,
            last_duration_ms: None,
            history: Vec::new(),
            history_idx: None,
            error: None,
            auto_focus: true,
            started_at: None,
            pending: None,
            command_template: String::new(),
            template_customized: false,
        }
    }
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let refresh_requested = take_tab_refresh(state, shell_id, WorkbenchTab::CmdExec);
    let shell_opt = state.find_shell(shell_id).cloned();
    let conn_state = state
        .shell_states
        .get(shell_id)
        .cloned()
        .unwrap_or_default();

    let mut run_command: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut finished_meta: Option<(i32, u64)> = None;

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
    }

    if let Some((code, ms)) = finished_meta {
        state.record_op(format!("cmd ({code})"), ms);
        state.mark_shell_online(shell_id, None, Some(ms));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let input_id = egui::Id::new(("cmd_exec_input", shell_id));
    let encoding_label = shell_opt
        .as_ref()
        .map(|s| format!("编码: {}", format_encoding_label(s.encoding)))
        .unwrap_or_else(|| "编码: UTF-8".to_string());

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
    workbench_toolbar(ui, &palette, |ui| {
        let mut focus_input_after_hist = false;
        let mut clear_clicked = false;
        let mut cancel_clicked = false;

        let (running_now, last_exit_code, last_duration_ms, copy_out) = {
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            (
                st.pending.is_some(),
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

            status_badge(ui, &palette, &encoding_label, BadgeTone::Neutral);

            ui.add_enabled_ui(!running, |ui| {
                ui.menu_button(
                    RichText::new("常用命令 ▼")
                        .size(12.0)
                        .color(palette.text_primary),
                    |ui| {
                        for cmd in QUICK_COMMANDS {
                            if ui
                                .button(
                                    RichText::new(*cmd)
                                        .monospace()
                                        .size(12.0)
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
                )
                .response
                .on_hover_text("快速选择并执行常用探测命令");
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
            ui.menu_button(
                RichText::new("执行模板 ▼")
                    .size(12.0)
                    .color(palette.text_primary),
                |ui| {
                    ui.set_min_width(360.0);
                    ui.label(
                        RichText::new("命令执行模板（{command} 为命令占位符）")
                            .size(11.5)
                            .color(palette.text_muted),
                    );
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut st.command_template)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(340.0),
                        )
                        .changed()
                    {
                        st.template_customized = true;
                    }
                    if secondary_button(ui, &palette, "保存配置").clicked() {
                        ui.close_menu();
                    }
                },
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                if secondary_button(ui, &palette, "清屏")
                    .on_hover_text("清空控制台输出")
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

    let prompt_label = match &conn_state {
        TargetConnState::Online { info, .. }
            if !info.user.is_empty() && !info.hostname.is_empty() =>
        {
            format!("{}@{} $", info.user, info.hostname)
        }
        TargetConnState::Online { info, .. } if !info.user.is_empty() => {
            format!("{} $", info.user)
        }
        _ => "$".to_string(),
    };
    let (console_bg, console_fg) = if palette.mode.is_dark() {
        (palette.terminal_bg, palette.terminal_fg)
    } else {
        (palette.code_bg, palette.code_fg)
    };

    // 2. Console: header + output + prompt input all inside one scrollable console
    let mut cancel_from_empty = false;
    let mut submit_from_console = false;
    egui::CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(console_bg)
                .inner_margin(Margin::symmetric(12, 8)),
        )
        .show_inside(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let st = state
                .workbench_store
                .get_or_default::<CmdExecState>(shell_id);
            let running = st.pending.is_some();
            let body_h = ui.available_height().max(120.0);

            egui::ScrollArea::both()
                .id_salt(("cmd_exec_out_scroll", shell_id))
                .max_height(body_h)
                .min_scrolled_height(body_h)
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if let TargetConnState::Online { info, .. } = &conn_state {
                        if !info.user.is_empty() {
                            ui.label(
                                RichText::new(format!("currentUser:{}", info.user))
                                    .monospace()
                                    .size(12.0)
                                    .color(console_fg),
                            );
                        }
                        if !info.os.is_empty() {
                            ui.label(
                                RichText::new(format!("osInfo:{}", info.os))
                                    .monospace()
                                    .size(12.0)
                                    .color(console_fg),
                            );
                        }
                        if !info.hostname.is_empty() {
                            ui.label(
                                RichText::new(format!("hostName:{}", info.hostname))
                                    .monospace()
                                    .size(12.0)
                                    .color(console_fg),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("# 目标当前离线，可点击顶部「测试」检查连通性")
                                .monospace()
                                .size(12.0)
                                .color(palette.text_muted),
                        );
                    }
                    if !st.output.is_empty() {
                        let line_count = st.output.lines().count().max(1);
                        let max_rows = ((body_h / 16.0).floor() as usize).max(8);
                        let rows = line_count.min(max_rows);
                        let mut ro = st.output.as_str();
                        ui.add(
                            egui::TextEdit::multiline(&mut ro)
                                .id(egui::Id::new(("cmd_exec_out", shell_id)))
                                .font(egui::TextStyle::Monospace)
                                .text_color(console_fg)
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(rows),
                        );
                    }
                    if running {
                        let active = st.active_command.clone();
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                RichText::new(format!("正在执行: {active} ..."))
                                    .monospace()
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                            if secondary_button(ui, &palette, "取消等待").clicked() {
                                cancel_from_empty = true;
                            }
                        });
                    }

                    // Inline terminal prompt as the last line of the console document.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        let prompt_color = if palette.mode.is_dark() {
                            egui::Color32::from_rgb(0x4e, 0xc9, 0x6a)
                        } else {
                            palette.accent
                        };
                        let prompt_resp = ui.label(
                            RichText::new(&prompt_label)
                                .monospace()
                                .strong()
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
                            .on_hover_text("Enter 执行，↑/↓ 切换历史命令");

                        if st.auto_focus && !ui.ctx().wants_keyboard_input() {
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
                });
            if submit_from_console {
                let st = state
                    .workbench_store
                    .get_or_default::<CmdExecState>(shell_id);
                run_command = Some(st.command.clone());
            }
        });

    if cancel_from_empty {
        let st = state
            .workbench_store
            .get_or_default::<CmdExecState>(shell_id);
        st.pending = None;
        st.started_at = None;
        st.active_command.clear();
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
pub(crate) fn seed_output_for_test(state: &mut DesktopAppState, shell_id: &str, output: &str) {
    let st = state
        .workbench_store
        .get_or_default::<CmdExecState>(shell_id);
    st.output = output.to_string();
    st.last_exit_code = Some(0);
    st.last_duration_ms = Some(67);
}
