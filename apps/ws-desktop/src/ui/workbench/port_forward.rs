//! PortForwardTab: Dedicated port forwarding rules + embedded Tunnel Logs table.

use std::time::{Duration, Instant};

use egui::{Frame, Margin, RichText, Ui, Vec2};
use egui_extras::{Column, TableBuilder};

use crate::backend::{CreateTunnelInput, PendingResult, TunnelLogEntry, TunnelRecord};
use crate::ui::components::{
    copy_to_clipboard, danger_button, error_banner, flat_bar_frame, format_bytes, ghost_button,
    hline, primary_button, secondary_button, status_badge, BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::workbench::common::{
    format_endpoint, format_ms_datetime, parse_host_port, status_tone, take_tab_refresh,
    wb_empty_table_hint, wb_header_cell, wb_table_cell_bg, workbench_table_frame,
    workbench_toolbar,
};

struct PortForwardState {
    initialized: bool,
    kind: String,
    listen_addr: String,
    target_addr: String,
    remark: String,
    auto_refresh: bool,
    selected_log_tunnel_id: String,
    last_refresh: Instant,
    forwards: Vec<TunnelRecord>,
    selected_id: Option<String>,
    logs: Vec<TunnelLogEntry>,
    error: Option<String>,
    pending_list: Option<PendingResult<Vec<TunnelRecord>>>,
    pending_logs: Option<PendingResult<Vec<TunnelLogEntry>>>,
    action_started_at: Option<Instant>,
    pending_create: Option<PendingResult<TunnelRecord>>,
    pending_action: Option<PendingResult<TunnelRecord>>,
    pending_delete: Option<PendingResult<()>>,
}

impl Default for PortForwardState {
    fn default() -> Self {
        Self {
            initialized: false,
            kind: "local_forward".to_string(),
            listen_addr: "127.0.0.1:18080".to_string(),
            target_addr: "127.0.0.1:8080".to_string(),
            remark: String::new(),
            auto_refresh: true,
            selected_log_tunnel_id: String::new(),
            last_refresh: Instant::now(),
            forwards: Vec::new(),
            selected_id: None,
            logs: Vec::new(),
            error: None,
            pending_list: None,
            pending_logs: None,
            action_started_at: None,
            pending_create: None,
            pending_action: None,
            pending_delete: None,
        }
    }
}

fn is_forward_kind(kind: &str) -> bool {
    !kind.eq_ignore_ascii_case("socks5")
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::PortForward);

    let mut do_refresh = force_refresh;
    let mut do_refresh_logs = force_refresh;
    let mut do_create = false;
    let mut start_id: Option<String> = None;
    let mut stop_id: Option<String> = None;
    let mut delete_id: Option<String> = None;

    {
        let st = state
            .workbench_store
            .get_or_default::<PortForwardState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            do_refresh = true;
            do_refresh_logs = true;
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;
    {
        let st = state
            .workbench_store
            .get_or_default::<PortForwardState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_list) {
            match res {
                Ok(list) => {
                    st.forwards = list
                        .into_iter()
                        .filter(|t| is_forward_kind(&t.kind))
                        .collect();
                    st.error = None;
                }
                Err(e) => {
                    let msg = format!("刷新端口转发失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(Ok(logs)) = PendingResult::poll_slot(&mut st.pending_logs) {
            st.logs = logs;
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_create) {
            let ms = st
                .action_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(rec) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.remark.clear();
                    toast_ok = Some(format!("端口转发已启动: {}", rec.id));
                    do_refresh = true;
                    do_refresh_logs = true;
                }
                Err(e) => {
                    let msg = format!("创建端口转发失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_action) {
            let ms = st
                .action_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(rec) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    toast_ok = Some(format!("转发 {} 状态: {}", rec.id, rec.status));
                    do_refresh = true;
                    do_refresh_logs = true;
                }
                Err(e) => toast_err = Some(format!("操作失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_delete) {
            match res {
                Ok(()) => {
                    toast_ok = Some("端口转发规则已删除".to_string());
                    do_refresh = true;
                    do_refresh_logs = true;
                }
                Err(e) => toast_err = Some(format!("删除失败: {e}")),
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

    // Create toolbar
    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<PortForwardState>(shell_id);
        let creating = st.pending_create.is_some();
        let active = st
            .forwards
            .iter()
            .filter(|f| {
                f.status.eq_ignore_ascii_case("active") || f.status.eq_ignore_ascii_case("running")
            })
            .count();

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("方向:").size(12.0).color(palette.text_muted));
            egui::ComboBox::from_id_salt(("pf_kind", shell_id))
                .selected_text(if st.kind == "remote_forward" {
                    "远端转发"
                } else {
                    "本地转发"
                })
                .width(96.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut st.kind, "local_forward".to_string(), "本地转发");
                    ui.selectable_value(&mut st.kind, "remote_forward".to_string(), "远端转发");
                });
            ui.label(
                RichText::new("本地监听 *:")
                    .size(12.0)
                    .color(palette.text_muted),
            );
            ui.add(
                egui::TextEdit::singleline(&mut st.listen_addr)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(145.0)
                    .hint_text("127.0.0.1:18080"),
            );
            ui.label(
                RichText::new("远端目标 *:")
                    .size(12.0)
                    .color(palette.text_muted),
            );
            ui.add(
                egui::TextEdit::singleline(&mut st.target_addr)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(145.0)
                    .hint_text("127.0.0.1:8080"),
            );
            ui.label(RichText::new("备注:").size(12.0).color(palette.text_muted));
            ui.add(
                egui::TextEdit::singleline(&mut st.remark)
                    .desired_width(110.0)
                    .hint_text("可选备注"),
            );
            if ui
                .add_enabled_ui(!creating, |ui| primary_button(ui, &palette, "添加并启动"))
                .inner
                .clicked()
            {
                do_create = true;
            }
            if creating {
                ui.spinner();
            }
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            status_badge(
                ui,
                &palette,
                &format!("活跃 {active} / 总计 {}", st.forwards.len()),
                if active > 0 {
                    BadgeTone::Success
                } else {
                    BadgeTone::Neutral
                },
            );
            ui.checkbox(&mut st.auto_refresh, "5 秒自动刷新");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, &palette, "刷新").clicked() {
                    do_refresh = true;
                    do_refresh_logs = true;
                }
            });
        });
    });

    let err_copy = state
        .workbench_store
        .get::<PortForwardState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<PortForwardState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    let avail_h = ui.available_height().max(280.0);
    let logs_h = (avail_h * 0.42).max(160.0);

    let forwards = state
        .workbench_store
        .get_or_default::<PortForwardState>(shell_id)
        .forwards
        .clone();

    // Lower panel anchored to bottom before CentralPanel fills remaining height cleanly
    egui::TopBottomPanel::bottom(egui::Id::new(("pf_logs_panel", shell_id)))
        .exact_height(logs_h)
        .show_separator_line(false)
        .frame(Frame::NONE.fill(palette.bg_base).inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            hline(ui, &palette);
            let st = state
                .workbench_store
                .get_or_default::<PortForwardState>(shell_id);
            flat_bar_frame(&palette)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("转发日志")
                                .size(12.5)
                                .strong()
                                .color(palette.text_primary),
                        );
                        let sel_label = if st.selected_log_tunnel_id.is_empty() {
                            "全部转发".to_string()
                        } else {
                            st.selected_log_tunnel_id.clone()
                        };
                        egui::ComboBox::from_id_salt(("pf_log_filter", shell_id))
                            .selected_text(sel_label)
                            .width(190.0)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_label(
                                        st.selected_log_tunnel_id.is_empty(),
                                        "全部转发",
                                    )
                                    .clicked()
                                {
                                    st.selected_log_tunnel_id.clear();
                                    do_refresh_logs = true;
                                }
                                for fw in &forwards {
                                    let lbl = format!(
                                        "{} ({}:{})",
                                        fw.id, fw.listen_host, fw.listen_port
                                    );
                                    if ui
                                        .selectable_label(st.selected_log_tunnel_id == fw.id, lbl)
                                        .clicked()
                                    {
                                        st.selected_log_tunnel_id = fw.id.clone();
                                        do_refresh_logs = true;
                                    }
                                }
                            });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, &palette, "刷新日志").clicked() {
                                do_refresh_logs = true;
                            }
                            if st.pending_logs.is_some() {
                                ui.spinner();
                            }
                        });
                    });
                });
            hline(ui, &palette);

            let logs_ref = state
                .workbench_store
                .get_or_default::<PortForwardState>(shell_id)
                .logs
                .clone();
            if logs_ref.is_empty() {
                ui.spacing_mut().item_spacing.x = 0.0;
                TableBuilder::new(ui)
                    .id_salt(("pf_logs_empty_tbl", shell_id))
                    .striped(false)
                    .max_scroll_height(30.0)
                    .column(Column::initial(140.0))
                    .column(Column::initial(100.0))
                    .column(Column::initial(64.0))
                    .column(Column::remainder().at_least(200.0))
                    .header(26.0, |mut header| {
                        for h in ["时间", "隧道编号", "级别", "日志消息"] {
                            header.col(|ui| {
                                wb_header_cell(ui, &palette, h, false, 0.0);
                            });
                        }
                    })
                    .body(|_| {});
                wb_empty_table_hint(
                    ui,
                    &palette,
                    "暂无转发日志 — 启动或命中端口转发规则后连接记录将在此展示",
                );
            } else {
                ui.spacing_mut().item_spacing.x = 0.0;
                TableBuilder::new(ui)
                    .id_salt(("pf_logs_tbl", shell_id))
                    .striped(true)
                    .resizable(true)
                    .max_scroll_height((logs_h - 42.0).max(90.0))
                    .column(Column::initial(140.0))
                    .column(Column::initial(100.0))
                    .column(Column::initial(64.0))
                    .column(Column::remainder().at_least(200.0))
                    .header(24.0, |mut header| {
                        for h in ["时间", "隧道编号", "级别", "日志消息"] {
                            header.col(|ui| {
                                wb_header_cell(ui, &palette, h, false, 0.0);
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(22.0, logs_ref.len(), |mut row| {
                            let l = &logs_ref[row.index()];
                            row.col(|ui| {
                                ui.label(
                                    RichText::new(format_ms_datetime(l.ts_ms))
                                        .monospace()
                                        .size(11.0),
                                );
                            });
                            row.col(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&l.tunnel_id).monospace().size(11.0),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&l.tunnel_id);
                            });
                            row.col(|ui| {
                                status_badge(ui, &palette, &l.level, status_tone(&l.level));
                            });
                            row.col(|ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(&l.message).size(11.5))
                                        .truncate(),
                                )
                                .on_hover_text(&l.message);
                            });
                        });
                    });
            }
        });

    let selected_id = state
        .workbench_store
        .get::<PortForwardState>(shell_id)
        .and_then(|s| s.selected_id.clone());
    let mut next_selected: Option<String> = None;
    let mut copy_req: Option<String> = None;

    egui::CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(palette.bg_surface)
                .inner_margin(Margin::ZERO),
        )
        .show_inside(ui, |ui| {
            let table_h = if forwards.is_empty() {
                32.0
            } else {
                ui.available_height().max(140.0)
            };
            workbench_table_frame(&palette).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                TableBuilder::new(ui)
                    .id_salt(("pf_table", shell_id))
                    .striped(false)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .min_scrolled_height(table_h)
                    .max_scroll_height(table_h)
                    .column(Column::initial(80.0))
                    .column(Column::initial(140.0))
                    .column(Column::initial(140.0))
                    .column(Column::initial(72.0))
                    .column(Column::initial(115.0))
                    .column(Column::initial(135.0))
                    .column(Column::remainder().at_least(80.0))
                    .column(Column::initial(164.0))
                    .header(30.0, |mut header| {
                        for h in [
                            "编号",
                            "本地监听",
                            "远端目标",
                            "状态",
                            "收发流量",
                            "创建时间",
                            "备注",
                            "操作",
                        ] {
                            header.col(|ui| {
                                wb_header_cell(ui, &palette, h, false, 0.0);
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(28.0, forwards.len(), |mut row| {
                            let row_idx = row.index();
                            let item = &forwards[row_idx];
                            let is_sel = selected_id.as_deref() == Some(item.id.as_str());
                            let active = item.status.eq_ignore_ascii_case("active")
                                || item.status.eq_ignore_ascii_case("running");
                            let listen_ep = format_endpoint(&item.listen_host, item.listen_port);
                            let target_ep = format_endpoint(&item.target_host, item.target_port);

                            let mut bind_row = |resp: egui::Response| {
                                if resp.clicked() {
                                    next_selected = Some(item.id.clone());
                                }
                                resp.context_menu(|ui| {
                                    if ui.button("复制本地监听").clicked() {
                                        copy_req = Some(listen_ep.clone());
                                        ui.close_menu();
                                    }
                                    if ui.button("复制远端目标").clicked() {
                                        copy_req = Some(target_ep.clone());
                                        ui.close_menu();
                                    }
                                    if ui.button("筛选此转发日志").clicked() {
                                        state
                                            .workbench_store
                                            .get_or_default::<PortForwardState>(shell_id)
                                            .selected_log_tunnel_id = item.id.clone();
                                        do_refresh_logs = true;
                                        ui.close_menu();
                                    }
                                    ui.separator();
                                    if active {
                                        if ui.button("停止转发").clicked() {
                                            stop_id = Some(item.id.clone());
                                            ui.close_menu();
                                        }
                                    } else if ui.button("启动转发").clicked() {
                                        start_id = Some(item.id.clone());
                                        ui.close_menu();
                                    }
                                    if ui.button("删除规则").clicked() {
                                        delete_id = Some(item.id.clone());
                                        ui.close_menu();
                                    }
                                });
                            };

                            row.col(|ui| {
                                let resp = wb_table_cell_bg(
                                    ui,
                                    &palette,
                                    egui::Id::new(("pf_id", shell_id, row_idx)),
                                    is_sel,
                                    true,
                                    row_idx,
                                );
                                ui.add_space(8.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&item.id).monospace().size(11.5),
                                    )
                                    .truncate()
                                    .selectable(false),
                                )
                                .on_hover_text(&item.id);
                                bind_row(resp);
                            });
                            row.col(|ui| {
                                let resp = wb_table_cell_bg(
                                    ui,
                                    &palette,
                                    egui::Id::new(("pf_l", shell_id, row_idx)),
                                    is_sel,
                                    false,
                                    row_idx,
                                );
                                ui.add_space(8.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&listen_ep).monospace().size(11.5),
                                    )
                                    .truncate()
                                    .selectable(false),
                                )
                                .on_hover_text(&listen_ep);
                                bind_row(resp);
                            });
                            row.col(|ui| {
                                let resp = wb_table_cell_bg(
                                    ui,
                                    &palette,
                                    egui::Id::new(("pf_t", shell_id, row_idx)),
                                    is_sel,
                                    false,
                                    row_idx,
                                );
                                ui.add_space(8.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&target_ep).monospace().size(11.5),
                                    )
                                    .truncate()
                                    .selectable(false),
                                )
                                .on_hover_text(&target_ep);
                                bind_row(resp);
                            });
                            row.col(|ui| {
                                let resp = wb_table_cell_bg(
                                    ui,
                                    &palette,
                                    egui::Id::new(("pf_s", shell_id, row_idx)),
                                    is_sel,
                                    false,
                                    row_idx,
                                );
                                ui.add_space(8.0);
                                status_badge(ui, &palette, &item.status, status_tone(&item.status));
                                bind_row(resp);
                            });
                            row.col(|ui| {
                                let resp = wb_table_cell_bg(
                                    ui,
                                    &palette,
                                    egui::Id::new(("pf_tr", shell_id, row_idx)),
                                    is_sel,
                                    false,
                                    row_idx,
                                );
                                ui.add_space(8.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{} / {}",
                                            format_bytes(item.bytes_rx),
                                            format_bytes(item.bytes_tx)
                                        ))
                                        .monospace()
                                        .size(11.0),
                                    )
                                    .selectable(false),
                                );
                                bind_row(resp);
                            });
                            row.col(|ui| {
                                let resp = wb_table_cell_bg(
                                    ui,
                                    &palette,
                                    egui::Id::new(("pf_c", shell_id, row_idx)),
                                    is_sel,
                                    false,
                                    row_idx,
                                );
                                ui.add_space(8.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format_ms_datetime(item.created_at_ms))
                                            .monospace()
                                            .size(11.0),
                                    )
                                    .selectable(false),
                                );
                                bind_row(resp);
                            });
                            row.col(|ui| {
                                let resp = wb_table_cell_bg(
                                    ui,
                                    &palette,
                                    egui::Id::new(("pf_r", shell_id, row_idx)),
                                    is_sel,
                                    false,
                                    row_idx,
                                );
                                ui.add_space(8.0);
                                ui.add(egui::Label::new(&item.remark).truncate().selectable(false))
                                    .on_hover_text(&item.remark);
                                bind_row(resp);
                            });
                            let mut row_op: Option<u8> = None;
                            row.col(|ui| {
                                let resp = wb_table_cell_bg(
                                    ui,
                                    &palette,
                                    egui::Id::new(("pf_op", shell_id, row_idx)),
                                    is_sel,
                                    false,
                                    row_idx,
                                );
                                ui.add_space(6.0);
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                                if active {
                                    if ghost_button(ui, &palette, "停止", false).clicked() {
                                        row_op = Some(1);
                                    }
                                } else if ghost_button(ui, &palette, "启动", false).clicked() {
                                    row_op = Some(2);
                                }
                                if ghost_button(ui, &palette, "日志", false).clicked() {
                                    row_op = Some(3);
                                }
                                if danger_button(ui, &palette, "删除").clicked() {
                                    row_op = Some(4);
                                }
                                bind_row(resp);
                            });
                            match row_op {
                                Some(1) => stop_id = Some(item.id.clone()),
                                Some(2) => start_id = Some(item.id.clone()),
                                Some(3) => {
                                    state
                                        .workbench_store
                                        .get_or_default::<PortForwardState>(shell_id)
                                        .selected_log_tunnel_id = item.id.clone();
                                    do_refresh_logs = true;
                                }
                                Some(4) => delete_id = Some(item.id.clone()),
                                _ => {}
                            }
                        });
                    });
                if forwards.is_empty() {
                    wb_empty_table_hint(
                        ui,
                        &palette,
                        "暂无端口转发规则 — 填写上方本地监听与远端目标地址后点击「添加并启动」",
                    );
                }
            });
        });

    if let Some(sel) = next_selected {
        state
            .workbench_store
            .get_or_default::<PortForwardState>(shell_id)
            .selected_id = Some(sel);
    }
    if let Some(txt) = copy_req {
        copy_to_clipboard(ui.ctx(), &txt);
        state.toast_info("已复制到剪贴板");
    }

    if do_create {
        let st = state
            .workbench_store
            .get_or_default::<PortForwardState>(shell_id);
        match (
            parse_host_port(&st.listen_addr, true),
            parse_host_port(&st.target_addr, false),
        ) {
            (Ok((lh, lp)), Ok((th, tp))) => {
                st.error = None;
                st.action_started_at = Some(Instant::now());
                st.pending_create = Some(backend.create_tunnel(CreateTunnelInput {
                    shell_id: Some(shell_id.to_string()),
                    kind: st.kind.clone(),
                    listen_host: lh,
                    listen_port: lp,
                    target_host: th,
                    target_port: tp,
                    username: None,
                    password: None,
                    remark: st.remark.trim().to_string(),
                }));
            }
            (Err(e), _) => st.error = Some(format!("本地监听地址无效: {e}")),
            (_, Err(e)) => st.error = Some(format!("远端目标地址无效: {e}")),
        }
    }
    if let Some(id) = start_id {
        let st = state
            .workbench_store
            .get_or_default::<PortForwardState>(shell_id);
        st.action_started_at = Some(Instant::now());
        st.pending_action = Some(backend.start_tunnel(id));
    }
    if let Some(id) = stop_id {
        let st = state
            .workbench_store
            .get_or_default::<PortForwardState>(shell_id);
        st.action_started_at = Some(Instant::now());
        st.pending_action = Some(backend.stop_tunnel(id));
    }
    if let Some(id) = delete_id {
        state
            .workbench_store
            .get_or_default::<PortForwardState>(shell_id)
            .pending_delete = Some(backend.delete_tunnel(id));
    }

    let st = state
        .workbench_store
        .get_or_default::<PortForwardState>(shell_id);
    if st.auto_refresh && st.last_refresh.elapsed() >= Duration::from_secs(5) {
        do_refresh = true;
        do_refresh_logs = true;
    }
    if do_refresh && st.pending_list.is_none() {
        st.last_refresh = Instant::now();
        st.pending_list = Some(backend.list_tunnels(Some(shell_id.to_string())));
    }
    if do_refresh_logs && st.pending_logs.is_none() {
        let filter =
            (!st.selected_log_tunnel_id.is_empty()).then(|| st.selected_log_tunnel_id.clone());
        st.pending_logs = Some(backend.list_tunnel_logs(filter));
    }
    if st.auto_refresh {
        ui.ctx().request_repaint_after(Duration::from_secs(5));
    }
}
