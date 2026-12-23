//! NoteTab: flush edge-to-edge target notes editor.

use egui::{Frame, Key, Margin, RichText, Ui, Vec2};

use crate::backend::PendingResult;
use crate::ui::components::{
    copy_to_clipboard, error_banner, hline, primary_button, secondary_button, status_badge,
    BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::workbench::common::{take_tab_refresh, workbench_toolbar};

#[derive(Default)]
struct NoteTabState {
    initialized: bool,
    note: String,
    dirty: bool,
    error: Option<String>,
    pending_load: Option<PendingResult<String>>,
    pending_save: Option<PendingResult<()>>,
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Note);

    let mut do_load = force_refresh;
    let mut do_save = false;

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
            match res {
                Ok(text) => {
                    if !st.dirty || force_refresh {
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
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<NoteTabState>(shell_id);
        let loading = st.pending_load.is_some();
        let saving = st.pending_save.is_some();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("目标笔记")
                    .size(13.0)
                    .strong()
                    .color(palette.text_primary),
            );
            if st.dirty {
                status_badge(ui, &palette, "未保存 *", BadgeTone::Warning);
            } else {
                ui.label(RichText::new("已同步").size(11.5).color(palette.text_muted));
            }
            let chars = st.note.chars().count();
            let lines = st.note.lines().count();
            ui.label(
                RichText::new(format!("{lines} 行 · {chars} 字符"))
                    .size(11.5)
                    .color(palette.text_muted),
            );
            if loading || saving {
                ui.spinner();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!saving, |ui| primary_button(ui, &palette, "保存备注"))
                    .inner
                    .on_hover_text("Ctrl+S 保存目标笔记")
                    .clicked()
                {
                    do_save = true;
                }
                if ui
                    .add_enabled_ui(!loading, |ui| secondary_button(ui, &palette, "重新加载"))
                    .inner
                    .clicked()
                {
                    do_load = true;
                }
                if !st.note.is_empty() && secondary_button(ui, &palette, "复制").clicked() {
                    copy_val = Some(st.note.clone());
                }
            });
        });
    });
    if let Some(txt) = copy_val {
        copy_to_clipboard(ui.ctx(), &txt);
        state.toast_info("笔记已复制到剪贴板");
    }

    if ui.input(|i| i.modifiers.ctrl && i.key_pressed(Key::S)) {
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
        .fill(palette.code_bg)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            let st = state
                .workbench_store
                .get_or_default::<NoteTabState>(shell_id);
            let inner_h = (body_h - 20.0).max(160.0);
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
                            .text_color(palette.code_fg)
                            .frame(false)
                            .hint_text(
                                "记录目标主机信息、内网网段、凭据或操作备忘 (Ctrl+S 保存)...",
                            ),
                    );
                    if resp.changed() {
                        st.dirty = true;
                    }
                });
        });

    let st = state
        .workbench_store
        .get_or_default::<NoteTabState>(shell_id);
    if do_load && st.pending_load.is_none() {
        st.dirty = false;
        st.pending_load = Some(backend.get_note(shell_id));
    }
    if do_save && st.pending_save.is_none() {
        st.pending_save = Some(backend.save_note(shell_id, st.note.clone()));
    }
}
