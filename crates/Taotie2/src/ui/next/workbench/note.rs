//! NoteTab: quiet, flush edge-to-edge target notes editor (cpui port).

use chrono::Local;
use cpui::{Shortcut, Ui};

use crate::backend::PendingResult;
use crate::ui::next::workbench::common::take_tab_refresh;
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, WorkbenchTab};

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

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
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

    let mut copy_val: Option<String> = None;
    components::toolbar_strip(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<NoteTabState>(shell_id);
                let loading = st.pending_load.is_some();
                let saving = st.pending_save.is_some();
                let chars = st.note.chars().count();
                let lines = st.note.lines().count();

                if st.dirty {
                    ui.row().size(6.0, 6.0).rounded_full().bg(palette.warning);
                    ui.text("未保存")
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.warning);
                    ui.text(format!("· {lines}行 {chars}字"))
                        .text_sm()
                        .text_color(palette.text_muted);
                } else {
                    let status_text = if loading {
                        format!("加载中... · {lines}行 {chars}字")
                    } else if let Some(ts) = &st.last_saved_at {
                        format!("已保存 {ts} · {lines}行 {chars}字")
                    } else {
                        format!("已保存 · {lines}行 {chars}字")
                    };
                    ui.text(status_text)
                        .text_sm()
                        .text_color(palette.text_muted);
                }
                if loading || saving {
                    ui.spinner();
                }

                ui.spacer();

                let can_save = st.dirty && !saving && !loading;
                let save_lbl = if saving { "保存中..." } else { "保存" };
                if ui
                    .button(save_lbl)
                    .primary()
                    .small()
                    .disabled(!can_save)
                    .tooltip("保存目标笔记 (Ctrl+S)")
                    .clicked()
                {
                    do_save = true;
                }
                if ui
                    .button("重载")
                    .outline()
                    .small()
                    .disabled(loading || saving)
                    .tooltip("重新加载目标笔记")
                    .clicked()
                {
                    do_load = true;
                    explicit_reload = true;
                }
                if ui
                    .button("复制")
                    .outline()
                    .small()
                    .disabled(st.note.is_empty())
                    .tooltip("复制笔记内容")
                    .clicked()
                {
                    copy_val = Some(st.note.clone());
                }
                if ui
                    .button("+ 时间戳")
                    .outline()
                    .small()
                    .disabled(loading)
                    .tooltip("在末尾插入当前时间戳")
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
    if let Some(txt) = copy_val {
        ui.copy_text(txt.as_str());
        state.toast_info("笔记已复制到剪贴板");
    }

    if ui.shortcut_pressed(Shortcut::command('s')) {
        do_save = true;
    }

    let err_copy = state
        .workbench_store
        .get::<NoteTabState>(shell_id)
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
                .get_or_default::<NoteTabState>(shell_id)
                .error = None;
        }
        components::hline(ui, &palette);
    }

    ui.column()
        .fill()
        .bg(palette.bg_surface)
        .px(16)
        .py(12)
        .children(|ui| {
            let st = state
                .workbench_store
                .get_or_default::<NoteTabState>(shell_id);
            let resp = ui
                .textarea(&mut st.note)
                .mono()
                .unframed()
                .h_fill()
                .w_fill()
                .placeholder("记录目标主机信息、内网网段、凭据或操作备忘 (Ctrl+S 保存)...")
                .response();
            if resp.changed() {
                st.dirty = true;
                st.force_overwrite_on_load = false;
            }
            if focus_editor_end {
                ui.focus(&resp);
            }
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
