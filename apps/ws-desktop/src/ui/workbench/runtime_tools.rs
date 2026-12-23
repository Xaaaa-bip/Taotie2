//! RuntimeTools: JavaToolsTab, JvmChildProcessTab, and CSharpToolsTab with desktop density.

use std::time::Instant;

use base64::Engine;
use egui::{Key, RichText, Ui, Vec2};
use serde_json::{json, Value};

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::components::{
    ghost_button, hline, primary_button, secondary_button, status_badge, BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::workbench::common::{
    build_module_params, extract_task_id, parse_json_object, pretty_json, render_result_area,
    split_two_panes, take_tab_refresh, wb_json_editor, workbench_toolbar, ResultAreaSpec,
};

const JAVA_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "filemanager",
    "database",
    "coderunner",
    "jvm_process",
    "tcp_proxy",
    "memoryspider",
    "memshell",
];

// ---------------------------------------------------------------------------
// JavaToolsTab
// ---------------------------------------------------------------------------

struct JavaToolsState {
    selected_module: String,
    method: String,
    args_json: String,
    output: String,
    last_task_id: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending_plugin: Option<PendingResult<PluginExecuteResponse>>,
    pending_module: Option<PendingResult<Value>>,
}

impl Default for JavaToolsState {
    fn default() -> Self {
        Self {
            selected_module: "info".to_string(),
            method: "basic".to_string(),
            args_json: "{}".to_string(),
            output: String::new(),
            last_task_id: None,
            error: None,
            started_at: None,
            pending_plugin: None,
            pending_module: None,
        }
    }
}

pub fn render_java(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let refresh_req = take_tab_refresh(state, shell_id, WorkbenchTab::JavaTools);

    let mut run_plugin: Option<(&'static str, Value)> = if refresh_req {
        Some(("java.info", json!({})))
    } else {
        None
    };
    let mut run_raw_module: Option<(String, Value)> = None;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_plugin) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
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
                    let msg = format!("Java 插件调用失败: {e}");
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
                    let msg = format!("Java 模块调用失败: {e}");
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

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        let loading = st.pending_plugin.is_some() || st.pending_module.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("快捷诊断:")
                    .size(12.0)
                    .color(palette.text_muted),
            );
            if ui
                .add_enabled_ui(!loading, |ui| ghost_button(ui, &palette, "JVM 属性", false))
                .inner
                .clicked()
            {
                run_raw_module = Some(("info".into(), build_module_params("props", json!({}))));
            }
            if ui
                .add_enabled_ui(!loading, |ui| ghost_button(ui, &palette, "环境变量", false))
                .inner
                .clicked()
            {
                run_raw_module = Some(("info".into(), build_module_params("env", json!({}))));
            }
            if ui
                .add_enabled_ui(!loading, |ui| ghost_button(ui, &palette, "类加载器", false))
                .inner
                .clicked()
            {
                run_raw_module = Some((
                    "coderunner".into(),
                    build_module_params("classloader", json!({})),
                ));
            }
            if ui
                .add_enabled_ui(!loading, |ui| {
                    ghost_button(ui, &palette, "JVM 子进程", false)
                })
                .inner
                .clicked()
            {
                run_raw_module =
                    Some(("jvm_process".into(), build_module_params("list", json!({}))));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "拉取 JVM 信息"))
                    .inner
                    .clicked()
                {
                    run_plugin = Some(("java.info", json!({})));
                }
                if loading {
                    ui.spinner();
                }
            });
        });
    });

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    split_two_panes(
        ui,
        state,
        |ui, state, _avail_h| {
            let st = state
                .workbench_store
                .get_or_default::<JavaToolsState>(shell_id);
            let loading = st.pending_plugin.is_some() || st.pending_module.is_some();
            ui.label(RichText::new("Java 模块调用").size(12.5).strong());
            hline(ui, &palette);

            egui::Grid::new(("java_grid", shell_id))
                .num_columns(2)
                .striped(false)
                .min_col_width(82.0)
                .spacing([8.0, 6.0])
                .show(ui, |ui| {
                    ui.add_sized(
                        [82.0, 18.0],
                        egui::Label::new(
                            RichText::new("模块名称:")
                                .size(12.0)
                                .color(palette.text_muted),
                        ),
                    );
                    egui::ComboBox::from_id_salt(("java_mod", shell_id))
                        .selected_text(&st.selected_module)
                        .width(196.0)
                        .show_ui(ui, |ui| {
                            for m in JAVA_MODULES {
                                ui.selectable_value(&mut st.selected_module, (*m).to_string(), *m);
                            }
                        });
                    ui.end_row();

                    ui.add_sized(
                        [82.0, 18.0],
                        egui::Label::new(
                            RichText::new("调用方法:")
                                .size(12.0)
                                .color(palette.text_muted),
                        ),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut st.method)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(196.0),
                    );
                    ui.end_row();
                });

            ui.label(
                RichText::new("参数 JSON:")
                    .size(12.0)
                    .color(palette.text_muted),
            );
            wb_json_editor(ui, &palette, &mut st.args_json, 8);
            if ui
                .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "执行模块调用"))
                .inner
                .clicked()
            {
                match parse_json_object(&st.args_json) {
                    Ok(args_val) => {
                        st.error = None;
                        run_plugin = Some((
                            "java.module",
                            json!({
                                "module": st.selected_module,
                                "method": st.method.trim(),
                                "args": args_val,
                            }),
                        ));
                    }
                    Err(e) => st.error = Some(e),
                }
            }
        },
        |ui, state, avail_h| {
            let (mut out, mut err, loading, tid) = {
                let st = state
                    .workbench_store
                    .get_or_default::<JavaToolsState>(shell_id);
                (
                    std::mem::take(&mut st.output),
                    st.error.take(),
                    st.pending_plugin.is_some() || st.pending_module.is_some(),
                    st.last_task_id.clone(),
                )
            };
            let id_salt = format!("java_out_{shell_id}");
            render_result_area(
                ui,
                state,
                ResultAreaSpec {
                    id_salt: &id_salt,
                    title: "Java 运行时返回",
                    loading,
                    task_id: tid.as_deref(),
                    max_height: (avail_h - 30.0).max(180.0),
                },
                &mut out,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<JavaToolsState>(shell_id);
            st.output = out;
            st.error = err;
        },
    );

    if let Some((pid, params)) = run_plugin {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        st.started_at = Some(Instant::now());
        st.pending_plugin = Some(backend.execute_plugin(shell_id, pid, params));
    } else if let Some((module, params)) = run_raw_module {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        st.started_at = Some(Instant::now());
        st.pending_module = Some(backend.invoke_module(shell_id, module, params));
    }
}

