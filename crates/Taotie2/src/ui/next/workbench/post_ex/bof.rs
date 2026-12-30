//! BOF loader panel (cpui port).

use super::*;
use cpui::{FileDialog, Key, Shortcut};

const BOF_FILE_DIALOG: &str = "postex_bof_pick_file";

pub(crate) struct BofState {
    arch: String,
    local_path: String,
    file_size: Option<u64>,
    inspected_header: Option<Vec<u8>>,
    method: String,
    entry: String,
    args_str: String,
    extra_json: String,
    output: String,
    console: String,
    show_raw: bool,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
}

impl Default for BofState {
    fn default() -> Self {
        Self {
            arch: "bof_x64".to_string(),
            local_path: String::new(),
            file_size: None,
            inspected_header: None,
            method: "execute".to_string(),
            entry: "go".to_string(),
            args_str: String::new(),
            extra_json: "{}".to_string(),
            output: String::new(),
            console: String::new(),
            show_raw: false,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

fn load_bof_file(st: &mut BofState, path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    match std::fs::read(path) {
        Ok(bytes) => {
            st.file_size = Some(bytes.len() as u64);
            let hdr = take_header_sample(&bytes);
            if let (_, Some(detected_arch)) = coff_inspect_tone(&hdr, &st.arch) {
                st.arch = if detected_arch == "x86" {
                    "bof_x86".to_string()
                } else {
                    "bof_x64".to_string()
                };
            }
            st.inspected_header = Some(hdr);
            st.error = None;
        }
        Err(e) => {
            st.file_size = std::fs::metadata(path).ok().map(|m| m.len());
            st.inspected_header = None;
            st.error = Some(format!("读取失败: {e}"));
        }
    }
    st.local_path = path.to_string();
}

pub fn render_bof(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::BofLoader);

    if let Some(path) = ui
        .file_dialog_result(BOF_FILE_DIALOG)
        .and_then(|paths| paths.first().cloned())
    {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        load_bof_file(st, &path.display().to_string());
    }

    let mut run_bof = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    st.output = pretty_json(&v);
                    st.console = format_console_result("bof", &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("BOF 执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let hotkey = ui.shortcut_pressed(Shortcut::command(Key::Enter));

    workbench_toolbar(ui, &palette, |ui| {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        let loading = st.pending.is_some();
        let has_file = !st.local_path.trim().is_empty() && st.file_size != Some(0);
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                for (arch, label) in [("bof_x64", "bof_x64"), ("bof_x86", "bof_x86")] {
                    let active = st.arch == arch;
                    let btn = if active {
                        ui.button(label).small().primary()
                    } else {
                        ui.button(label).small().ghost()
                    };
                    if btn.clicked() {
                        st.arch = arch.to_string();
                    }
                }
                ui.spacer();
                if loading {
                    if ui.button("取消").outline().small().clicked() {
                        do_cancel = true;
                    }
                    ui.spinner().size(12);
                }
                if ui
                    .button("执行 (Ctrl+Enter)")
                    .primary()
                    .small()
                    .disabled(!has_file || loading)
                    .tooltip(if !has_file {
                        "请先选择本地 .o / .exe 文件"
                    } else {
                        "加载并执行 BOF (Ctrl+Enter)"
                    })
                    .clicked()
                {
                    run_bof = true;
                }
            });
    });
    if hotkey {
        let has_file = {
            let st = state.workbench_store.get_or_default::<BofState>(shell_id);
            st.pending.is_none()
                && !st.local_path.trim().is_empty()
                && st.file_size != Some(0)
        };
        if has_file {
            run_bof = true;
        }
    }

    if do_cancel {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 BOF 请求");
    }

    let shell_runtime = state.find_shell(shell_id).map(|s| s.runtime);
    render_native_runtime_warning_strip(ui, &palette, shell_runtime);

    let mut picked_path: Option<String> = None;
    let mut validate_now = false;
    {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        plugin_form_strip(ui, &palette, |ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                form_label(ui, &palette, "BOF 文件:");
                form_input(
                    ui,
                    &mut st.local_path,
                    330.0,
                    "选择或输入本地 .o / .obj 文件路径",
                );
                if ui.button("选择本地 .o 文件").outline().small().clicked() {
                    ui.show_file_dialog(
                        BOF_FILE_DIALOG,
                        FileDialog::open_file().filter("COFF BOF", &["o", "obj", "bin"]),
                    );
                }
                if ui
                    .button("校验魔数")
                    .outline()
                    .small()
                    .disabled(st.local_path.trim().is_empty())
                    .clicked()
                {
                    validate_now = true;
                }
                if st.local_path.trim().is_empty() {
                    components::status_badge(ui, "未选择文件", BadgeTone::Neutral);
                }
                if let Some(sz) = st.file_size {
                    ui.text(format_bytes(sz))
                        .mono()
                        .text_sm()
                        .text_color(palette.text_muted);
                }
            });
            if let Some(hdr) = st.inspected_header.as_deref() {
                let label = inspect_coff_header(hdr);
                let (tone, mismatch) = coff_inspect_tone(hdr, &st.arch);
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    components::status_badge(ui, label, tone);
                    if let Some(target) = mismatch {
                        if ui
                            .button(format!("切换为 {target}"))
                            .outline()
                            .small()
                            .clicked()
                        {
                            st.arch = if target == "x86" {
                                "bof_x86".to_string()
                            } else {
                                "bof_x64".to_string()
                            };
                        }
                    }
                });
            }
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                form_label(ui, &palette, "调用方法:");
                form_input(ui, &mut st.method, 110.0, "execute");
                form_label(ui, &palette, "入口函数:");
                form_input(ui, &mut st.entry, 150.0, "go");
                form_label(ui, &palette, "参数串:");
                form_input(ui, &mut st.args_str, 240.0, "可选命令行/参数串");
            });
        });
        if validate_now {
            picked_path = Some(st.local_path.clone());
        }
    }
    if let Some(path) = picked_path {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        load_bof_file(st, &path);
    }

    let win_h = ui.window_size().1;
    let params_h = ((win_h - 300.0) * 0.28).clamp(110.0, 220.0);
    let console_h = (win_h - params_h - 220.0).clamp(180.0, 520.0);

    let mut extra_json = {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        std::mem::take(&mut st.extra_json)
    };
    let mut format_err = {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        st.error.take()
    };
    let mut format_clicked = false;
    ui.column()
        .fill()
        .px(10)
        .py(8)
        .gap(8)
        .children(|ui| {
            render_code_editor_panel(
                ui,
                &palette,
                &format!("bof_params_{shell_id}"),
                "params (JSON)",
                None,
                params_h,
                &mut extra_json,
                "{\n  \"key\": \"value\"\n}",
                CodeLang::Json,
                |ui| {
                    if ui.button("格式化 JSON").outline().small().clicked() {
                        format_clicked = true;
                    }
                },
            );
            let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, err) = {
                let st = state.workbench_store.get_or_default::<BofState>(shell_id);
                (
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                    std::mem::take(&mut st.console),
                    std::mem::take(&mut st.output),
                    st.show_raw,
                    st.error.take(),
                )
            };
            let mut err = if err.is_some() { err } else { None };
            if format_clicked && !format_json_value_in_place(&mut extra_json, &mut format_err) {
                err = format_err.clone();
            } else if format_clicked {
                err = None;
            }
            render_console_pane(
                ui,
                &palette,
                state,
                &format!("bof_out_{shell_id}"),
                loading,
                tid.as_deref(),
                elapsed,
                meta.as_deref(),
                console_h,
                &mut console,
                &mut raw,
                &mut show_raw,
                &mut err,
            );
            let st = state.workbench_store.get_or_default::<BofState>(shell_id);
            st.extra_json = extra_json;
            st.console = console;
            st.output = raw;
            st.show_raw = show_raw;
            st.error = err;
        });

    if run_bof {
        let st = state.workbench_store.get_or_default::<BofState>(shell_id);
        let path = if !st.local_path.is_empty() {
            Some(std::path::PathBuf::from(st.local_path.trim()))
        } else {
            None
        };
        match (path, parse_json_object(&st.extra_json)) {
            (Some(p), Ok(Value::Object(mut extra_map))) => match std::fs::read(&p) {
                Ok(bytes) => {
                    st.file_size = Some(bytes.len() as u64);
                    st.inspected_header = Some(take_header_sample(&bytes));
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    extra_map.insert("bofBytes".into(), Value::String(b64.clone()));
                    extra_map.insert("bytes".into(), Value::String(b64));
                    extra_map.insert("entry".into(), Value::String(st.entry.trim().to_string()));
                    if !st.args_str.trim().is_empty() {
                        extra_map
                            .insert("args".into(), Value::String(st.args_str.trim().to_string()));
                    }
                    st.error = None;
                    st.last_meta = Some(format!("{} · {}", st.arch, st.entry.trim()));
                    st.started_at = Some(Instant::now());
                    st.pending = Some(backend.invoke_module(
                        shell_id,
                        st.arch.clone(),
                        build_module_params(&st.method, Value::Object(extra_map)),
                    ));
                }
                Err(e) => st.error = Some(format!("读取 BOF 文件失败: {e}")),
            },
            (None, _) => st.error = Some("请选择本地 .o / .obj 文件".to_string()),
            (_, Err(e)) => st.error = Some(e),
            _ => {}
        }
    }
}
