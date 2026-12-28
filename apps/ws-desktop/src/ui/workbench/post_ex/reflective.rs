//! Auto-split tool panel from the monolithic post_ex module.

use super::*;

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

pub fn render_reflective_dll(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::ReflectiveDll);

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

    let (loading_now, has_file_now) = {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        (
            st.pending.is_some(),
            !st.local_path.trim().is_empty() && st.file_size != Some(0),
        )
    };
    if !loading_now
        && has_file_now
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter))
    {
        do_inject = true;
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        let loading = st.pending.is_some();
        let has_file = !st.local_path.trim().is_empty() && st.file_size != Some(0);
        ui.horizontal(|ui| {
            if underline_tab(
                ui,
                &palette,
                "reflective_dll_x64",
                st.arch == "reflective_dll_x64",
            )
            .clicked()
            {
                st.arch = "reflective_dll_x64".to_string();
            }
            if underline_tab(
                ui,
                &palette,
                "reflective_dll_x86",
                st.arch == "reflective_dll_x86",
            )
            .clicked()
            {
                st.arch = "reflective_dll_x86".to_string();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let inject_resp = ui
                    .add_enabled_ui(has_file && !loading, |ui| {
                        primary_button(ui, &palette, "注入 / 执行 (Ctrl+Enter)")
                    })
                    .inner
                    .on_hover_text("注入并执行 DLL (Ctrl+Enter)")
                    .on_disabled_hover_text(if !has_file {
                        "请先选择本地 .dll 文件"
                    } else {
                        "正在执行反射 DLL 注入..."
                    });
                if inject_resp.clicked() {
                    do_inject = true;
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        do_cancel = true;
                    }
                    ui.spinner();
                }
            });
        });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前反射 DLL 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let shell_runtime = state.find_shell(shell_id).map(|s| s.runtime);
    render_native_runtime_warning_strip(ui, &palette, shell_runtime);

    {
        let st = state
            .workbench_store
            .get_or_default::<ReflectiveDllState>(shell_id);
        let mut picked_new: Option<String> = None;
        let mut validate_now = false;
        plugin_form_strip(ui, &palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "DLL 路径:");
                form_input(
                    ui,
                    &mut st.local_path,
                    330.0,
                    "选择或输入本地 .dll 文件路径",
                );
                if secondary_button(ui, &palette, "选择本地 .dll 文件").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("DLL", &["dll", "bin"])
                        .pick_file()
                    {
                        picked_new = Some(p.display().to_string());
                    }
                }
                if ui
                    .add_enabled_ui(!st.local_path.trim().is_empty(), |ui| {
                        secondary_button(ui, &palette, "校验魔数")
                    })
                    .inner
                    .clicked()
                {
                    validate_now = true;
                }
                if st.local_path.trim().is_empty() {
                    status_badge(ui, &palette, "未选择文件", BadgeTone::Neutral);
                }
                if let Some(sz) = st.file_size {
                    ui.label(
                        RichText::new(format_bytes(sz))
                            .monospace()
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                }
            });
            if let Some(hdr) = st.inspected_header.as_deref() {
                let label = inspect_pe_header(hdr);
                let (tone, mismatch) = pe_inspect_tone(hdr, &st.arch);
                ui.horizontal_wrapped(|ui| {
                    status_badge(ui, &palette, label, tone);
                    if let Some(target) = mismatch {
                        if secondary_button(ui, &palette, &format!("切换为 {target}")).clicked()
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
            ui.horizontal_wrapped(|ui| {
                form_label(ui, &palette, "调用方法:");
                form_input(ui, &mut st.method, 110.0, "inject");
                form_label(ui, &palette, "目标 PID (0=当前):");
                ui.add(egui::DragValue::new(&mut st.pid).range(0..=u32::MAX));
                form_label(ui, &palette, "导出函数:");
                form_input(ui, &mut st.export_fn, 150.0, "ReflectiveLoader");
                form_label(ui, &palette, "命令参数:");
                form_input(ui, &mut st.args_str, 240.0, "可选命令行参数");
            });
        });
        if let Some(path) = picked_new {
            load_dll_file(st, &path);
        } else if validate_now {
            let path = st.local_path.clone();
            load_dll_file(st, &path);
        }
    }

    Frame::NONE
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let console_h = ui.available_height().max(240.0);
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
            Some(PathBuf::from(st.local_path.trim()))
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

// ---------------------------------------------------------------------------
// 2b. ShellcodeLoaderTab
// ---------------------------------------------------------------------------