// ---------------------------------------------------------------------------
// JvmChildProcessTab
// ---------------------------------------------------------------------------

struct JvmProcessState {
    method: String,
    args_json: String,
    output: String,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
}

impl Default for JvmProcessState {
    fn default() -> Self {
        Self {
            method: "list".to_string(),
            args_json: "{}".to_string(),
            output: String::new(),
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

pub fn render_jvm_process(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::JvmChildProcess);

    let mut do_invoke = force_refresh;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.output = pretty_json(&v);
                }
                Err(e) => {
                    let msg = format!("调用 jvm_process 失败: {e}");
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

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        let loading = st.pending.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("动作:").size(12.0).color(palette.text_muted));
            let edit = ui.add(
                egui::TextEdit::singleline(&mut st.method)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(155.0)
                    .hint_text("list / status / start / kill"),
            );
            if (edit.lost_focus() || edit.has_focus()) && ui.input(|i| i.key_pressed(Key::Enter)) {
                do_invoke = true;
                edit.request_focus();
            }
            ui.separator();
            for preset in ["list", "status", "start", "kill"] {
                if ghost_button(ui, &palette, preset, st.method == preset).clicked() {
                    st.method = preset.to_string();
                    if preset == "list" {
                        st.args_json = "{}".to_string();
                    }
                    do_invoke = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "调用"))
                    .inner
                    .clicked()
                {
                    do_invoke = true;
                }
                if loading {
                    ui.spinner();
                }
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new("参数 JSON:")
                .size(12.0)
                .color(palette.text_muted),
        );
        wb_json_editor(ui, &palette, &mut st.args_json, 4);
    });

    let (mut out, mut err, loading) = {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        (
            std::mem::take(&mut st.output),
            st.error.take(),
            st.pending.is_some(),
        )
    };
    let id_salt = format!("jvm_proc_out_{shell_id}");
    render_result_area(
        ui,
        state,
        ResultAreaSpec {
            id_salt: &id_salt,
            title: "JVM 子进程返回结果",
            loading,
            task_id: None,
            max_height: ui.available_height().max(200.0) - 42.0,
        },
        &mut out,
        &mut err,
    );
    let st = state
        .workbench_store
        .get_or_default::<JvmProcessState>(shell_id);
    st.output = out;
    st.error = err;

    if do_invoke {
        let action = st.method.trim().to_string();
        if action.is_empty() {
            st.error = Some("请输入模块动作".to_string());
        } else {
            match parse_json_object(&st.args_json) {
                Ok(args) => {
                    st.error = None;
                    st.started_at = Some(Instant::now());
                    st.pending = Some(backend.invoke_module(
                        shell_id,
                        "jvm_process",
                        build_module_params(&action, args),
                    ));
                }
                Err(e) => st.error = Some(e),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// CSharpToolsTab
// ---------------------------------------------------------------------------

struct CSharpToolsState {
    initialized: bool,
    local_file_path: String,
    module_name: String,
    method: String,
    command_args: String,
    extra_args_json: String,
    output: String,
    last_task_id: Option<String>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending_plugin: Option<PendingResult<PluginExecuteResponse>>,
    pending_module: Option<PendingResult<Value>>,
}

impl Default for CSharpToolsState {
    fn default() -> Self {
        Self {
            initialized: false,
            local_file_path: String::new(),
            module_name: "info".to_string(),
            method: "basic".to_string(),
            command_args: String::new(),
            extra_args_json: "{}".to_string(),
            output: String::new(),
            last_task_id: None,
            error: None,
            started_at: None,
            pending_plugin: None,
            pending_module: None,
        }
    }
}

pub fn render_csharp(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let refresh_req = take_tab_refresh(state, shell_id, WorkbenchTab::CSharpTools);

    let mut run_plugin: Option<(&'static str, Value)> = if refresh_req {
        Some(("dotnet.info", json!({})))
    } else {
        None
    };
    let mut run_module: Option<(String, Value)> = None;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        if !st.initialized {
            st.initialized = true;
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_plugin) {
            let ms = st
                .started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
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

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        let loading = st.pending_plugin.is_some() || st.pending_module.is_some();
        ui.horizontal(|ui| {
            ui.label(RichText::new("C# / .NET 工具").size(13.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| {
                        primary_button(ui, &palette, "探测 .NET 信息")
                    })
                    .inner
                    .clicked()
                {
                    run_plugin = Some(("dotnet.info", json!({})));
                }
                if loading {
                    ui.spinner();
                }
            });
        });
    });

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    split_two_panes(
        ui,
        state,
        |ui, state, _avail_h| {
            let st = state
                .workbench_store
                .get_or_default::<CSharpToolsState>(shell_id);
            let loading = st.pending_plugin.is_some() || st.pending_module.is_some();

            ui.label(RichText::new("本地 .NET 程序集").size(12.5).strong());
            ui.horizontal_wrapped(|ui| {
                if secondary_button(ui, &palette, "选择本地 .exe/.dll").clicked() {
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("PE Assembly", &["exe", "dll", "bin"])
                        .pick_file()
                    {
                        st.local_file_path = p.display().to_string();
                    }
                }
            });
            if !st.local_file_path.is_empty() {
                ui.horizontal(|ui| {
                    status_badge(ui, &palette, &st.local_file_path, BadgeTone::Info);
                    if ghost_button(ui, &palette, "清除", false).clicked() {
                        st.local_file_path.clear();
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("参数:").size(12.0).color(palette.text_muted));
                ui.add(
                    egui::TextEdit::singleline(&mut st.command_args)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(210.0)
                        .hint_text("例如: -cmd \"whoami\""),
                );
                if ui
                    .add_enabled_ui(!loading, |ui| secondary_button(ui, &palette, "执行载荷"))
                    .inner
                    .clicked()
                {
                    let target_path = if !st.local_file_path.is_empty() {
                        Some(std::path::PathBuf::from(&st.local_file_path))
                    } else {
                        None
                    };
                    if let Some(path) = target_path {
                        match std::fs::read(&path) {
                            Ok(bytes) => {
                                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                                let fname = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("assembly.dll");
                                run_plugin = Some((
                                    "dotnet.module",
                                    json!({
                                        "module": "peexec",
                                        "method": "execute",
                                        "args": {
                                            "name": fname,
                                            "assemblyBytes": b64,
                                            "args": st.command_args.trim(),
                                        }
                                    }),
                                ));
                            }
                            Err(e) => st.error = Some(format!("读取程序集失败: {e}")),
                        }
                    } else {
                        st.error = Some("请先选择本地程序集文件 (.exe/.dll)".to_string());
                    }
                }
            });

            hline(ui, &palette);
            ui.label(RichText::new("自定义 .NET 模块调用").size(12.5).strong());
            ui.horizontal(|ui| {
                ui.label(RichText::new("模块:").size(12.0).color(palette.text_muted));
                egui::ComboBox::from_id_salt(("cs_mod", shell_id))
                    .selected_text(&st.module_name)
                    .width(135.0)
                    .show_ui(ui, |ui| {
                        for m in [
                            "info",
                            "cmdexec",
                            "filemanager",
                            "database",
                            "memoryspider",
                            "taskmanager",
                            "tcp_proxy",
                            "bof_x64",
                            "bof_x86",
                        ] {
                            ui.selectable_value(&mut st.module_name, m.to_string(), m);
                        }
                    });
                ui.label(RichText::new("方法:").size(12.0).color(palette.text_muted));
                ui.add(
                    egui::TextEdit::singleline(&mut st.method)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(110.0),
                );
            });
            wb_json_editor(ui, &palette, &mut st.extra_args_json, 6);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| {
                        primary_button(ui, &palette, "调用 dotnet.module")
                    })
                    .inner
                    .clicked()
                {
                    match parse_json_object(&st.extra_args_json) {
                        Ok(args_val) => {
                            st.error = None;
                            run_plugin = Some((
                                "dotnet.module",
                                json!({
                                    "module": st.module_name.trim(),
                                    "method": st.method.trim(),
                                    "args": args_val,
                                }),
                            ));
                        }
                        Err(e) => st.error = Some(e),
                    }
                }
                if ui
                    .add_enabled_ui(!loading, |ui| secondary_button(ui, &palette, "直接调用"))
                    .inner
                    .clicked()
                {
                    match parse_json_object(&st.extra_args_json) {
                        Ok(args_val) => {
                            st.error = None;
                            run_module = Some((
                                st.module_name.trim().to_string(),
                                build_module_params(&st.method, args_val),
                            ));
                        }
                        Err(e) => st.error = Some(e),
                    }
                }
            });
        },
        |ui, state, avail_h| {
            let (mut out, mut err, loading, tid) = {
                let st = state
                    .workbench_store
                    .get_or_default::<CSharpToolsState>(shell_id);
                (
                    std::mem::take(&mut st.output),
                    st.error.take(),
                    st.pending_plugin.is_some() || st.pending_module.is_some(),
                    st.last_task_id.clone(),
                )
            };
            let id_salt = format!("cs_out_{shell_id}");
            render_result_area(
                ui,
                state,
                ResultAreaSpec {
                    id_salt: &id_salt,
                    title: ".NET 执行结果",
                    loading,
                    task_id: tid.as_deref(),
                    max_height: (avail_h - 30.0).max(180.0),
                },
                &mut out,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<CSharpToolsState>(shell_id);
            st.output = out;
            st.error = err;
        },
    );

    if let Some((pid, params)) = run_plugin {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.started_at = Some(Instant::now());
        st.pending_plugin = Some(backend.execute_plugin(shell_id, pid, params));
    } else if let Some((module, params)) = run_module {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.started_at = Some(Instant::now());
        st.pending_module = Some(backend.invoke_module(shell_id, module, params));
    }
}
