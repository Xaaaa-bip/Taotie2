//! RuntimeTools: JavaToolsTab, JvmChildProcessTab, and CSharpToolsTab with desktop density.

use std::path::{Path, PathBuf};
use std::time::Instant;

use base64::Engine;
use egui::{
    Align, CornerRadius, FontId, Frame, Id, Key, Layout, Margin, Modifiers, RichText, Sense,
    Stroke, Ui, Vec2,
};
use serde_json::{json, Value};

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::components::{
    format_bytes, ghost_button, paint_icon, primary_button, secondary_button, truncate_middle,
    underline_tab, CodeLang, IconKind,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{metrics, Palette};
use crate::ui::workbench::common::{
    build_module_params, extract_task_id, numbered_workbench_code_area_with_lang,
    parse_json_object, pretty_json, render_result_area_with_meta, split_two_panes_resizable,
    take_tab_refresh, workbench_toolbar, ResultAreaSpec, SplitPaneSpec,
};

const JAVA_MODULES: &[&str] = &[
    "info",
    "cmdexec",
    "filemanager",
    "database",
    "coderunner",
    "jvm_process",
    "tcp_proxy",
    "taskmanager",
    "memoryspider",
    "bof",
    "reflective_dll",
    "memshell",
    "screen",
    "portscan",
    "socks5",
    "zip",
    "interactive_shell",
    "avscan",
];

fn java_method_presets(module: &str) -> &'static [&'static str] {
    match module {
        "info" => &["basic", "props", "env", "ping"],
        "cmdexec" => &["exec"],
        "filemanager" | "fileman" => &[
            "list",
            "read",
            "attr",
            "write",
            "mkdir",
            "delete",
            "rename",
            "copy",
            "move",
            "pwd",
            "file_hash",
        ],
        "database" => &["test", "drivers", "databases", "tables", "query", "update"],
        "coderunner" => &["run", "execute", "inject", "classloader"],
        "jvm_process" => &["info", "status", "list", "start", "stop", "kill"],
        "tcp_proxy" => &["list", "connect", "send", "recv", "exchange", "close"],
        "taskmanager" => &["list", "kill"],
        "memoryspider" => &["scan", "info", "list"],
        "bof" => &["info", "inspect", "run"],
        "reflective_dll" => &["info", "run"],
        "memshell" => &["info", "list", "inject", "remove"],
        "screen" => &["info", "capture"],
        "portscan" => &["info", "scan"],
        "socks5" => &["info", "start", "stop", "status", "list"],
        "zip" => &["list", "compress", "extract"],
        "interactive_shell" => &[
            "start",
            "submitLine",
            "poll",
            "interrupt",
            "stop",
            "listSessions",
        ],
        _ => &["basic", "list", "status", "exec"],
    }
}

fn format_json_in_place(raw: &mut String, err_slot: &mut Option<String>) {
    match parse_json_object(raw) {
        Ok(val) => {
            *raw = pretty_json(&val);
            *err_slot = None;
        }
        Err(e) => {
            *err_slot = Some(e);
        }
    }
}

/// L1 lightweight `×` clear button: `text_muted` at rest, `palette.danger` on hover, no fill.
fn compact_clear_x_button(ui: &mut Ui, palette: &Palette, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let fg = if resp.hovered() {
            palette.danger
        } else {
            palette.text_muted
        };
        let galley = ui.fonts(|f| {
            f.layout_no_wrap("×".to_string(), FontId::proportional(metrics::FONT_LG), fg)
        });
        let pos = egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(pos, galley, fg);
    }
    resp.on_hover_text(tip)
}

