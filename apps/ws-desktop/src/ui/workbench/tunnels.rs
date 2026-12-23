//! TunnelsTab: In-process SOCKS5 and port-forward tunnel management with live stats and 5s polling.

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

struct TunnelsState {
    initialized: bool,
    kind: String,
    listen_addr: String,
    target_addr: String,
    username: String,
    password: String,
    remark: String,
    show_all_shells: bool,
    show_logs: bool,
    auto_refresh: bool,
    last_refresh: Instant,
    tunnels: Vec<TunnelRecord>,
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

impl Default for TunnelsState {
    fn default() -> Self {
        Self {
            initialized: false,
            kind: "socks5".to_string(),
            listen_addr: "127.0.0.1:1080".to_string(),
            target_addr: String::new(),
            username: String::new(),
            password: String::new(),
            remark: String::new(),
            show_all_shells: false,
            show_logs: false,
            auto_refresh: true,
            last_refresh: Instant::now(),
            tunnels: Vec::new(),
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

fn format_kind_label(kind: &str) -> &'static str {
    match kind.to_ascii_lowercase().as_str() {
        "socks5" => "SOCKS5 代理",
        "local_forward" => "本地转发",
        "remote_forward" => "远端转发",
        "forward" => "端口转发",
        _ => "隧道",
    }
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Tunnels);

    let mut do_refresh = force_refresh;
    let mut do_refresh_logs = force_refresh;
    let mut do_create = false;
    let mut start_id: Option<String> = None;
    let mut stop_id: Option<String> = None;
    let mut delete_id: Option<String> = None;

    {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        if !st.initialized {
            st.initialized = true;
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
            .get_or_default::<TunnelsState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_list) {
            match res {
                Ok(list) => {
                    st.tunnels = list;
                    st.error = None;
                }
                Err(e) => {
                    let msg = format!("刷新隧道列表失败: {e}");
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
                    toast_ok = Some(format!("隧道已启动: {}", rec.id));
                    do_refresh = true;
                }
                Err(e) => {
                    let msg = format!("创建隧道失败: {e}");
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
                    toast_ok = Some(format!("隧道 {} 状态: {}", rec.id, rec.status));
                    do_refresh = true;
                }
                Err(e) => toast_err = Some(format!("隧道操作失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_delete) {
            match res {
                Ok(()) => {
                    toast_ok = Some("隧道已删除".to_string());
                    do_refresh = true;
                }
                Err(e) => toast_err = Some(format!("删除隧道失败: {e}")),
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

    // Create & filter toolbar
    workbench_toolbar(ui, &palette, |ui| {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        let creating = st.pending_create.is_some();
        let needs_target = st.kind != "socks5";
        let active_count = st
            .tunnels
            .iter()
            .filter(|t| {
                t.status.eq_ignore_ascii_case("active") || t.status.eq_ignore_ascii_case("running")
            })
            .count();

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("类型:").size(12.0).color(palette.text_muted));
            egui::ComboBox::from_id_salt(("tun_kind", shell_id))
                .selected_text(format_kind_label(&st.kind))
                .width(110.0)
                .show_ui(ui, |ui| {
                    for k in ["socks5", "local_forward", "remote_forward", "forward"] {
                        ui.selectable_value(&mut st.kind, k.to_string(), format_kind_label(k));
                    }
                });
            ui.label(RichText::new("监听:").size(12.0).color(palette.text_muted));
            ui.add(
                egui::TextEdit::singleline(&mut st.listen_addr)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(135.0)
                    .hint_text("127.0.0.1:1080"),
            );
            ui.label(
                RichText::new(if needs_target { "目标 *:" } else { "目标:" })
                    .size(12.0)
                    .color(palette.text_muted),
            );
            ui.add(
                egui::TextEdit::singleline(&mut st.target_addr)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(135.0)
                    .hint_text("127.0.0.1:3306"),
            );
            if st.kind == "socks5" {
                ui.label(RichText::new("认证:").size(12.0).color(palette.text_muted));
                ui.add(
                    egui::TextEdit::singleline(&mut st.username)
                        .desired_width(75.0)
                        .hint_text("用户"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut st.password)
                        .password(true)
                        .desired_width(75.0)
                        .hint_text("密码"),
                );
            }
            ui.label(RichText::new("备注:").size(12.0).color(palette.text_muted));
            ui.add(
                egui::TextEdit::singleline(&mut st.remark)
                    .desired_width(100.0)
                    .hint_text("备注"),
            );
            if ui
                .add_enabled_ui(!creating, |ui| primary_button(ui, &palette, "创建并启动"))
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
                &format!("活跃 {active_count} / 总计 {}", st.tunnels.len()),
                if active_count > 0 {
                    BadgeTone::Success
                } else {
                    BadgeTone::Neutral
                },
            );
            ui.checkbox(&mut st.auto_refresh, "5 秒自动刷新");
            ui.checkbox(&mut st.show_all_shells, "显示全部目标隧道");
            if ui.checkbox(&mut st.show_logs, "显示隧道日志").changed() && st.show_logs {
                do_refresh_logs = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, &palette, "刷新").clicked() {
                    do_refresh = true;
                    if st.show_logs {
                        do_refresh_logs = true;
                    }
                }
            });
        });
    });

    let err_copy = state
        .workbench_store
        .get::<TunnelsState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<TunnelsState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    let (tunnels, show_logs, logs_copy) = {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        (st.tunnels.clone(), st.show_logs, st.logs.clone())
    };
    if show_logs {
        egui::TopBottomPanel::bottom(egui::Id::new(("tun_logs_panel", shell_id)))
            .exact_height(175.0)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(palette.bg_base).inner_margin(Margin::ZERO))
            .show_inside(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                hline(ui, &palette);
                flat_bar_frame(&palette)
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("隧道运行日志").size(12.5).strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if secondary_button(ui, &palette, "刷新日志").clicked() {
                                        do_refresh_logs = true;
                                    }
                                },
                            );
                        });
                    });
                hline(ui, &palette);
                if logs_copy.is_empty() {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    TableBuilder::new(ui)
                        .id_salt(("tun_logs_empty_tbl", shell_id))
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
                        "暂无隧道日志 — 运行或操作隧道后实时流水将在此显示",
                    );
                } else {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    TableBuilder::new(ui)
                        .id_salt(("tun_logs_tbl", shell_id))
                        .striped(true)
                        .resizable(true)
                        .max_scroll_height(126.0)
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
                            body.rows(22.0, logs_copy.len(), |mut row| {
                                let l = &logs_copy[row.index()];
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
                                        egui::Label::new(
                                            RichText::new(&l.message).monospace().size(11.0),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&l.message);
                                });
                            });
                        });
                }
            });
    }

    let selected_id = state
        .workbench_store
        .get::<TunnelsState>(shell_id)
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
            let avail_h = if tunnels.is_empty() {
                32.0
            } else {
                ui.available_height().max(140.0)
            };
            workbench_table_frame(&palette).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                TableBuilder::new(ui)
                    .id_salt(("tun_table", shell_id))
                    .striped(false)
                    .resizable(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .min_scrolled_height(avail_h)
                    .max_scroll_height(avail_h)
                    .column(Column::initial(84.0))
                    .column(Column::initial(86.0))
                    .column(Column::initial(135.0))
                    .column(Column::initial(135.0))
                    .column(Column::initial(72.0))
                    .column(Column::initial(135.0))
                    .column(Column::initial(135.0))
                    .column(Column::remainder().at_least(80.0))
                    .column(Column::initial(114.0))
                    .header(30.0, |mut header| {
                        for h in [
                            "编号",
                            "类型",
                            "监听地址",
                            "目标地址",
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
                        body.rows(28.0, tunnels.len(), |mut row| {
                                let row_idx = row.index();
                                let t = &tunnels[row_idx];
                                let is_sel = selected_id.as_deref() == Some(t.id.as_str());
                                let is_active = t.status.eq_ignore_ascii_case("active")
                                    || t.status.eq_ignore_ascii_case("running");
                                let listen_ep = format_endpoint(&t.listen_host, t.listen_port);
                                let target_str = if t.target_host.is_empty() && t.target_port == 0 {
                                    if t.kind.eq_ignore_ascii_case("socks5") {
                                        "动态转发".to_string()
                                    } else {
                                        "-".to_string()
                                    }
                                } else {
                                    format_endpoint(&t.target_host, t.target_port)
                                };
                                let note = t
                                    .last_error
                                    .as_deref()
                                    .filter(|e| !e.is_empty())
                                    .unwrap_or(&t.remark);

                                let mut bind_row = |resp: egui::Response| {
                                    if resp.clicked() {
                                        next_selected = Some(t.id.clone());
                                    }
                                    resp.context_menu(|ui| {
                                        if ui.button("复制监听地址").clicked() {
                                            copy_req = Some(listen_ep.clone());
                                            ui.close_menu();
                                        }
                                        if ui.button("复制目标地址").clicked() {
                                            copy_req = Some(target_str.clone());
                                            ui.close_menu();
                                        }
                                        ui.separator();
                                        if is_active {
                                            if ui.button("停止隧道").clicked() {
                                                stop_id = Some(t.id.clone());
                                                ui.close_menu();
                                            }
                                        } else if ui.button("启动隧道").clicked() {
                                            start_id = Some(t.id.clone());
                                            ui.close_menu();
                                        }
                                        if ui.button("删除隧道").clicked() {
                                            delete_id = Some(t.id.clone());
                                            ui.close_menu();
                                        }
                                    });
                                };

                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("tun_id", shell_id, row_idx)),
                                        is_sel,
                                        true,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&t.id).monospace().size(11.5),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    )
                                    .on_hover_text(&t.id);
                                    bind_row(resp);
                                });
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("tun_k", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    status_badge(
                                        ui,
                                        &palette,
                                        format_kind_label(&t.kind),
                                        BadgeTone::Info,
                                    );
                                    bind_row(resp);
                                });
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("tun_l", shell_id, row_idx)),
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
                                        egui::Id::new(("tun_t", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&target_str).monospace().size(11.5),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    )
                                    .on_hover_text(&target_str);
                                    bind_row(resp);
                                });
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("tun_s", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    status_badge(ui, &palette, &t.status, status_tone(&t.status));
                                    bind_row(resp);
                                });
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("tun_tr", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "{} / {} ({}/{})",
                                                format_bytes(t.bytes_rx),
                                                format_bytes(t.bytes_tx),
                                                t.active_connections,
                                                t.total_connections
                                            ))
                                            .size(11.0)
                                            .monospace(),
                                        )
                                        .selectable(false),
                                    );
                                    bind_row(resp);
                                });
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("tun_c", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format_ms_datetime(t.created_at_ms))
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
                                        egui::Id::new(("tun_n", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(8.0);
                                    ui.add(egui::Label::new(note).truncate().selectable(false))
                                        .on_hover_text(note);
                                    bind_row(resp);
                                });
                                let mut row_op: Option<u8> = None;
                                row.col(|ui| {
                                    let resp = wb_table_cell_bg(
                                        ui,
                                        &palette,
                                        egui::Id::new(("tun_op", shell_id, row_idx)),
                                        is_sel,
                                        false,
                                        row_idx,
                                    );
                                    ui.add_space(6.0);
                                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                                    if is_active {
                                        if ghost_button(ui, &palette, "停止", false).clicked() {
                                            row_op = Some(1);
                                        }
                                    } else if ghost_button(ui, &palette, "启动", false).clicked()
                                    {
                                        row_op = Some(2);
                                    }
                                    if danger_button(ui, &palette, "删除").clicked() {
                                        row_op = Some(3);
                                    }
                                    bind_row(resp);
                                });
                                match row_op {
                                    Some(1) => stop_id = Some(t.id.clone()),
                                    Some(2) => start_id = Some(t.id.clone()),
                                    Some(3) => delete_id = Some(t.id.clone()),
                                    _ => {}
                                }
                            });
                        });
                if tunnels.is_empty() {
                    wb_empty_table_hint(
                        ui,
                        &palette,
                        "暂无隧道记录 — 填写上方监听与目标地址后点击「创建并启动」建立 SOCKS5 或转发隧道",
                    );
                }
            });
        });

    if let Some(sel) = next_selected {
        state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id)
            .selected_id = Some(sel);
    }
    if let Some(txt) = copy_req {
        copy_to_clipboard(ui.ctx(), &txt);
        state.toast_info("已复制到剪贴板");
    }

    if do_create {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        match parse_host_port(&st.listen_addr, true) {
            Ok((lh, lp)) => {
                let target_res = if st.kind == "socks5" && st.target_addr.trim().is_empty() {
                    Ok((String::new(), 0u16))
                } else {
                    parse_host_port(&st.target_addr, false)
                };
                match target_res {
                    Ok((th, tp)) => {
                        st.error = None;
                        st.action_started_at = Some(Instant::now());
                        st.pending_create = Some(
                            backend.create_tunnel(CreateTunnelInput {
                                shell_id: Some(shell_id.to_string()),
                                kind: st.kind.clone(),
                                listen_host: lh,
                                listen_port: lp,
                                target_host: th,
                                target_port: tp,
                                username: (!st.username.trim().is_empty())
                                    .then(|| st.username.trim().to_string()),
                                password: (!st.password.is_empty()).then(|| st.password.clone()),
                                remark: st.remark.trim().to_string(),
                            }),
                        );
                    }
                    Err(e) => st.error = Some(format!("目标地址无效: {e}")),
                }
            }
            Err(e) => st.error = Some(format!("监听地址无效: {e}")),
        }
    }

    if let Some(id) = start_id {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        st.action_started_at = Some(Instant::now());
        st.pending_action = Some(backend.start_tunnel(id));
    }
    if let Some(id) = stop_id {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        st.action_started_at = Some(Instant::now());
        st.pending_action = Some(backend.stop_tunnel(id));
    }
    if let Some(id) = delete_id {
        state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id)
            .pending_delete = Some(backend.delete_tunnel(id));
    }

    let st = state
        .workbench_store
        .get_or_default::<TunnelsState>(shell_id);
    if st.auto_refresh && st.last_refresh.elapsed() >= Duration::from_secs(5) {
        do_refresh = true;
    }
    if do_refresh && st.pending_list.is_none() {
        st.last_refresh = Instant::now();
        let filter = if st.show_all_shells {
            None
        } else {
            Some(shell_id.to_string())
        };
        st.pending_list = Some(backend.list_tunnels(filter));
    }
    if do_refresh_logs && st.pending_logs.is_none() {
        st.pending_logs = Some(backend.list_tunnel_logs(None));
    }
    if st.auto_refresh {
        ui.ctx().request_repaint_after(Duration::from_secs(5));
    }
}
