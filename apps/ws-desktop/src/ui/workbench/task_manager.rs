//! TaskManagerTab: Remote host process list, filtering, kill action, and raw JSON view.

use std::time::Instant;

use egui::{RichText, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::{json, Value};

use crate::backend::{PendingResult, RuntimeKind};
use crate::ui::components::{
    code_block, copy_to_clipboard, danger_button, error_banner, ghost_button, hline,
    primary_button, secondary_button,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::workbench::common::{
    build_module_params, pretty_json, take_tab_refresh, wb_empty_table_hint, wb_header_cell,
    wb_table_cell_bg, workbench_table_frame, workbench_toolbar,
};

#[derive(Debug, Clone)]
pub struct ProcessRow {
    pub pid: String,
    pub ppid: String,
    pub name: String,
    pub user: String,
    #[allow(dead_code)]
    pub detail: String,
}

struct TaskManagerState {
    initialized: bool,
    user_picked_module: bool,
    module_name: String,
    filter_text: String,
    raw_mode: bool,
    processes: Vec<ProcessRow>,
    selected_pid: Option<String>,
    raw_output: String,
    error: Option<String>,
    list_started_at: Option<Instant>,
    kill_started_at: Option<Instant>,
    pending_list: Option<PendingResult<Value>>,
    pending_kill: Option<PendingResult<Value>>,
}

impl Default for TaskManagerState {
    fn default() -> Self {
        Self {
            initialized: false,
            user_picked_module: false,
            module_name: "process_list".to_string(),
            filter_text: String::new(),
            raw_mode: false,
            processes: Vec::new(),
            selected_pid: None,
            raw_output: String::new(),
            error: None,
            list_started_at: None,
            kill_started_at: None,
            pending_list: None,
            pending_kill: None,
        }
    }
}

pub fn parse_processes(val: &Value) -> Vec<ProcessRow> {
    let arr = val
        .as_array()
        .or_else(|| val.get("processes").and_then(Value::as_array))
        .or_else(|| val.get("data").and_then(Value::as_array))
        .or_else(|| val.get("list").and_then(Value::as_array))
        .or_else(|| val.get("items").and_then(Value::as_array));

    let Some(items) = arr else {
        return Vec::new();
    };
    items
        .iter()
        .map(|item| {
            let scalar = |keys: &[&str]| -> String {
                for key in keys {
                    if let Some(v) = item.get(*key) {
                        let txt = match v {
                            Value::String(s) => s.trim().to_string(),
                            Value::Null => String::new(),
                            other => other.to_string(),
                        };
                        if !txt.is_empty() {
                            return txt;
                        }
                    }
                }
                "-".to_string()
            };
            let text = |keys: &[&str]| -> String {
                for key in keys {
                    if let Some(s) = item.get(*key).and_then(Value::as_str) {
                        if !s.trim().is_empty() {
                            return s.to_string();
                        }
                    }
                }
                String::new()
            };
            let pid = scalar(&["pid", "PID", "processId", "process_id", "id"]);
            let ppid = scalar(&[
                "ppid",
                "PPID",
                "parentPid",
                "parent_pid",
                "parentProcessId",
                "parentProcessID",
                "ParentProcessId",
            ]);
            let name = {
                let n = text(&["name", "comm", "processName", "ProcessName", "imageName"]);
                if n.is_empty() {
                    "-".to_string()
                } else {
                    n
                }
            };
            let user = {
                let u = text(&["user", "owner", "userName", "username", "Owner"]);
                if u.is_empty() {
                    "-".to_string()
                } else {
                    u
                }
            };
            let detail = text(&[
                "cmd",
                "cmdline",
                "commandLine",
                "CommandLine",
                "command",
                "args",
                "path",
            ]);
            ProcessRow {
                pid,
                ppid,
                name,
                user,
                detail,
            }
        })
        .collect()
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let runtime = state.find_shell(shell_id).map(|s| s.runtime);
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::TaskManager);

    let mut do_refresh = force_refresh;
    let mut kill_pid: Option<String> = None;

    // The bundled `taskmanager` runtime module auto-detects Windows/Linux on the target.
    let java_default = "taskmanager";

    {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            st.module_name = match runtime {
                Some(RuntimeKind::NetFramework | RuntimeKind::NetCore) => "taskmanager".to_string(),
                Some(RuntimeKind::Java) => java_default.to_string(),
                _ => "process_list".to_string(),
            };
            do_refresh = true;
        } else if !st.user_picked_module
            && runtime == Some(RuntimeKind::Java)
            && st.module_name != java_default
        {
            st.module_name = java_default.to_string();
            st.error = None;
            do_refresh = true;
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;
    {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_list) {
            let ms = st
                .list_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.raw_output = pretty_json(&v);
                    st.processes = parse_processes(&v);
                }
                Err(e) => {
                    let msg = if e.to_string().contains("stream too short for header") {
                        format!(
                            "拉取进程列表失败: {e}（提示：当前服务端可能处于 Mini 模式或未搭载该平台进程模块，可切换模块重试）"
                        )
                    } else {
                        format!("拉取进程列表失败: {e}")
                    };
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_kill) {
            let ms = st
                .kill_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(v) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.raw_output = pretty_json(&v);
                    toast_ok = Some("已发送结束进程请求".to_string());
                    do_refresh = true;
                }
                Err(e) => toast_err = Some(format!("结束进程失败: {e}")),
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }

    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let mut copy_json_toast = false;
    let mut cancel_list = false;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        let loading = st.pending_list.is_some();
        ui.horizontal(|ui| {
            ui.label(RichText::new("模块:").size(12.0).color(palette.text_muted));
            egui::ComboBox::from_id_salt(("tm_module", shell_id))
                .selected_text(&st.module_name)
                .width(155.0)
                .show_ui(ui, |ui| {
                    for m in [
                        "taskmanager_linux",
                        "taskmanager_win_x64",
                        "taskmanager_win_x86",
                        "taskmanager",
                        "process_list",
                    ] {
                        if ui
                            .selectable_value(&mut st.module_name, m.to_string(), m)
                            .changed()
                        {
                            st.user_picked_module = true;
                        }
                    }
                });
            ui.label(RichText::new("过滤:").size(12.0).color(palette.text_muted));
            ui.add(
                egui::TextEdit::singleline(&mut st.filter_text)
                    .desired_width(170.0)
                    .hint_text("PID / 名称 / 用户..."),
            );
            if !st.filter_text.is_empty()
                && ghost_button(ui, &palette, "×", false)
                    .on_hover_text("清除过滤")
                    .clicked()
            {
                st.filter_text.clear();
            }
            ui.checkbox(&mut st.raw_mode, "原始 JSON");
            ui.label(
                RichText::new(format!("共 {} 个进程", st.processes.len()))
                    .size(11.5)
                    .color(palette.text_muted),
            );
            if !st.raw_output.is_empty() && secondary_button(ui, &palette, "复制 JSON").clicked()
            {
                copy_to_clipboard(ui.ctx(), &st.raw_output);
                copy_json_toast = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                if ui
                    .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "刷新进程"))
                    .inner
                    .clicked()
                {
                    do_refresh = true;
                }
                if loading {
                    if secondary_button(ui, &palette, "取消").clicked() {
                        cancel_list = true;
                    }
                    ui.spinner();
                }
            });
        });
    });
    if cancel_list {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        st.pending_list = None;
        st.list_started_at = None;
    }
    if copy_json_toast {
        state.toast_info("已复制到剪贴板");
    }

    let err_copy = state
        .workbench_store
        .get::<TaskManagerState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    let (raw_mode, raw_out, rows, q, selected_pid, loading_now) = {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        (
            st.raw_mode,
            st.raw_output.clone(),
            st.processes.clone(),
            st.filter_text.trim().to_ascii_lowercase(),
            st.selected_pid.clone(),
            st.pending_list.is_some(),
        )
    };

    if (raw_mode || rows.is_empty()) && !raw_out.is_empty() {
        code_block(
            ui,
            &palette,
            &format!("tm_raw_{shell_id}"),
            Some("进程返回结果"),
            &raw_out,
            ui.available_height().max(240.0) - 36.0,
        );
    } else {
        let filtered: Vec<&ProcessRow> = rows
            .iter()
            .filter(|r| {
                q.is_empty()
                    || r.pid.to_ascii_lowercase().contains(&q)
                    || r.name.to_ascii_lowercase().contains(&q)
                    || r.user.to_ascii_lowercase().contains(&q)
            })
            .collect();

        let mut next_selected_pid: Option<String> = None;
        let mut copy_text_req: Option<String> = None;
        workbench_table_frame(&palette).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let avail_h = ui.available_height().max(220.0);
            let tbl_h = if filtered.is_empty() { 32.0 } else { avail_h };
            TableBuilder::new(ui)
                .id_salt(("tm_table_v2", shell_id))
                .striped(false)
                .resizable(true)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .min_scrolled_height(tbl_h)
                .max_scroll_height(tbl_h)
                .column(Column::initial(76.0).at_least(56.0))
                .column(Column::initial(76.0).at_least(56.0))
                .column(Column::remainder().at_least(160.0))
                .column(Column::initial(230.0).at_least(140.0))
                .column(Column::initial(76.0).at_least(64.0))
                .header(30.0, |mut header| {
                    for h in ["PID", "PPID", "进程名", "用户", "操作"] {
                        header.col(|ui| {
                            let right_pid = h == "PID" || h == "PPID";
                            wb_header_cell(
                                ui,
                                &palette,
                                h,
                                right_pid,
                                if right_pid { 10.0 } else { 0.0 },
                            );
                        });
                    }
                })
                .body(|body| {
                    body.rows(28.0, filtered.len(), |mut row| {
                        let row_idx = row.index();
                        let proc_item = filtered[row_idx];
                        let is_sel = selected_pid.as_deref() == Some(proc_item.pid.as_str());

                        let mut bind_interact = |resp: egui::Response| {
                            if resp.clicked() {
                                next_selected_pid = Some(proc_item.pid.clone());
                            }
                            resp.context_menu(|ui| {
                                if ui.button("复制 PID").clicked() {
                                    copy_text_req = Some(proc_item.pid.clone());
                                    ui.close_menu();
                                }
                                if ui.button("复制进程名").clicked() {
                                    copy_text_req = Some(proc_item.name.clone());
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button("结束进程").clicked() {
                                    kill_pid = Some(proc_item.pid.clone());
                                    ui.close_menu();
                                }
                            });
                        };

                        row.col(|ui| {
                            let resp = wb_table_cell_bg(
                                ui,
                                &palette,
                                egui::Id::new(("tm_pid", shell_id, row_idx)),
                                is_sel,
                                true,
                                row_idx,
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(10.0);
                                    ui.add(
                                        egui::Label::new(RichText::new(&proc_item.pid).monospace())
                                            .selectable(false),
                                    );
                                },
                            );
                            bind_interact(resp);
                        });
                        row.col(|ui| {
                            let resp = wb_table_cell_bg(
                                ui,
                                &palette,
                                egui::Id::new(("tm_ppid", shell_id, row_idx)),
                                is_sel,
                                false,
                                row_idx,
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add_space(10.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&proc_item.ppid)
                                                .monospace()
                                                .color(palette.text_muted),
                                        )
                                        .selectable(false),
                                    );
                                },
                            );
                            bind_interact(resp);
                        });
                        row.col(|ui| {
                            let resp = wb_table_cell_bg(
                                ui,
                                &palette,
                                egui::Id::new(("tm_name", shell_id, row_idx)),
                                is_sel,
                                false,
                                row_idx,
                            );
                            ui.add_space(8.0);
                            ui.add(
                                egui::Label::new(&proc_item.name)
                                    .truncate()
                                    .selectable(false),
                            )
                            .on_hover_text(&proc_item.name);
                            bind_interact(resp);
                        });
                        row.col(|ui| {
                            let resp = wb_table_cell_bg(
                                ui,
                                &palette,
                                egui::Id::new(("tm_user", shell_id, row_idx)),
                                is_sel,
                                false,
                                row_idx,
                            );
                            ui.add_space(8.0);
                            ui.add(
                                egui::Label::new(&proc_item.user)
                                    .truncate()
                                    .selectable(false),
                            )
                            .on_hover_text(&proc_item.user);
                            bind_interact(resp);
                        });
                        let mut row_kill = false;
                        row.col(|ui| {
                            let resp = wb_table_cell_bg(
                                ui,
                                &palette,
                                egui::Id::new(("tm_op", shell_id, row_idx)),
                                is_sel,
                                false,
                                row_idx,
                            );
                            ui.add_space(6.0);
                            if danger_button(ui, &palette, "结束").clicked() {
                                row_kill = true;
                            }
                            bind_interact(resp);
                        });
                        if row_kill {
                            kill_pid = Some(proc_item.pid.clone());
                        }
                    });
                });
            if filtered.is_empty() {
                if loading_now {
                    ui.add_space(28.0);
                    ui.horizontal(|ui| {
                        let pad = ((ui.available_width() - 220.0) * 0.5).max(16.0);
                        ui.add_space(pad);
                        ui.spinner();
                        ui.label(
                            RichText::new("正在采集远端进程列表...")
                                .size(12.5)
                                .color(palette.text_muted),
                        );
                        if secondary_button(ui, &palette, "取消").clicked() {
                            let st = state
                                .workbench_store
                                .get_or_default::<TaskManagerState>(shell_id);
                            st.pending_list = None;
                            st.list_started_at = None;
                        }
                    });
                } else if rows.is_empty() {
                    wb_empty_table_hint(
                        ui,
                        &palette,
                        "暂无进程数据 — 点击上方「刷新进程」获取目标主机进程列表",
                    );
                } else {
                    wb_empty_table_hint(ui, &palette, "当前过滤条件下无匹配进程");
                }
            }
        });
        if let Some(pid) = next_selected_pid {
            state
                .workbench_store
                .get_or_default::<TaskManagerState>(shell_id)
                .selected_pid = Some(pid);
        }
        if let Some(txt) = copy_text_req {
            copy_to_clipboard(ui.ctx(), &txt);
            state.toast_info("已复制到剪贴板");
        }
    }

    if do_refresh {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        let mod_name = st.module_name.clone();
        let params = if mod_name == "process_list" {
            json!({})
        } else {
            build_module_params("list", json!({}))
        };
        st.list_started_at = Some(Instant::now());
        st.pending_list = Some(backend.invoke_module(shell_id, mod_name, params));
    }

    if let Some(pid) = kill_pid {
        let st = state
            .workbench_store
            .get_or_default::<TaskManagerState>(shell_id);
        let mod_name = st.module_name.clone();
        let params = build_module_params("kill", json!({ "pid": pid }));
        st.kill_started_at = Some(Instant::now());
        st.pending_kill = Some(backend.invoke_module(shell_id, mod_name, params));
    }
}