/// Compact truncated file chip (filename truncated + hover full path + formatted byte size + `×`).
fn render_compact_file_chip(
    ui: &mut Ui,
    palette: &Palette,
    path: &mut String,
    file_size: &mut Option<u64>,
) {
    if path.is_empty() {
        return;
    }
    if file_size.is_none() {
        *file_size = std::fs::metadata(&*path).ok().map(|m| m.len());
    }
    let full_path = path.clone();
    let file_name = Path::new(&full_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(full_path.as_str());
    let max_chars = ((ui.available_width() - 108.0) / 7.5).clamp(10.0, 34.0) as usize;
    let short_name = truncate_middle(file_name, max_chars);

    let mut clear_clicked = false;
    Frame::NONE
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                paint_icon(ui, IconKind::File, 13.0, palette.accent);
                ui.label(
                    RichText::new(short_name)
                        .size(metrics::FONT_SM)
                        .color(palette.text_primary),
                )
                .on_hover_text(&full_path);
                if let Some(sz) = *file_size {
                    ui.label(
                        RichText::new(format_bytes(sz))
                            .monospace()
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_clear_x_button(ui, palette, "清除文件").clicked() {
                        clear_clicked = true;
                    }
                });
            });
        });

    if clear_clicked {
        path.clear();
        *file_size = None;
    }
}

fn left_pane_editor_height(ui: &Ui, pane_top: f32, avail_h: f32) -> f32 {
    let used_h = (ui.cursor().top() - pane_top).max(0.0);
    let avail_rem = ui.available_height();
    let remaining = if avail_rem.is_finite() && avail_rem < avail_h {
        avail_rem
    } else {
        avail_h - 16.0 - used_h
    };
    (remaining - 16.0).max(160.0)
}

fn render_left_config_pane(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: (&str, &str),
    avail_h: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            let inner_h = (avail_h - 16.0).max(1.0);
            ui.set_min_height(inner_h);
            egui::ScrollArea::vertical()
                .id_salt(id_salt)
                .max_height(inner_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    add_contents(ui);
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn render_right_output_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    id_salt: &str,
    title: &str,
    loading: bool,
    task_id: Option<&str>,
    elapsed_ms: Option<u64>,
    extra_meta: Option<&str>,
    avail_h: f32,
    output: &mut String,
    error: &mut Option<String>,
) {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.set_min_height(avail_h.max(1.0));
            let reserve = if error.is_some() { 68.0 } else { 30.0 };
            render_result_area_with_meta(
                ui,
                state,
                ResultAreaSpec {
                    id_salt,
                    title,
                    loading,
                    task_id,
                    max_height: (avail_h - reserve).max(120.0),
                },
                elapsed_ms,
                extra_meta,
                output,
                error,
            );
        });
}

// ---------------------------------------------------------------------------
// JavaToolsTab
// ---------------------------------------------------------------------------

struct JavaToolsState {
    selected_module: String,
    method: String,
    args_json: String,
    output: String,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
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
            last_elapsed_ms: None,
            last_meta: None,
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

    let mut run_plugin: Option<(&'static str, Value, String)> = if refresh_req {
        Some(("java.info", json!({}), "java.info".to_string()))
    } else {
        None
    };
    let mut run_raw_module: Option<(String, Value, String)> = None;
    let mut do_exec_module = false;
    let mut do_cancel = false;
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

