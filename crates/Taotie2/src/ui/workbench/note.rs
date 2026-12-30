//! NoteTab: quiet, flush edge-to-edge target notes editor.

use chrono::Local;
use egui::{Frame, Key, Margin, Modifiers, RichText, Ui, Vec2};

use crate::backend::PendingResult;
use crate::ui::components::{
    copy_to_clipboard, error_banner, hline, primary_button, secondary_button, toolbar_strip,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{metrics, semibold_font_for};
use crate::ui::workbench::common::{set_text_edit_cursor_end, take_tab_refresh};

#[derive(Default)]
struct NoteTabState {
    initialized: bool,
    note: String,
    dirty: bool,
    force_overwrite_on_load: bool,
    last_saved_at: Option<String>,
    error: Option<String>,
    pending_load: Option<PendingResult<String>>,
    pending_save: Option<PendingResult<()>>,
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Note);

    let mut do_load = force_refresh;
    let mut explicit_reload = force_refresh;
    let mut do_save = false;
    let mut focus_editor_end = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<NoteTabState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            do_load = true;
        }
    }

    let mut toast_ok: Option<&'static str> = None;
    let mut toast_err: Option<String> = None;
    {
        let st = state
            .workbench_store
            .get_or_default::<NoteTabState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_load) {
            let overwrite = st.force_overwrite_on_load || force_refresh;
            st.force_overwrite_on_load = false;
            match res {
                Ok(text) => {
                    if !st.dirty || overwrite {
                        st.note = text;
                        st.dirty = false;
                    }
                    st.error = None;
                }
                Err(e) => {
                    let msg = format!("读取笔记失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_save) {
            match res {
                Ok(()) => {
                    st.dirty = false;
                    st.last_saved_at = Some(Local::now().format("%H:%M:%S").to_string());
                    st.error = None;
                    toast_ok = Some("目标笔记已保存");
                }
                Err(e) => {
                    let msg = format!("保存笔记失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if let Some(ok) = toast_ok {
        state.toast_success(ok);
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let mut copy_val: Option<String> = None;
    toolbar_strip(ui, &palette, metrics::SUB_BAR_H, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<NoteTabState>(shell_id);
        let loading = st.pending_load.is_some();
        let saving = st.pending_save.is_some();
        let chars = st.note.chars().count();
        let lines = st.note.lines().count();

        ui.horizontal(|ui| {
            ui.set_min_height(metrics::CONTROL_H);
            if st.dirty {
                let (dot_rect, _) =
                    ui.allocate_exact_size(Vec2::new(6.0, metrics::FONT_SM), egui::Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.0, palette.warning);
                ui.label(
                    RichText::new("未保存")
                        .font(semibold_font_for(ui, metrics::FONT_SM))
                        .color(palette.warning),
                );
                ui.label(
                    RichText::new(format!("· {lines}行 {chars}字"))
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            } else {
                let status_text = if loading {
                    format!("加载中... · {lines}行 {chars}字")
                } else if let Some(ts) = &st.last_saved_at {
                    format!("已保存 {ts} · {lines}行 {chars}字")
                } else {
                    format!("已保存 · {lines}行 {chars}字")
                };
                ui.label(
                    RichText::new(status_text)
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
            if loading || saving {
                ui.add(egui::Spinner::new().size(14.0));
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if st.dirty {
                    if ui
                        .add_enabled_ui(!saving && !loading, |ui| {
                            primary_button(ui, &palette, "保存")
                        })
                        .inner
                        .on_hover_text("保存目标笔记 (Ctrl+S)")
                        .clicked()
                    {
                        do_save = true;
                    }
                } else {
                    ui.add_enabled_ui(false, |ui| secondary_button(ui, &palette, "保存"))
                        .inner
                        .on_disabled_hover_text("当前无未保存修改 (Ctrl+S)");
                }

                if ui
                    .add_enabled_ui(!loading && !saving, |ui| {
                        secondary_button(ui, &palette, "重载")
                    })
                    .inner
                    .on_hover_text("重新加载目标笔记")
                    .clicked()
                {
                    do_load = true;
                    explicit_reload = true;
                }

                if ui
                    .add_enabled_ui(!st.note.is_empty(), |ui| {
                        secondary_button(ui, &palette, "复制")
                    })
                    .inner
                    .on_hover_text("复制笔记内容")
                    .clicked()
                {
                    copy_val = Some(st.note.clone());
                }

                if ui
                    .add_enabled_ui(!loading, |ui| secondary_button(ui, &palette, "+ 时间戳"))
                    .inner
                    .on_hover_text("在末尾插入当前时间戳")
                    .clicked()
                {
                    let stamp = Local::now().format("[%Y-%m-%d %H:%M:%S] ").to_string();
                    if !st.note.is_empty() && !st.note.ends_with('\n') {
                        st.note.push('\n');
                    }
                    st.note.push_str(&stamp);
                    st.dirty = true;
                    st.force_overwrite_on_load = false;
                    focus_editor_end = true;
                }
            });
        });
    });
    if let Some(txt) = copy_val {
        copy_to_clipboard(ui.ctx(), &txt);
        state.toast_info("笔记已复制到剪贴板");
    }

    if ui.input_mut(|i| {
        i.consume_key(Modifiers::COMMAND, Key::S) || i.consume_key(Modifiers::CTRL, Key::S)
    }) {
        do_save = true;
    }

    let err_copy = state
        .workbench_store
        .get::<NoteTabState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<NoteTabState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    let body_h = ui.available_height().max(220.0);
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            let st = state
                .workbench_store
                .get_or_default::<NoteTabState>(shell_id);
            let inner_h = (body_h - 24.0).max(160.0);
            egui::ScrollArea::vertical()
                .id_salt(("shell_note_scroll", shell_id))
                .min_scrolled_height(inner_h)
                .max_height(inner_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let resp = ui.add_sized(
                        egui::vec2(ui.available_width(), inner_h - 4.0),
                        egui::TextEdit::multiline(&mut st.note)
                            .font(egui::TextStyle::Monospace)
                            .text_color(palette.text_primary)
                            .frame(false)
                            .hint_text(
                                "记录目标主机信息、内网网段、凭据或操作备忘 (Ctrl+S 保存)...",
                            ),
                    );
                    if resp.changed() {
                        st.dirty = true;
                        st.force_overwrite_on_load = false;
                    }
                    if focus_editor_end {
                        resp.request_focus();
                        set_text_edit_cursor_end(ui.ctx(), resp.id, &st.note);
                    }
                });
        });

    let st = state
        .workbench_store
        .get_or_default::<NoteTabState>(shell_id);
    if do_load {
        if explicit_reload {
            st.force_overwrite_on_load = true;
        }
        if st.pending_load.is_none() {
            st.pending_load = Some(backend.get_note(shell_id));
        }
    }
    if do_save && st.pending_save.is_none() && st.pending_load.is_none() {
        st.pending_save = Some(backend.save_note(shell_id, st.note.clone()));
    }
}
