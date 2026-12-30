//! CodeRunnerTab: Dynamic code/script/bytecode runner + generic runtime module invoker.

use std::time::Instant;

use base64::Engine;
use egui::{FontId, Margin, RichText, Stroke, Ui, Vec2};
use serde_json::{json, Value};

use crate::backend::PendingResult;
use crate::ui::components::{
    detect_code_lang, format_bytes, ghost_button, primary_button, secondary_button, toolbar_strip,
    underline_tab, CodeLang,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{self, metrics};
use crate::ui::workbench::common::{
    build_module_params, extract_task_id, numbered_workbench_code_area_with_lang,
    parse_json_object, pretty_json, render_result_area_with_meta, split_two_panes_resizable,
    take_tab_refresh, workbench_toolbar, ResultAreaSpec, SplitPaneSpec,
};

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
        }
    }
}

fn runner_code_lang(language: &str) -> CodeLang {
    match language.trim().to_ascii_lowercase().as_str() {
        "json" => CodeLang::Json,
        "yaml" | "yml" => CodeLang::Yaml,
        "text" | "plain" => CodeLang::Plain,
        "java" | "javascript" | "js" | "csharp" | "cs" | "c#" | "php" => CodeLang::CStyle,
        other => detect_code_lang(other),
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

fn toolbar_inline_divider(ui: &mut Ui, palette: &theme::Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, 16.0), egui::Sense::hover());
    ui.painter().line_segment(
        [
            egui::pos2(rect.center().x, rect.top()),
            egui::pos2(rect.center().x, rect.bottom()),
        ],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette_owned = state.palette();
    let palette = &palette_owned;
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

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }

    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    // Ctrl+Enter executes the active mode (even when focus is inside the code/JSON editor).
    let hotkey_run = ui.input_mut(|i| {
        i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
            || i.consume_key(egui::Modifiers::CTRL, egui::Key::Enter)
    });

    let mut cancel_run = false;
    let mut trigger_run = false;

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        let running = st.pending.is_some();
        let live_ms = st.started_at.map(|t| t.elapsed().as_millis() as u64);

        ui.horizontal(|ui| {
            if underline_tab(ui, palette, "代码执行", st.mode == RunnerMode::CodeRunner).clicked()
            {
                st.mode = RunnerMode::CodeRunner;
            }
            if underline_tab(
                ui,
                palette,
                "通用模块调用",
                st.mode == RunnerMode::ModuleInvoke,
            )
            .clicked()
            {
                st.mode = RunnerMode::ModuleInvoke;
            }

            toolbar_inline_divider(ui, palette);

            match st.mode {
                RunnerMode::CodeRunner => {
                    egui::ComboBox::from_id_salt(("cr_lang", shell_id))
                        .selected_text(&st.language)
                        .width(88.0)
                        .show_ui(ui, |ui| {
                            let langs: &[&str] = if is_dotnet {
                                &["csharp", "json", "text"]
                            } else {
                                &["java", "javascript", "csharp", "json", "text"]
                            };
                            for l in langs {
                                ui.selectable_value(&mut st.language, l.to_string(), *l);
                            }
                        });
                    ui.label(
                        RichText::new("方法:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut st.method)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(68.0)
                            .vertical_align(egui::Align::Center),
                    );
                    ui.label(
                        RichText::new("入口:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut st.class_name)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(115.0)
                            .vertical_align(egui::Align::Center)
                            .hint_text("入口类（.class 必填）"),
                    );
                    if secondary_button(ui, palette, "加载文件").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            match std::fs::read(&path) {
                                Ok(bytes) => {
                                    let fname = path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("payload")
                                        .to_string();
                                    let is_binary =
                                        bytes.contains(&0) || std::str::from_utf8(&bytes).is_err();
                                    if is_binary {
                                        let is_class = bytes.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]);
                                        let is_jar = bytes.starts_with(b"PK");
                                        if is_class {
                                            if let Some(cls_name) =
                                                crate::ui::workbench::runtime_tools::class_name_from_class_bytes(&bytes)
                                            {
                                                st.class_name = cls_name;
                                            }
                                            if st.method.trim().is_empty() {
                                                st.method = "run".to_string();
                                            }
                                        }
                                        st.loaded_file_name = Some(fname.clone());
                                        st.loaded_byte_len = bytes.len();
                                        st.loaded_bytes_b64 = Some(
                                            base64::engine::general_purpose::STANDARD
                                                .encode(&bytes),
                                        );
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
                                Err(e) => st.error = Some(format!("读取本地文件失败: {e}")),
                            }
                        }
                    }
                }
                RunnerMode::ModuleInvoke => {
                    ui.label(
                        RichText::new("模块:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        ui.add(
                            egui::TextEdit::singleline(&mut st.module_name)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(132.0)
                                .vertical_align(egui::Align::Center)
                                .hint_text("输入或选择模块"),
                        );
                        ui.menu_button(
                            RichText::new("▼")
                                .size(metrics::FONT_SM)
                                .color(palette.text_primary),
                            |ui| {
                                ui.set_min_width(165.0);
                                ui.label(
                                    RichText::new("内置模块列表")
                                        .font(theme::semibold_font_for(ui, metrics::FONT_XS))
                                        .color(palette.text_muted),
                                );
                                egui::ScrollArea::vertical()
                                    .id_salt(("code_runner_scroll", shell_id))
                                    .max_height(260.0)
                                    .show(ui, |ui| {
                                        for m in modules {
                                            let selected = st.module_name == *m;
                                            if ui
                                                .selectable_label(
                                                    selected,
                                                    RichText::new(*m)
                                                        .font(FontId::monospace(metrics::FONT_SM))
                                                        .color(if selected {
                                                            palette.accent_text
                                                        } else {
                                                            palette.text_primary
                                                        }),
                                                )
                                                .clicked()
                                            {
                                                st.module_name = (*m).to_string();
                                                ui.close_menu();
                                            }
                                        }
                                    });
                            },
                        );
                    });
                    ui.label(
                        RichText::new("方法:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut st.module_method)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(105.0)
                            .vertical_align(egui::Align::Center)
                            .hint_text("handle / basic"),
                    );
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                if ui
                    .add_enabled_ui(!running, |ui| {
                        primary_button(ui, palette, "执行 (Ctrl+Enter)")
                    })
                    .inner
                    .clicked()
                {
                    trigger_run = true;
                }
                if running {
                    if secondary_button(ui, palette, "取消").clicked() {
                        cancel_run = true;
                    }
                    if let Some(ms) = live_ms {
                        ui.label(
                            RichText::new(format!("{ms} ms"))
                                .monospace()
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    }
                    ui.spinner();
                } else if let Some(ms) = st.last_elapsed_ms {
                    ui.label(
                        RichText::new(format!("{ms} ms"))
                            .monospace()
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                }
            });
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

    // Sleek SUB_BAR_H(26) top binary payload notice strip (leaves snippet completely untouched).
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
            let h = metrics::SUB_BAR_H;
            let pad_y = ((h - metrics::CONTROL_H) * 0.5).round().clamp(1.0, 4.0) as i8;
            let inner_min_h = (h - f32::from(pad_y) * 2.0).max(metrics::CONTROL_H);
            let resp = egui::Frame::NONE
                .fill(palette.accent_soft)
                .inner_margin(Margin::symmetric(8, pad_y))
                .show(ui, |ui| {
                    let avail_w = ui.available_width();
                    if avail_w.is_finite() && avail_w > 0.0 {
                        ui.set_min_width(avail_w);
                    }
                    ui.set_min_height(inner_min_h);
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "已加载二进制载荷: {fname} ({})",
                                format_bytes(byte_len as u64)
                            ))
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.accent_text),
                        );
                        ui.label(
                            RichText::new("执行时将优先发送二进制载荷，代码区保持不变")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ghost_button(ui, palette, "清除", false).clicked() {
                                clear_payload = true;
                            }
                        });
                    });
                });
            let r = resp.response.rect;
            ui.painter().line_segment(
                [
                    egui::pos2(r.left(), r.bottom()),
                    egui::pos2(r.right(), r.bottom()),
                ],
                Stroke::new(metrics::STROKE_UI, palette.divider),
            );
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

    split_two_panes_resizable(
        ui,
        palette,
        SplitPaneSpec::new(
            egui::Id::new(("code_runner_split", shell_id)),
            0.5,
            220.0,
            220.0,
        ),
        state,
        |ui, state, pane_h| {
            ui.push_id(("cr_left", shell_id), |ui| match mode {
                RunnerMode::CodeRunner => {
                    let st = state
                        .workbench_store
                        .get_or_default::<CodeRunnerState>(shell_id);
                    let lang = runner_code_lang(&st.language);
                    let id_salt = format!("cr_code_{shell_id}");
                    numbered_workbench_code_area_with_lang(
                        ui,
                        palette,
                        &id_salt,
                        &mut st.snippet,
                        lang,
                        true,
                        (pane_h - 2.0).max(120.0),
                    );
                }
                RunnerMode::ModuleInvoke => {
                    toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
                        let st = state
                            .workbench_store
                            .get_or_default::<CodeRunnerState>(shell_id);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            ui.label(
                                RichText::new("参数 JSON")
                                    .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                    .color(palette.text_primary),
                            );
                            if ghost_button(ui, palette, "格式化", false).clicked() {
                                match parse_json_object(&st.module_args_json) {
                                    Ok(v) => {
                                        st.module_args_json = pretty_json(&v);
                                        st.error = None;
                                    }
                                    Err(e) => st.error = Some(e),
                                }
                            }
                            if ghost_button(ui, palette, "重置 {}", false).clicked() {
                                st.module_args_json = "{}".to_string();
                            }
                            if ghost_button(ui, palette, "info.basic", false).clicked() {
                                st.module_name = "info".into();
                                st.module_method = "basic".into();
                                st.module_args_json = "{}".into();
                            }
                            if ghost_button(ui, palette, "jvm_process.list", false).clicked() {
                                st.module_name = "jvm_process".into();
                                st.module_method = "list".into();
                                st.module_args_json = "{}".into();
                            }
                        });
                    });
                    let st = state
                        .workbench_store
                        .get_or_default::<CodeRunnerState>(shell_id);
                    let id_salt = format!("mi_json_{shell_id}");
                    numbered_workbench_code_area_with_lang(
                        ui,
                        palette,
                        &id_salt,
                        &mut st.module_args_json,
                        CodeLang::Json,
                        true,
                        (pane_h - metrics::SUB_BAR_H - 2.0).max(120.0),
                    );
                }
            });
        },
        |ui, state, pane_h| {
            ui.push_id(("cr_right", shell_id), |ui| {
                let (mut out, mut err, loading, tid, elapsed_ms, extra_meta) = {
                    let st = state
                        .workbench_store
                        .get_or_default::<CodeRunnerState>(shell_id);
                    let meta = match st.mode {
                        RunnerMode::CodeRunner => {
                            if let Some(fname) = &st.loaded_file_name {
                                Some(format!("载荷: {fname}"))
                            } else {
                                Some(format!("{} · {}", st.language, st.method))
                            }
                        }
                        RunnerMode::ModuleInvoke => {
                            Some(format!("{}.{}", st.module_name, st.module_method))
                        }
                    };
                    (
                        std::mem::take(&mut st.output),
                        st.error.take(),
                        st.pending.is_some(),
                        st.last_task_id.clone(),
                        st.last_elapsed_ms,
                        meta,
                    )
                };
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
                        task_id: tid.as_deref(),
                        max_height: (pane_h - metrics::SUB_BAR_H - 6.0).max(120.0),
                    },
                    elapsed_ms,
                    extra_meta.as_deref(),
                    &mut out,
                    &mut err,
                );
                let st = state
                    .workbench_store
                    .get_or_default::<CodeRunnerState>(shell_id);
                st.output = out;
                st.error = err;
            });
        },
    );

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