    let (loading_now, last_meta_now) = {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        (
            st.pending_plugin.is_some() || st.pending_module.is_some(),
            st.last_meta.clone(),
        )
    };
    let ctrl_enter =
        !loading_now && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));

    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("快捷诊断:")
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            if ui
                .add_enabled_ui(!loading_now, |ui| {
                    ghost_button(
                        ui,
                        &palette,
                        "JVM 属性",
                        last_meta_now.as_deref() == Some("info.props"),
                    )
                    .on_hover_text("采集 JVM 系统属性 (info.props)")
                })
                .inner
                .clicked()
            {
                run_raw_module = Some((
                    "info".into(),
                    build_module_params("props", json!({})),
                    "info.props".into(),
                ));
            }
            if ui
                .add_enabled_ui(!loading_now, |ui| {
                    ghost_button(
                        ui,
                        &palette,
                        "环境变量",
                        last_meta_now.as_deref() == Some("info.env"),
                    )
                    .on_hover_text("采集目标环境变量 (info.env)")
                })
                .inner
                .clicked()
            {
                run_raw_module = Some((
                    "info".into(),
                    build_module_params("env", json!({})),
                    "info.env".into(),
                ));
            }
            if ui
                .add_enabled_ui(!loading_now, |ui| {
                    ghost_button(
                        ui,
                        &palette,
                        "类加载器",
                        last_meta_now.as_deref() == Some("coderunner.classloader"),
                    )
                    .on_hover_text("列出当前 JVM 类加载器 (coderunner.classloader)")
                })
                .inner
                .clicked()
            {
                run_raw_module = Some((
                    "coderunner".into(),
                    build_module_params("classloader", json!({})),
                    "coderunner.classloader".into(),
                ));
            }
            if ui
                .add_enabled_ui(!loading_now, |ui| {
                    ghost_button(
                        ui,
                        &palette,
                        "杀软识别",
                        last_meta_now.as_deref() == Some("avscan.scan"),
                    )
                    .on_hover_text("识别目标常见杀软/EDR 进程 (avscan.scan)")
                })
                .inner
                .clicked()
            {
                run_raw_module = Some((
                    "avscan".into(),
                    build_module_params("scan", json!({})),
                    "avscan.scan".into(),
                ));
            }
            if ui
                .add_enabled_ui(!loading_now, |ui| {
                    ghost_button(
                        ui,
                        &palette,
                        "屏幕截图",
                        last_meta_now.as_deref() == Some("screen.capture"),
                    )
                    .on_hover_text("截取目标桌面并返回 PNG Base64 (screen.capture)")
                })
                .inner
                .clicked()
            {
                run_raw_module = Some((
                    "screen".into(),
                    build_module_params("capture", json!({})),
                    "screen.capture".into(),
                ));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                if ui
                    .add_enabled_ui(!loading_now, |ui| {
                        primary_button(ui, &palette, "执行模块调用 (Ctrl+Enter)")
                            .on_hover_text("执行 Java 模块调用 (Ctrl+Enter)")
                    })
                    .inner
                    .clicked()
                {
                    do_exec_module = true;
                }
                if ui
                    .add_enabled_ui(!loading_now, |ui| {
                        secondary_button(ui, &palette, "拉取 JVM 信息")
                    })
                    .inner
                    .clicked()
                {
                    run_plugin = Some(("java.info", json!({}), "java.info".into()));
                }
                if loading_now {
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
            .get_or_default::<JavaToolsState>(shell_id);
        st.pending_plugin = None;
        st.pending_module = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 Java 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let split_spec =
        SplitPaneSpec::new(Id::new(("java_tools_split", shell_id)), 0.34, 230.0, 260.0);
    split_two_panes_resizable(
        ui,
        &palette,
        split_spec,
        state,
        |ui, state, avail_h| {
            render_left_config_pane(ui, &palette, ("java_cfg_scroll", shell_id), avail_h, |ui| {
                let pane_top = ui.cursor().top();
                let st = state
                    .workbench_store
                    .get_or_default::<JavaToolsState>(shell_id);
                let input_w = (ui.available_width() - 88.0).clamp(110.0, 320.0);

                egui::Grid::new(("java_grid", shell_id))
                    .num_columns(2)
                    .striped(false)
                    .min_col_width(72.0)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("模块名称:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        egui::ComboBox::from_id_salt(("java_mod", shell_id))
                            .selected_text(&st.selected_module)
                            .width(input_w)
                            .show_ui(ui, |ui| {
                                for m in JAVA_MODULES {
                                    ui.selectable_value(
                                        &mut st.selected_module,
                                        (*m).to_string(),
                                        *m,
                                    );
                                }
                            });
                        ui.end_row();

                        ui.label(
                            RichText::new("调用方法:")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut st.method)
                                .font(egui::TextStyle::Monospace)
                                .desired_width(input_w)
                                .vertical_align(Align::Center),
                        );
                        ui.end_row();
                    });

                let presets = java_method_presets(&st.selected_module);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    ui.label(
                        RichText::new("常用方法:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    for preset in presets {
                        if ghost_button(ui, &palette, preset, st.method == *preset).clicked() {
                            st.method = (*preset).to_string();
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("参数 JSON:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_button(ui, &palette, "JSON 格式化", false).clicked() {
                            format_json_in_place(&mut st.args_json, &mut st.error);
                        }
                    });
                });

                let editor_h = left_pane_editor_height(ui, pane_top, avail_h);
                let json_id = format!("java_args_{shell_id}");
                numbered_workbench_code_area_with_lang(
                    ui,
                    &palette,
                    &json_id,
                    &mut st.args_json,
                    CodeLang::Json,
                    true,
                    editor_h,
                );

                if do_exec_module || ctrl_enter {
                    match parse_json_object(&st.args_json) {
                        Ok(args_val) => {
                            st.error = None;
                            let method = st.method.trim().to_string();
                            let meta = format!("{}.{method}", st.selected_module);
                            run_plugin = Some((
                                "java.module",
                                json!({
                                    "module": st.selected_module,
                                    "method": method,
                                    "args": args_val,
                                }),
                                meta,
                            ));
                        }
                        Err(e) => st.error = Some(e),
                    }
                }
            });
        },
        |ui, state, avail_h| {
            let (mut out, mut err, loading, tid, elapsed_ms, meta) = {
                let st = state
                    .workbench_store
                    .get_or_default::<JavaToolsState>(shell_id);
                (
                    std::mem::take(&mut st.output),
                    st.error.take(),
                    st.pending_plugin.is_some() || st.pending_module.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                )
            };
            let id_salt = format!("java_out_{shell_id}");
            render_right_output_pane(
                ui,
                &palette,
                state,
                &id_salt,
                "Java 运行时返回",
                loading,
                tid.as_deref(),
                elapsed_ms,
                meta.as_deref(),
                avail_h,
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

    if let Some((pid, params, meta)) = run_plugin {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        st.last_meta = Some(meta);
        st.started_at = Some(Instant::now());
        st.pending_plugin = Some(backend.execute_plugin(shell_id, pid, params));
    } else if let Some((module, params, meta)) = run_raw_module {
        let st = state
            .workbench_store
            .get_or_default::<JavaToolsState>(shell_id);
        st.last_meta = Some(meta);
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
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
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
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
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
    let mut do_cancel = false;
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

    let loading_now = state
        .workbench_store
        .get_or_default::<JvmProcessState>(shell_id)
        .pending
        .is_some();
    if !loading_now && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
        do_invoke = true;
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        let loading = st.pending.is_some();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("动作预设:")
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            for preset in ["list", "status", "start", "kill"] {
                if ghost_button(ui, &palette, preset, st.method == preset).clicked() {
                    st.method = preset.to_string();
                    if preset == "list" {
                        st.args_json = "{}".to_string();
                        if !loading {
                            do_invoke = true;
                        }
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| {
                        primary_button(ui, &palette, "调用")
                            .on_hover_text("调用 jvm_process (Ctrl+Enter)")
                    })
                    .inner
                    .clicked()
                {
                    do_invoke = true;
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
            .get_or_default::<JvmProcessState>(shell_id);
        st.pending = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 JVM 子进程请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let split_spec = SplitPaneSpec::new(Id::new(("jvm_proc_split", shell_id)), 0.34, 230.0, 260.0);
    split_two_panes_resizable(
        ui,
        &palette,
        split_spec,
        state,
        |ui, state, avail_h| {
            render_left_config_pane(ui, &palette, ("jvm_cfg_scroll", shell_id), avail_h, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<JvmProcessState>(shell_id);
                let loading = st.pending.is_some();
                let input_w = (ui.available_width() - 60.0).clamp(110.0, 320.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("动作:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut st.method)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(input_w)
                            .vertical_align(Align::Center)
                            .hint_text("list / status / start / kill"),
                    );
                    if !loading
                        && (edit.lost_focus() || edit.has_focus())
                        && ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        do_invoke = true;
                        edit.request_focus();
                    }
                });

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("参数 JSON:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ghost_button(ui, &palette, "JSON 格式化", false).clicked() {
                            format_json_in_place(&mut st.args_json, &mut st.error);
                        }
                    });
                });

                let editor_h = (avail_h - 140.0).clamp(120.0, 340.0);
                let json_id = format!("jvm_args_{shell_id}");
                numbered_workbench_code_area_with_lang(
                    ui,
                    &palette,
                    &json_id,
                    &mut st.args_json,
                    CodeLang::Json,
                    true,
                    editor_h,
                );

                if ui
                    .add_enabled_ui(!loading, |ui| {
                        primary_button(ui, &palette, "执行动作")
                            .on_hover_text("调用 jvm_process (Ctrl+Enter)")
                    })
                    .inner
                    .clicked()
                {
                    do_invoke = true;
                }
            });
        },
        |ui, state, avail_h| {
            let (mut out, mut err, loading, tid, elapsed_ms, meta) = {
                let st = state
                    .workbench_store
                    .get_or_default::<JvmProcessState>(shell_id);
                (
                    std::mem::take(&mut st.output),
                    st.error.take(),
                    st.pending.is_some(),
                    st.last_task_id.clone(),
                    st.last_elapsed_ms,
                    st.last_meta.clone(),
                )
            };
            let id_salt = format!("jvm_proc_out_{shell_id}");
            render_right_output_pane(
                ui,
                &palette,
                state,
                &id_salt,
                "JVM 子进程返回结果",
                loading,
                tid.as_deref(),
                elapsed_ms,
                meta.as_deref(),
                avail_h,
                &mut out,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<JvmProcessState>(shell_id);
            st.output = out;
            st.error = err;
        },
    );

    if do_invoke {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        let action = st.method.trim().to_string();
        if action.is_empty() {
            st.error = Some("请输入模块动作".to_string());
        } else {
            match parse_json_object(&st.args_json) {
                Ok(args) => {
                    st.error = None;
                    st.last_meta = Some(format!("jvm_process.{action}"));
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
    pending_plugin: Option<PendingResult<PluginExecuteResponse>>,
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

pub fn render_csharp(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let refresh_req = take_tab_refresh(state, shell_id, WorkbenchTab::CSharpTools);

    let mut run_plugin: Option<(&'static str, Value, String)> = if refresh_req {
        Some(("dotnet.info", json!({}), "dotnet.info".to_string()))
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

    let loading_now = {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        st.pending_plugin.is_some() || st.pending_module.is_some()
    };
    let ctrl_enter =
        !loading_now && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<CSharpToolsState>(shell_id);
        let loading = st.pending_plugin.is_some() || st.pending_module.is_some();
        ui.horizontal(|ui| {
            if underline_tab(
                ui,
                &palette,
                "程序集执行",
                st.sub_mode == CSharpSubMode::Assembly,
            )
            .clicked()
            {
                st.sub_mode = CSharpSubMode::Assembly;
            }
            if underline_tab(
                ui,
                &palette,
                "模块调用",
                st.sub_mode == CSharpSubMode::Module,
            )
            .clicked()
            {
                st.sub_mode = CSharpSubMode::Module;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled_ui(!loading, |ui| {
                        primary_button(ui, &palette, "探测 .NET 信息")
                    })
                    .inner
                    .clicked()
                {
                    run_plugin = Some(("dotnet.info", json!({}), "dotnet.info".into()));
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
            .get_or_default::<CSharpToolsState>(shell_id);
        st.pending_plugin = None;
        st.pending_module = None;
        st.started_at = None;
        state.toast_info("已取消等待当前 .NET 请求");
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let split_spec = SplitPaneSpec::new(
        Id::new(("csharp_tools_split", shell_id)),
        0.34,
        240.0,
        260.0,
    );
    split_two_panes_resizable(
        ui,
        &palette,
        split_spec,
        state,
        |ui, state, avail_h| {
            render_left_config_pane(ui, &palette, ("cs_cfg_scroll", shell_id), avail_h, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<CSharpToolsState>(shell_id);
                let loading = st.pending_plugin.is_some() || st.pending_module.is_some();

                match st.sub_mode {
                    CSharpSubMode::Assembly => {
                        ui.horizontal(|ui| {
                            if secondary_button(ui, &palette, "选择本地 .exe/.dll").clicked() {
                                if let Some(p) = rfd::FileDialog::new()
                                    .add_filter("PE Assembly", &["exe", "dll", "bin"])
                                    .pick_file()
                                {
                                    st.local_file_size =
                                        std::fs::metadata(&p).ok().map(|m| m.len());
                                    st.local_file_path = p.display().to_string();
                                }
                            }
                        });

                        render_compact_file_chip(
                            ui,
                            &palette,
                            &mut st.local_file_path,
                            &mut st.local_file_size,
                        );

                        let input_w = (ui.available_width() - 56.0).clamp(110.0, 320.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("参数:")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut st.command_args)
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width(input_w)
                                    .vertical_align(Align::Center)
                                    .hint_text("例如: -cmd \"whoami\""),
                            );
                        });

                        let exec_clicked = ui
                            .add_enabled_ui(!loading, |ui| {
                                primary_button(ui, &palette, "执行载荷")
                                    .on_hover_text("执行程序集载荷 (Ctrl+Enter)")
                            })
                            .inner
                            .clicked();
                        if exec_clicked || ctrl_enter {
                            let target_path = if !st.local_file_path.is_empty() {
                                Some(PathBuf::from(&st.local_file_path))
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
                                        let meta = format!("peexec · {fname}");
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
                                            meta,
                                        ));
                                    }
                                    Err(e) => st.error = Some(format!("读取程序集失败: {e}")),
                                }
                            } else {
                                st.error = Some("请先选择本地程序集文件 (.exe/.dll)".to_string());
                            }
                        }
                    }
                    CSharpSubMode::Module => {
                        let input_w = (ui.available_width() - 88.0).clamp(110.0, 320.0);
                        egui::Grid::new(("cs_mod_grid", shell_id))
                            .num_columns(2)
                            .striped(false)
                            .min_col_width(72.0)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("模块名称:")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                egui::ComboBox::from_id_salt(("cs_mod", shell_id))
                                    .selected_text(&st.module_name)
                                    .width(input_w)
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
                                            ui.selectable_value(
                                                &mut st.module_name,
                                                m.to_string(),
                                                m,
                                            );
                                        }
                                    });
                                ui.end_row();

                                ui.label(
                                    RichText::new("调用方法:")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.method)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(input_w)
                                        .vertical_align(Align::Center),
                                );
                                ui.end_row();
                            });

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("参数 JSON:")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ghost_button(ui, &palette, "JSON 格式化", false).clicked() {
                                    format_json_in_place(&mut st.extra_args_json, &mut st.error);
                                }
                            });
                        });

                        let editor_h = (avail_h - 190.0).clamp(120.0, 320.0);
                        let json_id = format!("cs_args_{shell_id}");
                        numbered_workbench_code_area_with_lang(
                            ui,
                            &palette,
                            &json_id,
                            &mut st.extra_args_json,
                            CodeLang::Json,
                            true,
                            editor_h,
                        );

                        let mut trigger_plugin = ctrl_enter;
                        let mut trigger_direct = false;
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled_ui(!loading, |ui| {
                                    primary_button(ui, &palette, "调用 dotnet.module")
                                        .on_hover_text("调用 dotnet.module (Ctrl+Enter)")
                                })
                                .inner
                                .clicked()
                            {
                                trigger_plugin = true;
                            }
                            if ui
                                .add_enabled_ui(!loading, |ui| {
                                    secondary_button(ui, &palette, "直接调用")
                                })
                                .inner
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
                                    let meta = format!("dotnet.module · {mod_name}.{method}");
                                    run_plugin = Some((
                                        "dotnet.module",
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
        },
        |ui, state, avail_h| {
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
            let id_salt = format!("cs_out_{shell_id}");
            render_right_output_pane(
                ui,
                &palette,
                state,
                &id_salt,
                ".NET 执行结果",
                loading,
                tid.as_deref(),
                elapsed_ms,
                meta.as_deref(),
                avail_h,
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
