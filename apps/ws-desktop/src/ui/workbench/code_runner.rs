//! CodeRunnerTab: Dynamic code/script/bytecode runner + generic runtime module invoker.

use std::time::Instant;

use base64::Engine;
use egui::{Margin, RichText, Ui, Vec2};
use serde_json::Value;

use crate::backend::PendingResult;
use crate::ui::components::{
    flat_bar_frame, ghost_button, highlight_code_layout_job, hline, primary_button,
    secondary_button, status_badge, underline_tab, vline, BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::workbench::common::{
    build_module_params, extract_task_id, parse_json_object, pretty_json, render_result_area,
    take_tab_refresh, wb_bordered_panel_frame, workbench_toolbar, ResultAreaSpec,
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
    "jvm_process",
    "memoryspider",
    "tcp_proxy",
    "taskmanager_linux",
    "taskmanager_win_x64",
    "taskmanager_win_x86",
    "taskmanager",
    "bof_x64",
    "bof_x86",
    "reflective_dll_x64",
    "reflective_dll_x86",
    "memshell",
];

struct CodeRunnerState {
    mode: RunnerMode,
    language: String,
    method: String,
    class_name: String,
    snippet: String,
    loaded_file_name: Option<String>,
    loaded_bytes_b64: Option<String>,
    module_name: String,
    module_method: String,
    module_args_json: String,
    output: String,
    last_task_id: Option<String>,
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
            snippet: "// 输入代码或加载本地字节码/脚本\nSystem.out.println(\"ws-next\");\n"
                .to_string(),
            loaded_file_name: None,
            loaded_bytes_b64: None,
            module_name: "info".to_string(),
            module_method: "basic".to_string(),
            module_args_json: "{}".to_string(),
            output: String::new(),
            last_task_id: None,
            error: None,
            started_at: None,
            pending: None,
        }
    }
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let _ = take_tab_refresh(state, shell_id, WorkbenchTab::CodeRunner);

    let mut run_req: Option<(String, Value)> = None;
    let mut toast_err: Option<String> = None;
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

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        ui.horizontal(|ui| {
            if underline_tab(ui, &palette, "代码执行", st.mode == RunnerMode::CodeRunner).clicked()
            {
                st.mode = RunnerMode::CodeRunner;
            }
            if underline_tab(
                ui,
                &palette,
                "通用模块调用",
                st.mode == RunnerMode::ModuleInvoke,
            )
            .clicked()
            {
                st.mode = RunnerMode::ModuleInvoke;
            }
        });
    });

    let mode = state
        .workbench_store
        .get_or_default::<CodeRunnerState>(shell_id)
        .mode;

    match mode {
        RunnerMode::CodeRunner => {
            workbench_toolbar(ui, &palette, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<CodeRunnerState>(shell_id);
                let running = st.pending.is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("语言:").size(12.0).color(palette.text_muted));
                    egui::ComboBox::from_id_salt(("cr_lang", shell_id))
                        .selected_text(&st.language)
                        .width(105.0)
                        .show_ui(ui, |ui| {
                            for l in ["java", "javascript", "csharp", "json", "text"] {
                                ui.selectable_value(&mut st.language, l.to_string(), l);
                            }
                        });
                    ui.label(RichText::new("方法:").size(12.0).color(palette.text_muted));
                    ui.add(egui::TextEdit::singleline(&mut st.method).desired_width(85.0));
                    ui.label(
                        RichText::new("类名/入口:")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut st.class_name)
                            .desired_width(145.0)
                            .hint_text("可选入口类"),
                    );
                    if secondary_button(ui, &palette, "加载本地文件").clicked() {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            match std::fs::read(&path) {
                                Ok(bytes) => {
                                    let fname = path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("payload")
                                        .to_string();
                                    st.loaded_file_name = Some(fname.clone());
                                    st.loaded_bytes_b64 = Some(
                                        base64::engine::general_purpose::STANDARD.encode(&bytes),
                                    );
                                    if let Ok(text) = String::from_utf8(bytes) {
                                        st.snippet = text;
                                    } else {
                                        st.snippet = format!(
                                            "[已加载二进制文件: {fname}, Base64 长度 {}]",
                                            st.loaded_bytes_b64
                                                .as_ref()
                                                .map(String::len)
                                                .unwrap_or(0)
                                        );
                                    }
                                }
                                Err(e) => st.error = Some(format!("读取本地文件失败: {e}")),
                            }
                        }
                    }
                    if let Some(fname) = &st.loaded_file_name {
                        status_badge(ui, &palette, fname, BadgeTone::Info);
                        if ghost_button(ui, &palette, "清除", false).clicked() {
                            st.loaded_file_name = None;
                            st.loaded_bytes_b64 = None;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled_ui(!running, |ui| primary_button(ui, &palette, "执行"))
                            .inner
                            .clicked()
                        {
                            let mut args = serde_json::Map::new();
                            args.insert("language".into(), Value::String(st.language.clone()));
                            if !st.class_name.trim().is_empty() {
                                args.insert(
                                    "className".into(),
                                    Value::String(st.class_name.trim().to_string()),
                                );
                            }
                            if let Some(b64) = &st.loaded_bytes_b64 {
                                args.insert("classBytes".into(), Value::String(b64.clone()));
                                args.insert("bytes".into(), Value::String(b64.clone()));
                            } else {
                                args.insert("code".into(), Value::String(st.snippet.clone()));
                            }
                            run_req = Some((
                                "coderunner".to_string(),
                                build_module_params(&st.method, Value::Object(args)),
                            ));
                        }
                        if running {
                            ui.spinner();
                        }
                    });
                });
            });

            let split_h = ui.available_height().max(260.0);
            let total_w = ui.available_width().max(480.0);
            let left_w = ((total_w - 1.0) * 0.5).floor().max(220.0);
            ui.allocate_ui_with_layout(
                Vec2::new(total_w, split_h),
                egui::Layout::left_to_right(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, split_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.push_id(("cr_left", shell_id), |ui| {
                                flat_bar_frame(&palette)
                                    .inner_margin(Margin::symmetric(10, 5))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.label(
                                            RichText::new("代码 / 载荷")
                                                .size(12.5)
                                                .strong()
                                                .color(palette.text_primary),
                                        );
                                    });
                                hline(ui, &palette);
                                let st = state
                                    .workbench_store
                                    .get_or_default::<CodeRunnerState>(shell_id);
                                let ed_h = (ui.available_height() - 16.0).max(160.0);
                                let lang = st.language.clone();
                                wb_bordered_panel_frame(&palette, palette.code_bg)
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt(("cr_code_scroll", shell_id))
                                            .min_scrolled_height(ed_h)
                                            .max_height(ed_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                let mut layouter =
                                                    |ui: &egui::Ui, s: &str, wrap_w: f32| {
                                                        let job = highlight_code_layout_job(
                                                            &palette, s, &lang, wrap_w, 12.5,
                                                        );
                                                        ui.fonts(|f| f.layout_job(job))
                                                    };
                                                ui.add_sized(
                                                    egui::vec2(ui.available_width(), ed_h - 4.0),
                                                    egui::TextEdit::multiline(&mut st.snippet)
                                                        .font(egui::TextStyle::Monospace)
                                                        .text_color(palette.code_fg)
                                                        .frame(false)
                                                        .layouter(&mut layouter),
                                                );
                                            });
                                    });
                            });
                        },
                    );

                    vline(ui, &palette);

                    let right_w = ui.available_width().max(220.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, split_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.push_id(("cr_right", shell_id), |ui| {
                                let (mut out, mut err, loading, tid) = {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<CodeRunnerState>(shell_id);
                                    (
                                        std::mem::take(&mut st.output),
                                        st.error.take(),
                                        st.pending.is_some(),
                                        st.last_task_id.clone(),
                                    )
                                };
                                let id_salt = format!("cr_out_{shell_id}");
                                render_result_area(
                                    ui,
                                    state,
                                    ResultAreaSpec {
                                        id_salt: &id_salt,
                                        title: "执行输出",
                                        loading,
                                        task_id: tid.as_deref(),
                                        max_height: (split_h - 32.0).max(180.0),
                                    },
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
                },
            );
        }
        RunnerMode::ModuleInvoke => {
            workbench_toolbar(ui, &palette, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<CodeRunnerState>(shell_id);
                let running = st.pending.is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("模块:").size(12.0).color(palette.text_muted));
                    egui::ComboBox::from_id_salt(("cr_mod_pick", shell_id))
                        .selected_text(&st.module_name)
                        .width(165.0)
                        .show_ui(ui, |ui| {
                            for m in KNOWN_MODULES {
                                ui.selectable_value(&mut st.module_name, (*m).to_string(), *m);
                            }
                        });
                    ui.add(
                        egui::TextEdit::singleline(&mut st.module_name)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(135.0)
                            .hint_text("自定义模块名"),
                    );
                    ui.label(RichText::new("方法:").size(12.0).color(palette.text_muted));
                    ui.add(
                        egui::TextEdit::singleline(&mut st.module_method)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(115.0)
                            .hint_text("handle / basic"),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled_ui(!running, |ui| primary_button(ui, &palette, "调用模块"))
                            .inner
                            .clicked()
                        {
                            match parse_json_object(&st.module_args_json) {
                                Ok(args_val) => {
                                    st.error = None;
                                    run_req = Some((
                                        st.module_name.trim().to_string(),
                                        build_module_params(&st.module_method, args_val),
                                    ));
                                }
                                Err(e) => st.error = Some(e),
                            }
                        }
                        if running {
                            ui.spinner();
                        }
                    });
                });
            });

            let split_h = ui.available_height().max(260.0);
            let total_w = ui.available_width().max(480.0);
            let left_w = ((total_w - 1.0) * 0.5).floor().max(220.0);
            ui.allocate_ui_with_layout(
                Vec2::new(total_w, split_h),
                egui::Layout::left_to_right(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, split_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.push_id(("mi_left", shell_id), |ui| {
                                flat_bar_frame(&palette)
                                    .inner_margin(Margin::symmetric(10, 5))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                        let st = state
                                            .workbench_store
                                            .get_or_default::<CodeRunnerState>(shell_id);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new("参数 JSON 对象")
                                                    .size(12.5)
                                                    .strong()
                                                    .color(palette.text_primary),
                                            );
                                            if ghost_button(ui, &palette, "重置 {}", false)
                                                .clicked()
                                            {
                                                st.module_args_json = "{}".to_string();
                                            }
                                            if ghost_button(ui, &palette, "info.basic", false)
                                                .clicked()
                                            {
                                                st.module_name = "info".into();
                                                st.module_method = "basic".into();
                                                st.module_args_json = "{}".into();
                                            }
                                            if ghost_button(ui, &palette, "jvm_process.list", false)
                                                .clicked()
                                            {
                                                st.module_name = "jvm_process".into();
                                                st.module_method = "list".into();
                                                st.module_args_json = "{}".into();
                                            }
                                        });
                                    });
                                hline(ui, &palette);
                                let st = state
                                    .workbench_store
                                    .get_or_default::<CodeRunnerState>(shell_id);
                                let ed_h = (ui.available_height() - 16.0).max(160.0);
                                wb_bordered_panel_frame(&palette, palette.code_bg)
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .id_salt(("mi_json_scroll", shell_id))
                                            .min_scrolled_height(ed_h)
                                            .max_height(ed_h)
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                let mut layouter =
                                                    |ui: &egui::Ui, s: &str, wrap_w: f32| {
                                                        let job = highlight_code_layout_job(
                                                            &palette, s, "json", wrap_w, 12.5,
                                                        );
                                                        ui.fonts(|f| f.layout_job(job))
                                                    };
                                                ui.add_sized(
                                                    egui::vec2(ui.available_width(), ed_h - 4.0),
                                                    egui::TextEdit::multiline(
                                                        &mut st.module_args_json,
                                                    )
                                                    .font(egui::TextStyle::Monospace)
                                                    .text_color(palette.code_fg)
                                                    .frame(false)
                                                    .layouter(&mut layouter),
                                                );
                                            });
                                    });
                            });
                        },
                    );

                    vline(ui, &palette);

                    let right_w = ui.available_width().max(220.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, split_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.push_id(("mi_right", shell_id), |ui| {
                                let (mut out, mut err, loading, tid) = {
                                    let st = state
                                        .workbench_store
                                        .get_or_default::<CodeRunnerState>(shell_id);
                                    (
                                        std::mem::take(&mut st.output),
                                        st.error.take(),
                                        st.pending.is_some(),
                                        st.last_task_id.clone(),
                                    )
                                };
                                let id_salt = format!("mi_out_{shell_id}");
                                render_result_area(
                                    ui,
                                    state,
                                    ResultAreaSpec {
                                        id_salt: &id_salt,
                                        title: "调用结果",
                                        loading,
                                        task_id: tid.as_deref(),
                                        max_height: (split_h - 32.0).max(180.0),
                                    },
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
                },
            );
        }
    }

    if let Some((module, params)) = run_req {
        let st = state
            .workbench_store
            .get_or_default::<CodeRunnerState>(shell_id);
        st.started_at = Some(Instant::now());
        st.pending = Some(backend.invoke_module(shell_id, module, params));
    }
}
