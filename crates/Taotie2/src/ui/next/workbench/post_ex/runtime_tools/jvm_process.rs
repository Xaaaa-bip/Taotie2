//! JVM child-process panel for Java targets (cpui port).

use super::super::*;
use cpui::{Key, Shortcut};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JvmTab {
    List,
    Start,
}

#[derive(Clone, Default)]
struct JvmProcRow {
    pid: String,
    name: String,
    main_class: String,
    state: String,
    is_current: bool,
    isolated_id: String,
}

struct JvmProcessState {
    tab: JvmTab,
    java_path: String,
    main_class: String,
    class_path: String,
    program_args: String,
    workdir: String,
    rows: Vec<JvmProcRow>,
    console: String,
    raw: String,
    show_raw: bool,
    pending: Option<PendingResult<Value>>,
    pending_op: String,
    refresh_after: bool,
    started_at: Option<Instant>,
    last_task_id: Option<String>,
    last_elapsed_ms: Option<u64>,
    last_meta: Option<String>,
    error: Option<String>,
}

impl Default for JvmProcessState {
    fn default() -> Self {
        Self {
            tab: JvmTab::List,
            java_path: String::new(),
            main_class: String::new(),
            class_path: String::new(),
            program_args: String::new(),
            workdir: String::new(),
            rows: Vec::new(),
            console: String::new(),
            raw: String::new(),
            show_raw: false,
            pending: None,
            pending_op: String::new(),
            refresh_after: false,
            started_at: None,
            last_task_id: None,
            last_elapsed_ms: None,
            last_meta: None,
            error: None,
        }
    }
}

