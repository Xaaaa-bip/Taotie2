//! CodeRunnerTab: dynamic code/script/bytecode runner + generic runtime
//! module invoker (cpui port).

use std::time::Instant;

use base64::Engine;
use cpui::{FileDialog, Key, Shortcut, Ui};
use serde_json::{json, Value};

use crate::backend::PendingResult;
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::next::workbench::common::{
    build_module_params, extract_task_id, parse_json_object, pretty_json,
    render_result_area_with_meta, take_tab_refresh, workbench_toolbar, ResultAreaSpec,
};

const FILE_DIALOG_KEY: &str = "code_runner_load_file";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum RunnerMode {
    #[default]
    CodeRunner,
    ModuleInvoke,
}

const KNOWN_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "filemanager",
    "database",
    "coderunner",
    "classloader",
    "jvm_process",
    "memoryspider",
    "tcp_proxy",
    "taskmanager_linux",
    "taskmanager_win_x64",
    "taskmanager_win_x86",
    "taskmanager",
    "bof",
    "bof_x64",
    "bof_x86",
    "reflective_dll_x64",
    "reflective_dll_x86",
    "memshell",
    "tokenmanager",
    "reflective_dll",
    "screen",
    "portscan",
    "socks5",
    "zip",
    "interactive_shell",
    "avscan",
    "shellcode",
];

struct CodeRunnerState {
    mode: RunnerMode,
    language: String,
    method: String,
    class_name: String,
    snippet: String,
    loaded_file_name: Option<String>,
    loaded_bytes_b64: Option<String>,
    loaded_byte_len: usize,
    module_name: String,
    module_method: String,
    module_args_json: String,
    output: String,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    error: Option<String>,
    started_at: Option<Instant>,
    pending: Option<PendingResult<Value>>,
    split_w: f32,
}

impl Default for CodeRunnerState {
    fn default() -> Self {
        Self {
            mode: RunnerMode::CodeRunner,
            language: "java".to_string(),
            method: "run".to_string(),
            class_name: String::new(),
            snippet: "// 输入代码或加载本地字节码/脚本\nSystem.out.println(\"Genshin Impact\");\n"
                .to_string(),
            loaded_file_name: None,
            loaded_bytes_b64: None,
            loaded_byte_len: 0,
            module_name: "info".to_string(),
            module_method: "basic".to_string(),
            module_args_json: "{}".to_string(),
            output: String::new(),
            last_task_id: None,
            last_elapsed_ms: None,
            error: None,
            started_at: None,
            pending: None,
            split_w: 0.0,
        }
    }
}

