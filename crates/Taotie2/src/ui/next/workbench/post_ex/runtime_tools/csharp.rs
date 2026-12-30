//! C# / .NET Framework / .NET Core tools page (cpui port).

use super::super::*;
use cpui::{FileDialog, Key, Shortcut};

const CS_PICK_DIALOG: &str = "postex_csharp_pick_assembly";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CSharpSubMode {
    Assembly,
    Module,
}

struct CSharpToolsState {
    sub_mode: CSharpSubMode,
    local_file_path: String,
    local_file_size: Option<u64>,
    module_name: String,
    method: String,
    command_args: String,
    extra_args_json: String,
    output: String,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending_plugin: Option<PendingResult<crate::backend::PluginExecuteResponse>>,
    pending_module: Option<PendingResult<Value>>,
}

impl Default for CSharpToolsState {
    fn default() -> Self {
        Self {
            sub_mode: CSharpSubMode::Assembly,
            local_file_path: String::new(),
            local_file_size: None,
            module_name: "info".to_string(),
            method: "basic".to_string(),
            command_args: String::new(),
            extra_args_json: "{}".to_string(),
            output: String::new(),
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
            started_at: None,
            pending_plugin: None,
            pending_module: None,
        }
    }
}

pub fn render_csharp(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let refresh_req = take_tab_refresh(state, shell_id, WorkbenchTab::CSharpTools);
    let family = state
        .find_shell(shell_id)
        .and_then(|s| ws_family::family_for_runtime(&format!("{:?}", s.runtime)))
        .unwrap_or_else(|| ws_family::family(ws_family::FamilyId::CSharp));
    let info_plugin: &'static str = family.info_plugin_id();
    let module_plugin: &'static str = family.module_plugin_id();
    let modules: &[&str] = family.runtime_modules;
    let probe_label: &'static str = family.probe_label();

    if let Some(path) = ui
        .file_dialog_result(CS_PICK_DIALOG)
        .and_then(|paths| paths.first().cloned())
    {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.local_file_size = std::fs::metadata(&path).ok().map(|m| m.len());
        st.local_file_path = path.display().to_string();
    }

    let mut run_plugin: Option<(&'static str, Value, String)> = if refresh_req {
        Some((info_plugin, json!({}), info_plugin.to_string()))
    } else {
        None
    };
    let mut run_module: Option<(String, Value, String)> = None;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_plugin) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(resp) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&resp.result);
                    st.output = pretty_json(&resp.result);
                }
                Err(e) => {
                    let msg = format!(".NET 插件执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_module) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            st.last_elapsed_ms = ms;
            match res {
                Ok(val) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&val);
                    st.output = pretty_json(&val);
                }
                Err(e) => {
                    let msg = format!(".NET 模块执行失败: {e}");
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
            .get_or_default::<CSharpToolsState>(shell_id);
        let loading = st.pending_plugin.is_some() || st.pending_module.is_some();
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                for (mode, label) in [
                    (CSharpSubMode::Assembly, "程序集执行"),
                    (CSharpSubMode::Module, "模块调用"),
                ] {
                    let active = st.sub_mode == mode;
                    let btn = if active {
                        ui.button(label).small().primary()
                    } else {
                        ui.button(label).small().ghost()
                    };
                    if btn.clicked() {
                        st.sub_mode = mode;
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
                    .button(probe_label)
                    .primary()
                    .small()
                    .disabled(loading)
                    .clicked()
                {
                    run_plugin = Some((info_plugin, json!({}), info_plugin.into()));
                }
            });
    });

    if do_cancel {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.pending_plugin = None;
        st.pending_module = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 .NET 请求");
    }

    let win_h = ui.window_size().1;
    let left_h = (win_h - 180.0).clamp(260.0, 620.0);
    ui.row().fill().gap(0).children(|ui| {
        // Left configuration pane.
        ui.column()
            .w(360.0)
            .h_fill()
            .bg(palette.bg_surface)
            .border(1.0, palette.border)
            .px(10)
            .py(8)
            .gap(6)
            .children(|ui| {
                ui.scroll().fill().children(|ui| {
                    ui.column().w_fill().gap(6).children(|ui| {
                        let st = state
                            .workbench_store
                            .get_or_default::<CSharpToolsState>(shell_id);
                        let loading = st.pending_plugin.is_some() || st.pending_module.is_some();
                        match st.sub_mode {
                            CSharpSubMode::Assembly => {
                                if ui
                                    .button("选择本地 .exe/.dll")
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    ui.show_file_dialog(
                                        CS_PICK_DIALOG,
                                        FileDialog::open_file().filter(
                                            "PE Assembly",
                                            &["exe", "dll", "bin"],
                                        ),
                                    );
                                }
                                if !st.local_file_path.is_empty() {
                                    if st.local_file_size.is_none() {
                                        st.local_file_size = std::fs::metadata(&st.local_file_path)
                                            .ok()
                                            .map(|m| m.len());
                                    }
                                    let full = st.local_file_path.clone();
                                    let fname = std::path::Path::new(&full)
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or(&full)
                                        .to_string();
                                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                                        ui.text(fname)
                                            .text_sm()
                                            .text_color(palette.text_primary)
                                            .tooltip(full.clone())
                                            .truncate()
                                            .w_fill();
                                        if let Some(sz) = st.local_file_size {
                                            ui.text(format_bytes(sz))
                                                .mono()
                                                .text_sm()
                                                .text_color(palette.text_muted);
                                        }
                                        if ui.button("×").ghost().small().clicked() {
                                            st.local_file_path.clear();
                                            st.local_file_size = None;
                                        }
                                    });
                                }
                                ui.row().w_fill().items_center().gap(6).children(|ui| {
                                    form_label(ui, &palette, "参数:");
                                    form_input(
                                        ui,
                                        &mut st.command_args,
                                        200.0,
                                        "例如: -cmd \"whoami\"",
                                    );
                                });
                                let exec_clicked = ui
                                    .button("执行载荷")
                                    .primary()
                                    .small()
                                    .disabled(loading)
                                    .clicked();
                                if exec_clicked || (hotkey && !loading) {
                                    let target_path = if !st.local_file_path.is_empty() {
                                        Some(std::path::PathBuf::from(&st.local_file_path))
                                    } else {
                                        None
                                    };
                                    if let Some(path) = target_path {
                                        match std::fs::read(&path) {
                                            Ok(bytes) => {
                                                st.local_file_size = Some(bytes.len() as u64);
                                                let b64 = base64::engine::general_purpose::STANDARD
                                                    .encode(&bytes);
                                                let fname = path
                                                    .file_name()
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or("assembly.dll");
                                                let meta = format!("{module_plugin} · peexec · {fname}");
                                                run_plugin = Some((
                                                    module_plugin,
                                                    json!({
                                                        "module": "peexec",
                                                        "method": "execute",
                                                        "args": {
                                                            "name": fname,
                                                            "assemblyBytes": b64,
                                                            "args": st.command_args.trim(),
                                                        }
                                                    }),
                                                    meta,
                                                ));
                                            }
                                            Err(e) => {
                                                st.error = Some(format!("读取程序集失败: {e}"))
                                            }
                                        }
                                    } else {
                                        st.error =
                                            Some("请先选择本地程序集文件 (.exe/.dll)".to_string());
                                    }
                                }
                            }
                            CSharpSubMode::Module => {
                                ui.row().w_fill().items_center().gap(6).children(|ui| {
                                    form_label(ui, &palette, "模块名称:");
                                    let opts: Vec<(String, String)> = modules
                                        .iter()
                                        .map(|m| ((*m).to_string(), (*m).to_string()))
                                        .collect();
                                    if !opts.iter().any(|(v, _)| v == &st.module_name) {
                                        if let Some(first) = opts.first() {
                                            st.module_name = first.0.clone();
                                        }
                                    }
                                    if !opts.is_empty() {
                                        ui.select(&mut st.module_name, &opts).w(160.0).small();
                                    } else {
                                        ui.text_input(&mut st.module_name)
                                            .mono()
                                            .small()
                                            .w(160.0);
                                    }
                                });
                                ui.row().w_fill().items_center().gap(6).children(|ui| {
                                    form_label(ui, &palette, "调用方法:");
                                    form_input(ui, &mut st.method, 160.0, "basic");
                                });
                                ui.row().w_fill().items_center().gap(6).children(|ui| {
                                    form_label(ui, &palette, "参数 JSON:");
                                    ui.spacer();
                                    if ui.button("JSON 格式化").ghost().small().clicked() {
                                        format_json_value_in_place(
                                            &mut st.extra_args_json,
                                            &mut st.error,
                                        );
                                    }
                                });
                                let editor_h = (left_h - 230.0).clamp(110.0, 260.0);
                                ui.column()
                                    .w_fill()
                                    .h(editor_h)
                                    .bg(palette.code_bg)
                                    .border(1.0, palette.border)
                                    .rounded(2.0)
                                    .children(|ui| {
                                        code_editor::render(
                                            ui,
                                            &palette,
                                            &format!("cs_args_{shell_id}"),
                                            &mut st.extra_args_json,
                                            CodeLang::Json,
                                            true,
                                            false,
                                            true,
                                            "{}",
                                        );
                                    });
                                let mut trigger_plugin = hotkey && !loading;
                                let mut trigger_direct = false;
                                ui.row().w_fill().items_center().gap(6).children(|ui| {
                                    if ui
                                        .button(format!("调用 {module_plugin}"))
                                        .primary()
                                        .small()
                                        .disabled(loading)
                                        .clicked()
                                    {
                                        trigger_plugin = true;
                                    }
                                    if ui
                                        .button("直接调用")
                                        .outline()
                                        .small()
                                        .disabled(loading)
                                        .clicked()
                                    {
                                        trigger_direct = true;
                                    }
                                });
                                if trigger_plugin {
                                    match parse_json_object(&st.extra_args_json) {
                                        Ok(args_val) => {
                                            st.error = None;
                                            let mod_name = st.module_name.trim().to_string();
                                            let method = st.method.trim().to_string();
                                            let meta = format!("{module_plugin} · {mod_name}.{method}");
                                            run_plugin = Some((
                                                module_plugin,
                                                json!({
                                                    "module": mod_name,
                                                    "method": method,
                                                    "args": args_val,
                                                }),
                                                meta,
                                            ));
                                        }
                                        Err(e) => st.error = Some(e),
                                    }
                                } else if trigger_direct {
                                    match parse_json_object(&st.extra_args_json) {
                                        Ok(args_val) => {
                                            st.error = None;
                                            let mod_name = st.module_name.trim().to_string();
                                            let method = st.method.trim().to_string();
                                            let meta = format!("{mod_name}.{method}");
                                            run_module = Some((
                                                mod_name,
                                                build_module_params(&method, args_val),
                                                meta,
                                            ));
                                        }
                                        Err(e) => st.error = Some(e),
                                    }
                                }
                            }
                        }
                    });
                });
            });
        // Right output pane.
        ui.column().fill().gap(0).children(|ui| {
            let (mut out, mut err, loading, tid, elapsed_ms, meta) = {
                let st = state
                    .workbench_store
                    .get_or_default::<CSharpToolsState>(shell_id);
                (
                    std::mem::take(&mut st.output),
                    st.error.take(),
                    st.pending_plugin.is_some() || st.pending_module.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                )
            };
            ui.column().fill().px(8).py(8).children(|ui| {
                let output_h = (win_h - 150.0).max(180.0);
                let mut console = out.clone();
                let mut raw = String::new();
                let mut show_raw = false;
                render_console_pane(
                    ui,
                    &palette,
                    state,
                    &format!("cs_out_{shell_id}"),
                    loading,
                    tid.as_deref(),
                    elapsed_ms,
                    meta.as_deref(),
                    output_h,
                    &mut console,
                    &mut raw,
                    &mut show_raw,
                    &mut err,
                );
                out = console;
            });
            let st = state
                .workbench_store
                .get_or_default::<CSharpToolsState>(shell_id);
            st.output = out;
            st.error = err;
        });
    });

    if let Some((pid, params, meta)) = run_plugin {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.last_meta = Some(meta);
        st.started_at = Some(Instant::now());
        st.pending_plugin = Some(backend.execute_plugin(shell_id, pid, params));
    } else if let Some((module, params, meta)) = run_module {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.last_meta = Some(meta);
        st.started_at = Some(Instant::now());
        st.pending_module = Some(backend.invoke_module(shell_id, module, params));
    }
}