fn parse_jvm_process_rows(value: &Value) -> Vec<JvmProcRow> {
    let Some(arr) = value
        .get("processes")
        .or_else(|| value.get("list"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut rows: Vec<JvmProcRow> = Vec::new();
    for p in arr {
        let pid = p
            .get("pid")
            .or_else(|| p.get("processId"))
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .unwrap_or_default();
        let row = JvmProcRow {
            pid: pid.clone(),
            name: p
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            main_class: p
                .get("mainClass")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            state: p
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            is_current: p.get("isCurrent").and_then(Value::as_bool).unwrap_or(false),
            isolated_id: p
                .get("isolatedProcessId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        };
        if let Some(existing) = rows.iter_mut().find(|r| r.pid == pid && !pid.is_empty()) {
            if !row.isolated_id.is_empty() {
                existing.isolated_id = row.isolated_id;
            }
            if existing.main_class.is_empty() && !row.main_class.is_empty() {
                existing.main_class = row.main_class;
            }
            if existing.name.is_empty() && !row.name.is_empty() {
                existing.name = row.name;
            }
        } else {
            rows.push(row);
        }
    }
    rows
}

fn render_jvm_console(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    shell_id: &str,
    height: f32,
) {
    let (loading, tid, elapsed, meta, mut console, mut raw, mut show_raw, mut err) = {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        (
            st.pending.is_some(),
            st.last_task_id.clone(),
            st.last_elapsed_ms,
            st.last_meta.clone(),
            std::mem::take(&mut st.console),
            std::mem::take(&mut st.raw),
            st.show_raw,
            st.error.take(),
        )
    };
    render_console_pane(
        ui,
        palette,
        state,
        &format!("jvm_proc_out_{shell_id}"),
        loading,
        tid.as_deref(),
        elapsed,
        meta.as_deref(),
        height,
        &mut console,
        &mut raw,
        &mut show_raw,
        &mut err,
    );
    let st = state
        .workbench_store
        .get_or_default::<JvmProcessState>(shell_id);
    st.console = console;
    st.raw = raw;
    st.show_raw = show_raw;
    st.error = err;
}

pub fn render_jvm_process(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::JvmChildProcess);

    let mut do_list = force_refresh;
    let mut do_start = false;
    let mut stop_id: Option<String> = None;
    let mut do_cancel = false;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;

    if force_refresh {
        state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id)
            .tab = JvmTab::List;
    }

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
            let op = st.pending_op.clone();
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.last_task_id = extract_task_id(&v);
                    if op == "list" {
                        st.rows = parse_jvm_process_rows(&v);
                    }
                    st.console = format_console_result("jvm_process", &v);
                    st.raw = pretty_json(&v);
                    st.show_raw = false;
                    if op == "stop" {
                        st.refresh_after = true;
                    }
                }
                Err(e) => {
                    let msg = format!("jvm_process 调用失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if st.refresh_after && st.pending.is_none() {
            st.refresh_after = false;
            do_list = true;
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
    if hotkey {
        let (loading, tab) = {
            let st = state
                .workbench_store
                .get_or_default::<JvmProcessState>(shell_id);
            (st.pending.is_some(), st.tab)
        };
        if !loading {
            match tab {
                JvmTab::List => do_list = true,
                JvmTab::Start => do_start = true,
            }
        }
    }

    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        let loading = st.pending.is_some();
        ui.row().fill().items_center().px(10).gap(6).children(|ui| {
            for (tab, label) in [(JvmTab::List, "进程列表"), (JvmTab::Start, "启动子 JVM")] {
                let active = st.tab == tab;
                let btn = if active {
                    ui.button(label).small().primary()
                } else {
                    ui.button(label).small().ghost()
                };
                if btn.clicked() {
                    st.tab = tab;
                }
            }
            ui.spacer();
            if loading {
                if ui.button("取消").outline().small().clicked() {
                    do_cancel = true;
                }
                ui.spinner().size(12);
            } else {
                match st.tab {
                    JvmTab::List => {
                        if ui.button("刷新列表").primary().small().clicked() {
                            do_list = true;
                        }
                    }
                    JvmTab::Start => {
                        if ui
                            .button("启动子 JVM (Ctrl+Enter)")
                            .primary()
                            .small()
                            .clicked()
                        {
                            do_start = true;
                        }
                    }
                }
            }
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

    let tab = state
        .workbench_store
        .get_or_default::<JvmProcessState>(shell_id)
        .tab;
    let console_h = (ui.window_size().1 - 220.0).clamp(180.0, 520.0);
    match tab {
        JvmTab::List => {
            ui.column().fill().px(10).py(8).gap(6).children(|ui| {
                let (show_raw, has_raw, loading, rows) = {
                    let st = state
                        .workbench_store
                        .get_or_default::<JvmProcessState>(shell_id);
                    (
                        st.show_raw,
                        !st.raw.is_empty(),
                        st.pending.is_some(),
                        st.rows.clone(),
                    )
                };
                if show_raw && has_raw {
                    render_jvm_console(ui, &palette, state, shell_id, console_h);
                    return;
                }
                let mut toggle_raw = false;
                let mut refresh_clicked = false;
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text("JVM 进程列表")
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_primary);
                    components::status_badge(
                        ui,
                        format!("{} 个进程", rows.len()),
                        BadgeTone::Accent,
                    );
                    ui.text("当前 JVM、jps 进程与本会话启动的子进程；子进程可直接停止")
                        .text_sm()
                        .text_color(palette.text_muted)
                        .truncate()
                        .w_fill();
                    if has_raw && ui.button("原始 JSON").ghost().small().clicked() {
                        toggle_raw = true;
                    }
                    if ui.button("刷新").outline().small().clicked() {
                        refresh_clicked = true;
                    }
                });
                if let Some(err) = state
                    .workbench_store
                    .get_or_default::<JvmProcessState>(shell_id)
                    .error
                    .clone()
                {
                    let mut close = false;
                    ui.row()
                        .w_fill()
                        .items_center()
                        .px(8)
                        .py(4)
                        .gap(8)
                        .children(|ui| {
                            ui.text(err.as_str()).text_sm().text_color(palette.danger);
                            ui.spacer();
                            if ui.button("关闭").outline().small().clicked() {
                                close = true;
                            }
                        });
                    if close {
                        state
                            .workbench_store
                            .get_or_default::<JvmProcessState>(shell_id)
                            .error = None;
                    }
                }
                if toggle_raw {
                    state
                        .workbench_store
                        .get_or_default::<JvmProcessState>(shell_id)
                        .show_raw = true;
                }
                if refresh_clicked {
                    do_list = true;
                }
                if rows.is_empty() {
                    ui.column().fill().center().gap(6).children(|ui| {
                        if loading {
                            ui.spinner();
                            ui.text("正在获取 JVM 进程列表...")
                                .text_sm()
                                .text_color(palette.text_muted);
                        } else {
                            ui.text("暂无进程数据，点击「刷新列表」获取")
                                .text_sm()
                                .text_color(palette.text_primary);
                        }
                    });
                } else {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(2).children(|ui| {
                            ui.row().w_fill().px(4).gap(8).children(|ui| {
                                for h in ["PID", "名称 / 主类", "状态", "类型", "操作"] {
                                    ui.text(h)
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(palette.text_muted);
                                }
                            });
                            for row in &rows {
                                ui.row()
                                    .w_fill()
                                    .items_center()
                                    .px(4)
                                    .gap(8)
                                    .children(|ui| {
                                        ui.text(row.pid.as_str())
                                            .mono()
                                            .text_sm()
                                            .text_color(palette.text_primary);
                                        let display_name = if row.name.is_empty() {
                                            row.main_class.as_str()
                                        } else {
                                            row.name.as_str()
                                        };
                                        ui.text(if display_name.is_empty() {
                                            "—"
                                        } else {
                                            display_name
                                        })
                                        .mono()
                                        .text_sm()
                                        .text_color(palette.text_primary)
                                        .tooltip(format!(
                                            "{}\n主类: {}",
                                            display_name, row.main_class
                                        ));
                                        let state_label = if row.state.is_empty() {
                                            "unknown"
                                        } else {
                                            row.state.as_str()
                                        };
                                        let tone = if row.state == "running" {
                                            BadgeTone::Success
                                        } else {
                                            BadgeTone::Neutral
                                        };
                                        components::status_badge(ui, state_label, tone);
                                        if row.is_current {
                                            components::status_badge(
                                                ui,
                                                "当前 JVM",
                                                BadgeTone::Accent,
                                            );
                                        } else if !row.isolated_id.is_empty() {
                                            components::status_badge(
                                                ui,
                                                format!("子进程 {}", row.isolated_id),
                                                BadgeTone::Accent,
                                            );
                                        } else {
                                            components::status_badge(
                                                ui,
                                                "jps 进程",
                                                BadgeTone::Neutral,
                                            );
                                        }
                                        if !row.isolated_id.is_empty() {
                                            if ui
                                                .button("停止")
                                                .outline()
                                                .small()
                                                .disabled(loading)
                                                .clicked()
                                            {
                                                stop_id = Some(row.isolated_id.clone());
                                            }
                                        } else {
                                            ui.text("—").muted();
                                        }
                                    });
                            }
                        });
                    });
                }
            });
        }
        JvmTab::Start => {
            {
                let st = state
                    .workbench_store
                    .get_or_default::<JvmProcessState>(shell_id);
                plugin_form_strip(ui, &palette, |ui| {
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        form_label(ui, &palette, "Java 可执行文件:");
                        form_input(ui, &mut st.java_path, 300.0, "留空自动使用目标 JVM 的 java");
                        form_label(ui, &palette, "主类:");
                        form_input(ui, &mut st.main_class, 220.0, "必填，如 com.example.Main");
                    });
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        form_label(ui, &palette, "ClassPath:");
                        form_input(
                            ui,
                            &mut st.class_path,
                            220.0,
                            "可选，如 /tmp/app.jar 或目录",
                        );
                        form_label(ui, &palette, "程序参数:");
                        form_input(ui, &mut st.program_args, 160.0, "空格分隔");
                        form_label(ui, &palette, "工作目录:");
                        form_input(ui, &mut st.workdir, 140.0, "可选");
                    });
                    ui.text(
                        "说明: 在目标上启动一个独立 JVM 子进程（使用目标 JDK/JRE 的 java 运行指定主类）；启动后可在“进程列表”查看 PID 并停止。",
                    )
                    .text_sm()
                    .text_color(palette.text_muted);
                });
            }
            ui.column().fill().px(10).py(8).children(|ui| {
                render_jvm_console(ui, &palette, state, shell_id, console_h);
            });
        }
    }

    if let Some(id) = stop_id {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        if st.pending.is_none() {
            st.error = None;
            st.last_meta = Some(format!("jvm_process.stop · {id}"));
            st.pending_op = "stop".to_string();
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "jvm_process",
                build_module_params("stop", json!({ "isolatedProcessId": id })),
            ));
        }
        return;
    }

    if do_start {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        if st.pending.is_none() {
            let main_class = st.main_class.trim().to_string();
            if main_class.is_empty() {
                st.error = Some("请填写主类（mainClass）".to_string());
            } else {
                let mut args = json!({ "mainClass": main_class });
                if !st.java_path.trim().is_empty() {
                    args["javaPath"] = Value::String(st.java_path.trim().to_string());
                }
                if !st.class_path.trim().is_empty() {
                    args["classPath"] = Value::String(st.class_path.trim().to_string());
                }
                if !st.program_args.trim().is_empty() {
                    args["args"] = Value::String(st.program_args.trim().to_string());
                }
                if !st.workdir.trim().is_empty() {
                    args["workdir"] = Value::String(st.workdir.trim().to_string());
                }
                st.error = None;
                st.last_meta = Some("jvm_process.start".to_string());
                st.pending_op = "start".to_string();
                st.started_at = Some(Instant::now());
                st.pending = Some(backend.invoke_module(
                    shell_id,
                    "jvm_process",
                    build_module_params("start", args),
                ));
            }
        }
    } else if do_list {
        let st = state
            .workbench_store
            .get_or_default::<JvmProcessState>(shell_id);
        if st.pending.is_none() {
            st.error = None;
            st.last_meta = Some("jvm_process.list".to_string());
            st.pending_op = "list".to_string();
            st.started_at = Some(Instant::now());
            st.pending = Some(backend.invoke_module(
                shell_id,
                "jvm_process",
                build_module_params("list", json!({})),
            ));
        }
    }
}
