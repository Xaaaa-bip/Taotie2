//! Reflective DLL injection panel (cpui port).

use super::*;
use cpui::{FileDialog, Key, Shortcut};

const DLL_FILE_DIALOG: &str = "postex_rdll_pick_file";

struct ReflectiveDllState {
    arch: String,
    local_path: String,
    file_size: Option<u64>,
    inspected_header: Option<Vec<u8>>,
    method: String,
    pid: u32,
    export_fn: String,
    args_str: String,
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

impl Default for ReflectiveDllState {
    fn default() -> Self {
        Self {
            arch: "reflective_dll_x64".to_string(),
            local_path: String::new(),
            file_size: None,
            inspected_header: None,
            method: "inject".to_string(),
            pid: 0,
            export_fn: "ReflectiveLoader".to_string(),
            args_str: String::new(),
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

fn load_dll_file(st: &mut ReflectiveDllState, path: &str) {
    let path = path.trim();
    if path.is_empty() {
        return;
    }
    match std::fs::read(path) {
        Ok(bytes) => {
            st.file_size = Some(bytes.len() as u64);
            let hdr = take_header_sample(&bytes);
            if let (_, Some(detected_arch)) = pe_inspect_tone(&hdr, &st.arch) {
                st.arch = if detected_arch == "x86" {
                    "reflective_dll_x86".to_string()
                } else {
                    "reflective_dll_x64".to_string()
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

pub fn render_reflective_dll(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::ReflectiveDll);

    if let Some(path) = ui
        .file_dialog_result(DLL_FILE_DIALOG)
        .and_then(|paths| paths.first().cloned())
    {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        load_dll_file(st, &path.display().to_string());
    }

    let mut do_inject = false;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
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
                    st.console = format_console_result("reflective_dll", &v);
                    st.show_raw = false;
                }
                Err(e) => {
                    let msg = format!("反射 DLL 注入失败: {e}");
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
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        let loading = st.pending.is_some();
        let has_file = !st.local_path.trim().is_empty() && st.file_size != Some(0);
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                for (arch, label) in [
                    ("reflective_dll_x64", "reflective_dll_x64"),
                    ("reflective_dll_x86", "reflective_dll_x86"),
                ] {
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
                    .button("注入 / 执行 (Ctrl+Enter)")
                    .primary()
                    .small()
                    .disabled(!has_file || loading)
                    .tooltip(if !has_file {
                        "请先选择本地 .dll 文件"
                    } else {
                        "注入并执行 DLL (Ctrl+Enter)"
                    })
                    .clicked()
                {
                    do_inject = true;
                }
            });
    });
    if hotkey {
        let has_file = {
            let st = state
                .workbench_store
                .get_or_default::<ReflectiveDllState>(shell_id);
            st.pending.is_none()
                && !st.local_path.trim().is_empty()
                && st.file_size != Some(0)
        };
        if has_file {
            do_inject = true;
        }
    }

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前反射 DLL 请求");
    }

    let shell_runtime = state.find_shell(shell_id).map(|s| s.runtime);
    render_native_runtime_warning_strip(ui, &palette, shell_runtime);

    let mut validate_now = false;
    {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        plugin_form_strip(ui, &palette, |ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                form_label(ui, &palette, "DLL 路径:");
                form_input(
                    ui,
                    &mut st.local_path,
                    330.0,
                    "选择或输入本地 .dll 文件路径",
                );
                if ui.button("选择本地 .dll 文件").outline().small().clicked() {
                    ui.show_file_dialog(
                        DLL_FILE_DIALOG,
                        FileDialog::open_file().filter("DLL", &["dll", "bin"]),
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
                let label = inspect_pe_header(hdr);
                let (tone, mismatch) = pe_inspect_tone(hdr, &st.arch);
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
                                "reflective_dll_x86".to_string()
                            } else {
                                "reflective_dll_x64".to_string()
                            };
                        }
                    }
                });
            }
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                form_label(ui, &palette, "调用方法:");
                form_input(ui, &mut st.method, 110.0, "inject");
                form_label(ui, &palette, "目标 PID (0=当前):");
                ui.number_input(&mut st.pid, 0..=u32::MAX).w(90.0).small();
                form_label(ui, &palette, "导出函数:");
                form_input(ui, &mut st.export_fn, 150.0, "ReflectiveLoader");
                form_label(ui, &palette, "命令参数:");
                form_input(ui, &mut st.args_str, 240.0, "可选命令行参数");
            });
        });
    }
    if validate_now {
        let path = {
            let st = state
                .workbench_store
                .get_or_default::<ReflectiveDllState>(shell_id);
            st.local_path.clone()
        };
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        load_dll_file(st, &path);
    }

    let console_h = (ui.window_size().1 - 220.0).clamp(200.0, 560.0);
    ui.column().fill().px(10).py(8).children(|ui| {
        let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
            let st = state
                .workbench_store
                .get_or_default::<ReflectiveDllState>(shell_id);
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
        render_console_pane(
            ui,
            &palette,
            state,
            &format!("rdll_out_{shell_id}"),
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
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        st.console = console;
        st.output = raw;
        st.show_raw = show_raw;
        st.error = err;
    });

    if do_inject {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        let path = if !st.local_path.is_empty() {
            Some(std::path::PathBuf::from(st.local_path.trim()))
        } else {
            None
        };
        match path {
            Some(p) => match std::fs::read(&p) {
                Ok(bytes) => {
                    st.file_size = Some(bytes.len() as u64);
                    st.inspected_header = Some(take_header_sample(&bytes));
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    st.error = None;
                    st.last_meta = Some(format!("{} · pid={}", st.arch, st.pid));
                    st.started_at = Some(Instant::now());
                    st.pending = Some(backend.invoke_module(
                        shell_id,
                        st.arch.clone(),
                        build_module_params(
                            &st.method,
                            json!({
                                "dllBytes": b64,
                                "pid": st.pid,
                                "export": st.export_fn.trim(),
                                "args": st.args_str.trim(),
                            }),
                        ),
                    ));
                }
                Err(e) => st.error = Some(format!("读取 DLL 文件失败: {e}")),
            },
            None => st.error = Some("请选择本地 DLL 文件".to_string()),
        }
    }
}
