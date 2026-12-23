//! NetworkTab: Structured Netstat DataView + TCP Port Scan + TCP Port Probe.

use std::time::Instant;

use egui::{RichText, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use serde_json::json;

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::components::{
    code_block, copy_to_clipboard, error_banner, ghost_button, hline, primary_button,
    secondary_button, status_badge, underline_tab, BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::workbench::common::{
    extract_task_id, pretty_json, render_result_area, take_tab_refresh, wb_empty_table_hint,
    wb_header_cell, wb_table_cell_bg, workbench_table_frame, workbench_toolbar, ResultAreaSpec,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum NetSubMode {
    #[default]
    Netstat,
    PortScan,
    TcpProbe,
}

struct NetworkState {
    initialized: bool,
    sub_mode: NetSubMode,
    netstat_text: String,
    netstat_filter: String,
    selected_row: Option<usize>,
    raw_netstat: bool,
    scan_host: String,
    scan_ports: String,
    scan_timeout_ms: u64,
    probe_host: String,
    probe_port: u16,
    probe_timeout_ms: u64,
    plugin_output: String,
    last_task_id: Option<String>,
    error: Option<String>,
    netstat_started_at: Option<Instant>,
    plugin_started_at: Option<Instant>,
    pending_netstat: Option<PendingResult<String>>,
    pending_plugin: Option<PendingResult<PluginExecuteResponse>>,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self {
            initialized: false,
            sub_mode: NetSubMode::Netstat,
            netstat_text: String::new(),
            netstat_filter: String::new(),
            selected_row: None,
            raw_netstat: false,
            scan_host: "127.0.0.1".to_string(),
            scan_ports: "21,22,80,443,3306,6379,8080-8090".to_string(),
            scan_timeout_ms: 500,
            probe_host: "127.0.0.1".to_string(),
            probe_port: 80,
            probe_timeout_ms: 3000,
            plugin_output: String::new(),
            last_task_id: None,
            error: None,
            netstat_started_at: None,
            plugin_started_at: None,
            pending_netstat: None,
            pending_plugin: None,
        }
    }
}

/// Parse Windows `netstat` / Linux `ss` / `netstat` text lines into `[Proto, Local, Remote, State]`.
pub fn parse_netstat_rows(raw: &str) -> Vec<[String; 4]> {
    let mut rows = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 3 {
            continue;
        }
        let proto = cols[0].to_ascii_uppercase();
        if !matches!(
            proto.as_str(),
            "TCP" | "TCP6" | "TCPV6" | "UDP" | "UDP6" | "UDPV6" | "RAW"
        ) {
            continue;
        }
        if proto.starts_with("UDP") {
            let (local, remote, status) =
                if cols.len() >= 5 && cols[1].chars().all(|c| c.is_ascii_digit()) {
                    (cols[3], cols[4], cols.get(5).copied().unwrap_or("-"))
                } else {
                    (cols[1], cols[2], cols.get(3).copied().unwrap_or("-"))
                };
            rows.push([
                cols[0].to_string(),
                local.to_string(),
                remote.to_string(),
                status.to_string(),
            ]);
            continue;
        }
        // Linux netstat (`tcp 0 0 0.0.0.0:80 0.0.0.0:* LISTEN`) vs Windows (`TCP 0.0.0.0:80 0.0.0.0:0 LISTENING`)
        if cols.len() >= 6
            && cols[1].chars().all(|c| c.is_ascii_digit())
            && cols[2].chars().all(|c| c.is_ascii_digit())
        {
            rows.push([
                cols[0].to_string(),
                cols[3].to_string(),
                cols[4].to_string(),
                cols[5].to_string(),
            ]);
        } else if cols.len() >= 4 {
            rows.push([
                cols[0].to_string(),
                cols[1].to_string(),
                cols[2].to_string(),
                cols[3].to_string(),
            ]);
        }
    }
    rows
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Network);

    let mut do_netstat = force_refresh;
    let mut do_scan = false;
    let mut do_probe = false;

    let is_online = matches!(
        state.shell_states.get(shell_id),
        Some(TargetConnState::Online { .. })
    );
    let _ = is_online;
    let mut cancel_netstat = false;

    {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            if is_online {
                do_netstat = true;
            }
        }
    }

    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;
    {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_netstat) {
            let ms = st
                .netstat_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(text) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.netstat_text = text;
                    st.error = None;
                }
                Err(e) => {
                    let msg = format!("获取网络状态失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_plugin) {
            let ms = st
                .plugin_started_at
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
                    st.plugin_output = pretty_json(&resp.result);
                }
                Err(e) => {
                    let msg = format!("网络探测执行失败: {e}");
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

    // Mode bar
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        ui.horizontal(|ui| {
            if underline_tab(ui, &palette, "网络连接", st.sub_mode == NetSubMode::Netstat).clicked()
            {
                st.sub_mode = NetSubMode::Netstat;
            }
            if underline_tab(
                ui,
                &palette,
                "TCP 端口扫描",
                st.sub_mode == NetSubMode::PortScan,
            )
            .clicked()
            {
                st.sub_mode = NetSubMode::PortScan;
            }
            if underline_tab(
                ui,
                &palette,
                "TCP 端口探测",
                st.sub_mode == NetSubMode::TcpProbe,
            )
            .clicked()
            {
                st.sub_mode = NetSubMode::TcpProbe;
            }
        });
    });

    let sub_mode = state
        .workbench_store
        .get_or_default::<NetworkState>(shell_id)
        .sub_mode;

    match sub_mode {
        NetSubMode::Netstat => {
            let mut copied_netstat = false;
            let parsed_rows = {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                parse_netstat_rows(&st.netstat_text)
            };
            workbench_toolbar(ui, &palette, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                let loading = st.pending_netstat.is_some();
                let q = st.netstat_filter.trim().to_ascii_lowercase();
                let match_cnt = parsed_rows
                    .iter()
                    .filter(|r| {
                        q.is_empty() || r.iter().any(|c| c.to_ascii_lowercase().contains(&q))
                    })
                    .count();

                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut st.netstat_filter)
                            .desired_width(220.0)
                            .hint_text("过滤协议 / 地址 / 状态..."),
                    );
                    if !st.netstat_filter.is_empty()
                        && ghost_button(ui, &palette, "×", false)
                            .on_hover_text("清除过滤")
                            .clicked()
                    {
                        st.netstat_filter.clear();
                    }
                    if !parsed_rows.is_empty() {
                        ui.label(
                            RichText::new(format!("连接数: {match_cnt} / {}", parsed_rows.len()))
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                    }
                    ui.checkbox(&mut st.raw_netstat, "原文视图");
                    if !st.netstat_text.is_empty()
                        && secondary_button(ui, &palette, "复制结果").clicked()
                    {
                        copy_to_clipboard(ui.ctx(), &st.netstat_text);
                        copied_netstat = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(4.0);
                        if ui
                            .add_enabled_ui(!loading, |ui| {
                                primary_button(ui, &palette, "扫描网络连接")
                            })
                            .inner
                            .clicked()
                        {
                            do_netstat = true;
                        }
                        if loading {
                            if secondary_button(ui, &palette, "取消").clicked() {
                                cancel_netstat = true;
                            }
                            ui.spinner();
                        }
                    });
                });
            });
            if cancel_netstat {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                st.pending_netstat = None;
                st.netstat_started_at = None;
            }
            if copied_netstat {
                state.toast_info("已复制到剪贴板");
            }

            let err_copy = state
                .workbench_store
                .get::<NetworkState>(shell_id)
                .and_then(|s| s.error.clone());
            if let Some(err) = err_copy {
                if error_banner(ui, &palette, &err) {
                    state
                        .workbench_store
                        .get_or_default::<NetworkState>(shell_id)
                        .error = None;
                }
                hline(ui, &palette);
            }

            let (raw_text, filter_str, raw_mode, loading_now, selected_row) = {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                (
                    st.netstat_text.clone(),
                    st.netstat_filter.trim().to_ascii_lowercase(),
                    st.raw_netstat,
                    st.pending_netstat.is_some(),
                    st.selected_row,
                )
            };

            if raw_text.trim().is_empty() {
                workbench_table_frame(&palette).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    TableBuilder::new(ui)
                        .id_salt(("netstat_empty_tbl", shell_id))
                        .striped(false)
                        .min_scrolled_height(32.0)
                        .max_scroll_height(32.0)
                        .column(Column::initial(86.0))
                        .column(Column::remainder().at_least(180.0))
                        .column(Column::remainder().at_least(180.0))
                        .column(Column::initial(136.0))
                        .header(30.0, |mut header| {
                            for h in ["协议", "本地地址", "远端地址", "状态"] {
                                header.col(|ui| {
                                    wb_header_cell(ui, &palette, h, false, 0.0);
                                });
                            }
                        })
                        .body(|_| {});
                    if loading_now {
                        ui.add_space(28.0);
                        ui.horizontal(|ui| {
                            let pad = ((ui.available_width() - 240.0) * 0.5).max(16.0);
                            ui.add_space(pad);
                            ui.spinner();
                            ui.label(
                                RichText::new("正在采集远端网络连接...")
                                    .size(12.5)
                                    .color(palette.text_muted),
                            );
                            if secondary_button(ui, &palette, "取消").clicked() {
                                let st = state
                                    .workbench_store
                                    .get_or_default::<NetworkState>(shell_id);
                                st.pending_netstat = None;
                                st.netstat_started_at = None;
                            }
                        });
                    } else {
                        wb_empty_table_hint(
                            ui,
                            &palette,
                            "暂无网络连接数据 — 点击上方「扫描网络连接」采集监听端口与连接表",
                        );
                    }
                });
            } else if !raw_mode && !parsed_rows.is_empty() {
                let filtered_rows: Vec<&[String; 4]> = parsed_rows
                    .iter()
                    .filter(|r| {
                        filter_str.is_empty()
                            || r.iter()
                                .any(|c| c.to_ascii_lowercase().contains(&filter_str))
                    })
                    .collect();

                let avail_h = ui.available_height().max(200.0);
                let tbl_h = if filtered_rows.is_empty() {
                    32.0
                } else {
                    (avail_h - 10.0).max(160.0)
                };
                let mut next_selected_row: Option<usize> = None;
                let mut copy_cell_req: Option<String> = None;
                workbench_table_frame(&palette).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    TableBuilder::new(ui)
                        .id_salt(("netstat_tbl", shell_id))
                        .striped(false)
                        .resizable(true)
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .min_scrolled_height(tbl_h)
                        .max_scroll_height(tbl_h)
                        .column(Column::initial(86.0))
                        .column(Column::remainder().at_least(180.0))
                        .column(Column::remainder().at_least(180.0))
                        .column(Column::initial(136.0))
                        .header(30.0, |mut header| {
                            for h in ["协议", "本地地址", "远端地址", "状态"] {
                                header.col(|ui| {
                                    wb_header_cell(ui, &palette, h, false, 0.0);
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(28.0, filtered_rows.len(), |mut row| {
                                let row_idx = row.index();
                                let r = filtered_rows[row_idx];
                                let is_sel = selected_row == Some(row_idx);

                                let mut bind_row = |resp: egui::Response| {
                                    if resp.clicked() {
                                        next_selected_row = Some(row_idx);
                                    }
                                    resp.context_menu(|ui| {
                                        if ui.button("复制本地地址").clicked() {
                                            copy_cell_req = Some(r[1].clone());
                                            ui.close_menu();
                                        }
                                        if ui.button("复制远端地址").clicked() {
                                            copy_cell_req = Some(r[2].clone());
                                            ui.close_menu();
                                        }
                                        if ui.button("复制整行").clicked() {
                                            copy_cell_req = Some(r.join("  "));
                                            ui.close_menu();
                                        }
                                    });
                                };

                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("ns_p", shell_id, row_idx)),
                                        is_sel,
                                        true,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&r[0]).monospace().size(11.5),
                                        )
                                        .selectable(false),
                                    );
                                    bind_row(resp);
                                });
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("ns_l", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&r[1]).monospace().size(11.5),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    )
                                    .on_hover_text(&r[1]);
                                    bind_row(resp);
                                });
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("ns_r", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&r[2]).monospace().size(11.5),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    )
                                    .on_hover_text(&r[2]);
                                    bind_row(resp);
                                });
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("ns_s", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    let st_up = r[3].to_ascii_uppercase();
                                    let col = if st_up == "LISTEN" || st_up == "LISTENING" {
                                        palette.accent
                                    } else if st_up == "ESTABLISHED" {
                                        palette.success
                                    } else {
                                        palette.text_muted
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&r[3]).monospace().size(11.5).color(col),
                                        )
                                        .selectable(false),
                                    );
                                    bind_row(resp);
                                });
                            });
                        });
                    if filtered_rows.is_empty() {
                        wb_empty_table_hint(ui, &palette, "当前过滤条件下无匹配的网络连接");
                    }
                });
                if let Some(sel) = next_selected_row {
                    state
                        .workbench_store
                        .get_or_default::<NetworkState>(shell_id)
                        .selected_row = Some(sel);
                }
                if let Some(txt) = copy_cell_req {
                    copy_to_clipboard(ui.ctx(), &txt);
                    state.toast_info("已复制到剪贴板");
                }
            } else {
                let filtered_text = if filter_str.is_empty() {
                    raw_text
                } else {
                    raw_text
                        .lines()
                        .filter(|l| l.to_ascii_lowercase().contains(&filter_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                code_block(
                    ui,
                    &palette,
                    &format!("netstat_{shell_id}"),
                    Some("网络连接列表"),
                    &filtered_text,
                    ui.available_height().max(220.0),
                );
            }
        }
        NetSubMode::PortScan => {
            workbench_toolbar(ui, &palette, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                let loading = st.pending_plugin.is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("主机:").size(12.0).color(palette.text_muted));
                    ui.add(egui::TextEdit::singleline(&mut st.scan_host).desired_width(145.0));
                    ui.label(
                        RichText::new("端口范围:")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut st.scan_ports)
                            .desired_width(220.0)
                            .hint_text("80,443,8000-8010"),
                    );
                    ui.label(RichText::new("超时:").size(12.0).color(palette.text_muted));
                    ui.add(egui::DragValue::new(&mut st.scan_timeout_ms).range(50..=10000));
                    ui.label(RichText::new("ms").size(12.0).color(palette.text_muted));
                    if ui
                        .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "开始扫描"))
                        .inner
                        .clicked()
                    {
                        do_scan = true;
                    }
                    if loading {
                        ui.spinner();
                    }
                    status_badge(ui, &palette, "tcp_proxy", BadgeTone::Neutral);
                });
            });
            let (mut out, mut err, loading, tid) = {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                (
                    std::mem::take(&mut st.plugin_output),
                    st.error.take(),
                    st.pending_plugin.is_some(),
                    st.last_task_id.clone(),
                )
            };
            let id_salt = format!("port_scan_out_{shell_id}");
            render_result_area(
                ui,
                state,
                ResultAreaSpec {
                    id_salt: &id_salt,
                    title: "端口扫描结果",
                    loading,
                    task_id: tid.as_deref(),
                    max_height: ui.available_height().max(220.0) - 36.0,
                },
                &mut out,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<NetworkState>(shell_id);
            st.plugin_output = out;
            st.error = err;
        }
        NetSubMode::TcpProbe => {
            workbench_toolbar(ui, &palette, |ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                let loading = st.pending_plugin.is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("主机:").size(12.0).color(palette.text_muted));
                    ui.add(egui::TextEdit::singleline(&mut st.probe_host).desired_width(170.0));
                    ui.label(RichText::new("端口:").size(12.0).color(palette.text_muted));
                    ui.add(egui::DragValue::new(&mut st.probe_port).range(1..=65535));
                    ui.label(RichText::new("超时:").size(12.0).color(palette.text_muted));
                    ui.add(egui::DragValue::new(&mut st.probe_timeout_ms).range(100..=30000));
                    ui.label(RichText::new("ms").size(12.0).color(palette.text_muted));
                    if ui
                        .add_enabled_ui(!loading, |ui| primary_button(ui, &palette, "探测端口"))
                        .inner
                        .clicked()
                    {
                        do_probe = true;
                    }
                    if loading {
                        ui.spinner();
                    }
                });
            });
            let (mut out, mut err, loading, tid) = {
                let st = state
                    .workbench_store
                    .get_or_default::<NetworkState>(shell_id);
                (
                    std::mem::take(&mut st.plugin_output),
                    st.error.take(),
                    st.pending_plugin.is_some(),
                    st.last_task_id.clone(),
                )
            };
            let id_salt = format!("tcp_probe_out_{shell_id}");
            render_result_area(
                ui,
                state,
                ResultAreaSpec {
                    id_salt: &id_salt,
                    title: "探测结果",
                    loading,
                    task_id: tid.as_deref(),
                    max_height: ui.available_height().max(220.0) - 36.0,
                },
                &mut out,
                &mut err,
            );
            let st = state
                .workbench_store
                .get_or_default::<NetworkState>(shell_id);
            st.plugin_output = out;
            st.error = err;
        }
    }

    if do_netstat {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        if st.pending_netstat.is_none() {
            st.netstat_started_at = Some(Instant::now());
            st.pending_netstat = Some(backend.shell_netstat(shell_id));
        }
    }
    if do_scan {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        st.plugin_started_at = Some(Instant::now());
        st.pending_plugin = Some(backend.execute_plugin(
            shell_id,
            "network.port_scan",
            json!({
                "host": st.scan_host.trim(),
                "ports": st.scan_ports.trim(),
                "timeout_ms": st.scan_timeout_ms,
            }),
        ));
    }
    if do_probe {
        let st = state
            .workbench_store
            .get_or_default::<NetworkState>(shell_id);
        st.plugin_started_at = Some(Instant::now());
        st.pending_plugin = Some(backend.execute_plugin(
            shell_id,
            "network.tcp_probe",
            json!({
                "host": st.probe_host.trim(),
                "port": st.probe_port,
                "timeout_ms": st.probe_timeout_ms,
            }),
        ));
    }
}