fn build_run_request(st: &mut CodeRunnerState, is_dotnet: bool) -> Option<(String, Value)> {
    match st.mode {
        RunnerMode::CodeRunner => {
            st.error = None;
            if is_dotnet {
                let mut args = serde_json::Map::new();
                args.insert("language".into(), Value::String("csharp".into()));
                let mut is_assembly = false;
                let mut source: Option<String> = None;
                if let Some(b64) = &st.loaded_bytes_b64 {
                    let trimmed = b64.trim();
                    match base64::engine::general_purpose::STANDARD.decode(trimmed) {
                        Ok(bytes) => {
                            if bytes.len() >= 2 && bytes[0] == b'M' && bytes[1] == b'Z' {
                                is_assembly = true;
                                args.insert("dllBase64".into(), Value::String(trimmed.to_string()));
                            } else {
                                source = Some(String::from_utf8_lossy(&bytes).to_string());
                            }
                        }
                        Err(_) => {
                            is_assembly = true;
                            args.insert("dllBase64".into(), Value::String(trimmed.to_string()));
                        }
                    }
                } else {
                    source = Some(st.snippet.clone());
                }
                if !is_assembly {
                    args.insert("source".into(), Value::String(source.unwrap_or_default()));
                }
                if !st.class_name.trim().is_empty() {
                    args.insert(
                        "className".into(),
                        Value::String(st.class_name.trim().to_string()),
                    );
                }
                if !st.method.trim().is_empty() {
                    args.insert("method".into(), Value::String(st.method.trim().to_string()));
                }
                return Some((
                    "evalcode".to_string(),
                    build_module_params("run", Value::Object(args)),
                ));
            }
            let mut args = serde_json::Map::new();
            args.insert("language".into(), Value::String(st.language.clone()));
            if !st.class_name.trim().is_empty() {
                args.insert(
                    "className".into(),
                    Value::String(st.class_name.trim().to_string()),
                );
            }
            if let Some(b64) = &st.loaded_bytes_b64 {
                let trimmed_b64 = b64.trim();
                let is_jar = trimmed_b64.starts_with("UEsDB");
                let is_class = trimmed_b64.starts_with("yv66vg");
                if is_class || is_jar {
                    let class_name = st.class_name.trim().to_string();
                    if is_class && class_name.is_empty() {
                        st.error = Some("已加载 .class 字节码，请填写入口类名".to_string());
                        return None;
                    }
                    if class_name.is_empty() {
                        let args = json!({
                            "loaderId": "default",
                            "jarBase64": trimmed_b64,
                        });
                        return Some((
                            "classloader".to_string(),
                            build_module_params("loadJar", args),
                        ));
                    }
                    let method = {
                        let m = st.method.trim();
                        if m.is_empty() {
                            "run"
                        } else {
                            m
                        }
                    };
                    let mut args = json!({
                        "loaderId": "default",
                        "className": class_name,
                        "method": method,
                        "args": {},
                    });
                    if is_jar {
                        args["jarBase64"] = Value::String(trimmed_b64.to_string());
                    } else {
                        args["classBase64"] = Value::String(trimmed_b64.to_string());
                    }
                    return Some((
                        "classloader".to_string(),
                        build_module_params("invoke", args),
                    ));
                }
                args.insert("classBytes".into(), Value::String(b64.clone()));
                args.insert("bytes".into(), Value::String(b64.clone()));
            } else {
                args.insert("code".into(), Value::String(st.snippet.clone()));
            }
            Some((
                "coderunner".to_string(),
                build_module_params(&st.method, Value::Object(args)),
            ))
        }
        RunnerMode::ModuleInvoke => {
            let mod_name = st.module_name.trim().to_string();
            if mod_name.is_empty() {
                st.error = Some("请先输入或选择要调用的模块名".to_string());
                return None;
            }
            match parse_json_object(&st.module_args_json) {
                Ok(args_val) => {
                    st.error = None;
                    Some((mod_name, build_module_params(&st.module_method, args_val)))
                }
                Err(e) => {
                    st.error = Some(e);
                    None
                }
            }
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::CodeRunner);
    let runtime_lower = state
        .find_shell(shell_id)
        .map(|s| format!("{:?}", s.runtime).to_ascii_lowercase())
        .unwrap_or_default();
    let family = ws_family::family_for_runtime(&runtime_lower);
    let is_dotnet = family.is_some_and(|f| {
        matches!(
            f.id,
            ws_family::FamilyId::CSharp | ws_family::FamilyId::NetCore
        )
    });
    let modules: &[&str] = match family {
        Some(f)
            if matches!(
                f.id,
                ws_family::FamilyId::CSharp | ws_family::FamilyId::NetCore
            ) =>
        {
            f.runtime_modules
        }
        _ => KNOWN_MODULES,
    };
    if is_dotnet {
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        if st.language.trim().eq_ignore_ascii_case("java") {
            st.language = "csharp".to_string();
        }
        if st.snippet.starts_with("// 输入代码或加载本地字节码/脚本") {
            st.snippet = "public class CustomClassName\n{\n    public string Run()\n    {\n        return \"hello world\";\n    }\n}\n".to_string();
        }
    }

    let mut run_req: Option<(String, Value)> = None;
    let mut toast_err: Option<String> = None;
    let mut toast_info: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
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
                }
                Err(e) => {
                    let msg = format!("模块执行失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
    }

    // File dialog result (non-blocking cpui dialog).
    let mut file_load_err: Option<String> = None;
    if let Some(path) = ui
        .file_dialog_result(FILE_DIALOG_KEY)
        .and_then(|paths| paths.first().cloned())
    {
        match std::fs::read(&path) {
            Ok(bytes) => {
                let st = state
                    .workbench_store
                    .get_or_default::<CodeRunnerState>(shell_id);
                let fname = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("payload")
                    .to_string();
                let is_binary = bytes.contains(&0) || std::str::from_utf8(&bytes).is_err();
                if is_binary {
                    let is_class = bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]);
                    let is_jar = bytes.starts_with(b"PK\x03\x04");
                    if is_class {
                        if let Some(cls_name) =
                            super::post_ex::class_name_from_class_bytes(&bytes)
                        {
                            st.class_name = cls_name;
                        }
                        if st.method.trim().is_empty() {
                            st.method = "run".to_string();
                        }
                    }
                    st.loaded_file_name = Some(fname.clone());
                    st.loaded_byte_len = bytes.len();
                    st.loaded_bytes_b64 =
                        Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
                    let kind = if is_class {
                        "Class 字节码"
                    } else if is_jar {
                        "Jar 压缩包"
                    } else {
                        "二进制载荷"
                    };
                    toast_info = Some(format!(
                        "已加载{kind}: {fname} ({})",
                        format_bytes(bytes.len() as u64)
                    ));
                } else if let Ok(text) = String::from_utf8(bytes) {
                    st.snippet = text;
                    st.loaded_file_name = None;
                    st.loaded_bytes_b64 = None;
                    st.loaded_byte_len = 0;
                    toast_info = Some(format!("已载入脚本文件: {fname}"));
                }
            }
            Err(e) => file_load_err = Some(format!("读取本地文件失败: {e}")),
        }
    }
    if let Some(err) = file_load_err {
        state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id)
            .error = Some(err);
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let hotkey_run = ui.shortcut_pressed(Shortcut::command(Key::Enter));
    let mut cancel_run = false;
    let mut trigger_run = false;

    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<CodeRunnerState>(shell_id);
                let running = st.pending.is_some();
                let live_ms = st.started_at.map(|t| t.elapsed().as_millis() as u64);

                for (mode, label) in [
                    (RunnerMode::CodeRunner, "代码执行"),
                    (RunnerMode::ModuleInvoke, "通用模块调用"),
                ] {
                    let active = st.mode == mode;
                    let btn = ui.button(label).small();
                    let btn = if active { btn.primary() } else { btn.ghost() };
                    if btn.clicked() {
                        st.mode = mode;
                    }
                }
                ui.vertical_separator();

                match st.mode {
                    RunnerMode::CodeRunner => {
                        let langs: &[&str] = if is_dotnet {
                            &["csharp", "json", "text"]
                        } else {
                            &["java", "javascript", "csharp", "json", "text"]
                        };
                        let mut lang = st.language.clone();
                        if !langs.iter().any(|l| *l == lang) {
                            lang = langs[0].to_string();
                        }
                        let lang_opts: Vec<(String, String)> = langs
                            .iter()
                            .map(|l| ((*l).to_string(), (*l).to_string()))
                            .collect();
                        ui.select(&mut lang, &lang_opts).w(96.0).small();
                        if lang != st.language {
                            st.language = lang;
                        }
                        ui.text("方法:")
                            .text_sm()
                            .text_color(palette.text_muted);
                        ui.text_input(&mut st.method)
                            .mono()
                            .small()
                            .w(68.0);
                        ui.text("入口:")
                            .text_sm()
                            .text_color(palette.text_muted);
                        ui.text_input(&mut st.class_name)
                            .mono()
                            .small()
                            .w(115.0)
                            .placeholder("入口类（.class 必填）");
                        if ui.button("加载文件").outline().small().clicked() {
                            ui.show_file_dialog(FILE_DIALOG_KEY, FileDialog::open_file());
                        }
                    }
                    RunnerMode::ModuleInvoke => {
                        ui.text("模块:")
                            .text_sm()
                            .text_color(palette.text_muted);
                        ui.text_input(&mut st.module_name)
                            .mono()
                            .small()
                            .w(132.0)
                            .placeholder("输入或选择模块");
                        let list_resp = ui.button("▼").ghost().small().response();
                        ui.popover(&list_resp).children(|ui| {
                            ui.column().w(180.0).gap(2).children(|ui| {
                                ui.text("内置模块列表")
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(palette.text_muted);
                                ui.scroll().h(240.0).children(|ui| {
                                    ui.column().w_fill().gap(1).children(|ui| {
                                        for m in modules {
                                            let selected = st.module_name == *m;
                                            if ui
                                                .menu_item(*m)
                                                .checked(selected)
                                                .clicked()
                                            {
                                                st.module_name = (*m).to_string();
                                            }
                                        }
                                    });
                                });
                            });
                        });
                        ui.text("方法:")
                            .text_sm()
                            .text_color(palette.text_muted);
                        ui.text_input(&mut st.module_method)
                            .mono()
                            .small()
                            .w(105.0)
                            .placeholder("handle / basic");
                    }
                }

                ui.spacer();
                if running {
                    ui.spinner();
                    if let Some(ms) = live_ms {
                        ui.text(format!("{ms} ms"))
                            .mono()
                            .text_sm()
                            .text_color(palette.text_muted);
                    }
                    if ui.button("取消").outline().small().clicked() {
                        cancel_run = true;
                    }
                } else if let Some(ms) = st.last_elapsed_ms {
                    ui.text(format!("{ms} ms"))
                        .mono()
                        .text_sm()
                        .text_color(palette.text_muted);
                }
                if ui
                    .button("执行 (Ctrl+Enter)")
                    .primary()
                    .small()
                    .disabled(running)
                    .clicked()
                {
                    trigger_run = true;
                }
            });
    });

    if let Some(msg) = toast_info {
        state.toast_info(msg);
    }

    if cancel_run {
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        st.pending = None;
        st.started_at = None;
    }
    if trigger_run || hotkey_run {
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        if st.pending.is_none() {
            run_req = build_run_request(st, is_dotnet);
        }
    }

    let mode = state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .mode;

    // Binary payload notice strip.
    if mode == RunnerMode::CodeRunner {
        let payload_info = {
            let st = state
                .workbench_store
                .get_or_default::<CodeRunnerState>(shell_id);
            st.loaded_bytes_b64.as_ref().map(|b64| {
                let fname = st
                    .loaded_file_name
                    .clone()
                    .unwrap_or_else(|| "payload.bin".to_string());
                let byte_len = if st.loaded_byte_len > 0 {
                    st.loaded_byte_len
                } else {
                    (b64.len() * 3) / 4
                };
                (fname, byte_len)
            })
        };
        if let Some((fname, byte_len)) = payload_info {
            let mut clear_payload = false;
            ui.column()
                .w_fill()
                .bg(palette.accent_soft)
                .px(8)
                .py(3)
                .children(|ui| {
                    ui.row().w_fill().items_center().gap(8).children(|ui| {
                        ui.text(format!(
                            "已加载二进制载荷: {fname} ({})",
                            format_bytes(byte_len as u64)
                        ))
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.accent_text);
                        ui.text("执行时将优先发送二进制载荷，代码区保持不变")
                            .text_sm()
                            .text_color(palette.text_muted)
                            .truncate()
                            .w_fill();
                        if ui.button("清除").ghost().small().clicked() {
                            clear_payload = true;
                        }
                    });
                });
            components::hline(ui, &palette);
            if clear_payload {
                let st = state
                    .workbench_store
                    .get_or_default::<CodeRunnerState>(shell_id);
                st.loaded_file_name = None;
                st.loaded_bytes_b64 = None;
                st.loaded_byte_len = 0;
            }
        }
    }

    let (win_w, win_h) = ui.window_size();
    let mut split_w = state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .split_w;
    if split_w <= 0.0 {
        split_w = (win_w * 0.5).clamp(220.0, win_w - 220.0);
    }
    let pane_h = (win_h - 110.0).max(200.0);
    let output_buf = state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .output
        .clone();
    let output_err = state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .error
        .clone();
    let loading = state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .pending
        .is_some();
    let last_task_id = state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .last_task_id
        .clone();
    let last_elapsed_ms = state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .last_elapsed_ms;
    let extra_meta = {
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        match mode {
            RunnerMode::CodeRunner => {
                if let Some(fname) = &st.loaded_file_name {
                    Some(format!("载荷: {fname}"))
                } else {
                    Some(format!("{} · {}", st.language, st.method))
                }
            }
            RunnerMode::ModuleInvoke => Some(format!("{}.{}", st.module_name, st.module_method)),
        }
    };

    let mut out = output_buf;
    let mut err = output_err;
    ui.resizable(&mut split_w)
        .min(220.0)
        .min_rest(220.0)
        .first(|ui| {
            ui.column().fill().gap(0).children(|ui| match mode {
                RunnerMode::CodeRunner => {
                    let st = state
                        .workbench_store
                        .get_or_default::<CodeRunnerState>(shell_id);
                    let lang = CodeLang::from_ui_language(&st.language);
                    ui.column()
                        .fill()
                        .bg(palette.code_bg)
                        .border(1.0, palette.border)
                        .rounded(2.0)
                        .children(|ui| {
                            code_editor::render(
                                ui,
                                &palette,
                                &format!("cr_snippet_{shell_id}"),
                                &mut st.snippet,
                                lang,
                                true,
                                true,
                                true,
                                "",
                            );
                        });
                }
                RunnerMode::ModuleInvoke => {
                    components::toolbar_strip(ui, &palette, |ui| {
                        ui.row()
                            .fill()
                            .items_center()
                            .px(10)
                            .gap(6)
                            .children(|ui| {
                                let st = state
                                    .workbench_store
                                    .get_or_default::<CodeRunnerState>(shell_id);
                                ui.text("参数 JSON")
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(palette.text_primary);
                                if ui.button("格式化").ghost().small().clicked() {
                                    match parse_json_object(&st.module_args_json) {
                                        Ok(v) => {
                                            st.module_args_json = pretty_json(&v);
                                            st.error = None;
                                        }
                                        Err(e) => st.error = Some(e),
                                    }
                                }
                                if ui.button("重置 {}").ghost().small().clicked() {
                                    st.module_args_json = "{}".to_string();
                                }
                                if ui.button("info.basic").ghost().small().clicked() {
                                    st.module_name = "info".into();
                                    st.module_method = "basic".into();
                                    st.module_args_json = "{}".into();
                                }
                                if ui
                                    .button("jvm_process.list")
                                    .ghost()
                                    .small()
                                    .clicked()
                                {
                                    st.module_name = "jvm_process".into();
                                    st.module_method = "list".into();
                                    st.module_args_json = "{}".into();
                                }
                            });
                    });
                    components::hline(ui, &palette);
                    let st = state
                        .workbench_store
                        .get_or_default::<CodeRunnerState>(shell_id);
                    ui.column()
                        .fill()
                        .bg(palette.code_bg)
                        .border(1.0, palette.border)
                        .rounded(2.0)
                        .children(|ui| {
                            code_editor::render(
                                ui,
                                &palette,
                                &format!("cr_args_{shell_id}"),
                                &mut st.module_args_json,
                                CodeLang::Json,
                                true,
                                true,
                                true,
                                "{}",
                            );
                        });
                }
            });
        })
        .second(|ui| {
            let (id_salt, title) = match mode {
                RunnerMode::CodeRunner => (format!("cr_out_{shell_id}"), "执行输出"),
                RunnerMode::ModuleInvoke => (format!("mi_out_{shell_id}"), "调用结果"),
            };
            render_result_area_with_meta(
                ui,
                state,
                ResultAreaSpec {
                    id_salt: &id_salt,
                    title,
                    loading,
                    task_id: last_task_id.as_deref(),
                    max_height: (pane_h - 34.0).max(120.0),
                },
                last_elapsed_ms,
                extra_meta.as_deref(),
                &mut out,
                &mut err,
            );
        });
    state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .split_w = split_w;
    {
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        st.output = out;
        st.error = err;
    }

    if let Some((module, params)) = run_req {
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        st.started_at = Some(Instant::now());
        st.pending = Some(backend.invoke_module(shell_id, module, params));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn known_modules_align_with_bundled_runtime_modules() {
        let mut canonical_covered = HashSet::new();
        for &module in KNOWN_MODULES {
            let runtime = ws_runtime::runtime_module(module)
                .unwrap_or_else(|| panic!("KNOWN_MODULES entry '{module}' not in ws-runtime"));
            canonical_covered.insert(runtime.name);
        }
        for runtime_name in ws_runtime::runtime_module_names() {
            assert!(
                canonical_covered.contains(runtime_name),
                "bundled runtime module '{runtime_name}' missing from KNOWN_MODULES"
            );
        }
        assert!(KNOWN_MODULES.contains(&"shellcode"));
        assert!(KNOWN_MODULES.contains(&"avscan"));
        assert!(KNOWN_MODULES.contains(&"bof"));
    }

    #[test]
    fn class_and_jar_binaries_route_to_classloader() {
        let mut st = CodeRunnerState {
            class_name: "demo.Greeter".into(),
            method: "run".into(),
            loaded_bytes_b64: Some("yv66vgAAADQAAA==".into()),
            ..Default::default()
        };
        let (module, params) = build_run_request(&mut st, false).expect("class request");
        assert_eq!(module, "classloader");
        assert_eq!(params["method"], "invoke");
        assert_eq!(params["args"]["className"], "demo.Greeter");
        assert_eq!(params["args"]["classBase64"], "yv66vgAAADQAAA==");

        let mut st2 = CodeRunnerState {
            loaded_bytes_b64: Some("UEsDBBQAAAA=".into()),
            ..Default::default()
        };
        let (module, params) = build_run_request(&mut st2, false).expect("jar request");
        assert_eq!(module, "classloader");
        assert_eq!(params["method"], "loadJar");
        assert_eq!(params["args"]["jarBase64"], "UEsDBBQAAAA=");

        let mut st3 = CodeRunnerState {
            loaded_bytes_b64: Some("yv66vgAAADQAAA==".into()),
            ..Default::default()
        };
        assert!(build_run_request(&mut st3, false).is_none());
        assert!(st3.error.as_deref().unwrap_or("").contains("入口类名"));
    }

    #[test]
    fn dotnet_code_runner_routes_to_evalcode() {
        let mut st = CodeRunnerState {
            snippet: "public class A { public string Run() { return \"ok\"; } }".into(),
            class_name: "A".into(),
            method: "Run".into(),
            ..Default::default()
        };
        let (module, params) = build_run_request(&mut st, true).expect("dotnet source eval");
        assert_eq!(module, "evalcode");
        assert_eq!(params["method"], "run");
        assert!(params["args"]["source"]
            .as_str()
            .unwrap_or("")
            .contains("public class A"));
        assert_eq!(params["args"]["className"], "A");
        assert_eq!(params["args"]["method"], "Run");

        let mut st2 = CodeRunnerState {
            loaded_bytes_b64: Some("TVqQAAMAAAAEAAAA".into()),
            class_name: "Demo.Runner".into(),
            ..Default::default()
        };
        let (module2, params2) = build_run_request(&mut st2, true).expect("dotnet dll eval");
        assert_eq!(module2, "evalcode");
        assert_eq!(params2["args"]["dllBase64"], "TVqQAAMAAAAEAAAA");
        assert_eq!(params2["args"]["className"], "Demo.Runner");
    }
}
