//! TunnelsTab: SOCKS5 dynamic proxy & tunnel management with live stats, 5s
//! polling, and unified logs drawer (cpui port).

use std::cmp::Ordering;
use std::time::{Duration, Instant};

use cpui::{Key, Shortcut, Sort, SortDirection, TableColumn, Ui};

use crate::backend::{CreateTunnelInput, PendingResult, TunnelLogEntry, TunnelRecord};
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::next::theme::metrics;
use crate::ui::next::workbench::common::{
    format_endpoint, format_ms_datetime, parse_host_port, take_tab_refresh, wb_empty_table_hint,
    wb_tunnel_endpoint_summary, wb_tunnel_logs_panel, workbench_toolbar, TunnelLogsPanelSpec,
};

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Kind,
    Topology,
    Status,
    Traffic,
    Note,
}

struct TunnelsState {
    initialized: bool,
    kind: String,
    listen_addr: String,
    target_addr: String,
    username: String,
    password: String,
    remark: String,
    filter_keyword: String,
    only_running: bool,
    show_all_shells: bool,
    logs_expanded: bool,
    selected_log_tunnel_id: String,
    auto_refresh: bool,
    sort_col: SortCol,
    sort_asc: bool,
    pending_confirm_delete: Option<(String, String)>,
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
            filter_keyword: String::new(),
            only_running: false,
            show_all_shells: false,
            logs_expanded: false,
            selected_log_tunnel_id: String::new(),
            auto_refresh: false,
            sort_col: SortCol::Status,
            sort_asc: true,
            pending_confirm_delete: None,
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

fn format_kind_combo_label(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "socks5" => "SOCKS5 动态",
        "local_forward" => "本地映射 L→R",
        "remote_forward" => "远端映射 R→L",
        _ => "SOCKS5 动态",
    }
}

fn is_active_status(status: &str) -> bool {
    status.eq_ignore_ascii_case("active") || status.eq_ignore_ascii_case("running")
}

fn status_rank(status: &str) -> u8 {
    match status.trim().to_ascii_lowercase().as_str() {
        "active" | "running" => 0,
        "starting" | "pending" => 1,
        "error" | "failed" => 2,
        _ => 3,
    }
}

fn status_display<'a>(status: &'a str, palette: &crate::ui::next::theme::Palette) -> (&'a str, cpui::Color, cpui::Color) {
    match status.trim().to_ascii_lowercase().as_str() {
        "active" | "running" => ("运行中", palette.success, palette.text_primary),
        "starting" | "pending" => ("启动中", palette.warning, palette.text_primary),
        "error" | "failed" => ("异常", palette.danger, palette.danger),
        "stopped" | "closed" | "idle" => ("已停止", palette.text_muted, palette.text_muted),
        "" => ("未知", palette.text_muted, palette.text_muted),
        _ => (status.trim(), palette.text_muted, palette.text_muted),
    }
}

fn type_tag_spec(
    kind: &str,
    palette: &crate::ui::next::theme::Palette,
) -> (&'static str, &'static str, cpui::Color) {
    match kind.trim().to_ascii_lowercase().as_str() {
        "socks5" => ("SOCKS5", "SOCKS5 动态代理隧道", palette.accent_text),
        "local_forward" | "forward" => {
            ("L→R", "本地正向映射 (Local → Remote)", palette.text_primary)
        }
        "remote_forward" => ("R→L", "远端反向映射 (Remote → Local)", palette.warning),
        _ => ("TUN", "自定义隧道", palette.text_muted),
    }
}

fn connect_host(host: &str) -> String {
    let trimmed = host.trim();
    match trimmed {
        "" | "0.0.0.0" | "*" => "127.0.0.1".to_string(),
        "::" => "::1".to_string(),
        other => other.to_string(),
    }
}

fn connect_host_url(host: &str) -> String {
    let h = connect_host(host);
    if h.contains(':') && !h.starts_with('[') {
        format!("[{h}]")
    } else {
        h
    }
}

fn note_text(item: &TunnelRecord) -> (&str, bool) {
    if let Some(err) = item.last_error.as_deref().filter(|e| !e.trim().is_empty()) {
        (err, true)
    } else {
        (item.remark.as_str(), false)
    }
}

fn matches_filter(item: &TunnelRecord, kw_lower: &str, only_running: bool) -> bool {
    if only_running && !is_active_status(&item.status) {
        return false;
    }
    if kw_lower.is_empty() {
        return true;
    }
    let topo = wb_tunnel_endpoint_summary(
        &item.kind,
        &item.listen_host,
        item.listen_port,
        &item.target_host,
        item.target_port,
    );
    item.id.to_ascii_lowercase().contains(kw_lower)
        || item.kind.to_ascii_lowercase().contains(kw_lower)
        || item.shell_id.to_ascii_lowercase().contains(kw_lower)
        || topo.to_ascii_lowercase().contains(kw_lower)
        || item.status.to_ascii_lowercase().contains(kw_lower)
        || item.remark.to_ascii_lowercase().contains(kw_lower)
        || item
            .last_error
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase()
            .contains(kw_lower)
}

fn compare_rows(a: &TunnelRecord, b: &TunnelRecord, col: SortCol, asc: bool) -> Ordering {
    let ord = match col {
        SortCol::Kind => a.kind.cmp(&b.kind),
        SortCol::Topology => {
            let ta = wb_tunnel_endpoint_summary(
                &a.kind,
                &a.listen_host,
                a.listen_port,
                &a.target_host,
                a.target_port,
            );
            let tb = wb_tunnel_endpoint_summary(
                &b.kind,
                &b.listen_host,
                b.listen_port,
                &b.target_host,
                b.target_port,
            );
            ta.cmp(&tb)
        }
        SortCol::Status => status_rank(&a.status)
            .cmp(&status_rank(&b.status))
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms)),
        SortCol::Traffic => a
            .bytes_rx
            .saturating_add(a.bytes_tx)
            .cmp(&b.bytes_rx.saturating_add(b.bytes_tx))
            .then_with(|| a.active_connections.cmp(&b.active_connections)),
        SortCol::Note => note_text(a).0.cmp(note_text(b).0),
    };
    let ord = ord.then_with(|| a.id.cmp(&b.id));
    if asc {
        ord
    } else {
        ord.reverse()
    }
}

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::Tunnels);

    let mut do_refresh = force_refresh;
    let mut do_refresh_logs = force_refresh;
    let mut do_create = false;
    let mut start_id: Option<String> = None;
    let mut stop_id: Option<String> = None;
    let mut delete_id: Option<String> = None;
    let mut request_confirm_delete: Option<(String, String)> = None;
    let mut filter_log_id: Option<String> = None;

    {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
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
            .get_or_default::<TunnelsState>(shell_id);
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_list) {
            match res {
                Ok(list) => {
                    st.tunnels = list;
                    let confirm_missing = st
                        .pending_confirm_delete
                        .as_ref()
                        .is_some_and(|(cid, _)| !st.tunnels.iter().any(|t| t.id == *cid));
                    if confirm_missing {
                        st.pending_confirm_delete = None;
                    }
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
                    do_refresh_logs = true;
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
                    do_refresh_logs = true;
                }
                Err(e) => toast_err = Some(format!("隧道操作失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_delete) {
            match res {
                Ok(()) => {
                    st.pending_confirm_delete = None;
                    toast_ok = Some("隧道已删除".to_string());
                    do_refresh = true;
                    do_refresh_logs = true;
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

    let focus_filter = ui.shortcut_pressed(Shortcut::command('f'));
    {
        let has_confirm = state
            .workbench_store
            .get::<TunnelsState>(shell_id)
            .is_some_and(|s| s.pending_confirm_delete.is_some());
        if has_confirm && ui.key_pressed(Key::Escape) {
            state
                .workbench_store
                .get_or_default::<TunnelsState>(shell_id)
                .pending_confirm_delete = None;
        }
    }

    let mut next_selected: Option<String> = None;
    let mut copy_req: Option<String> = None;
    let mut clicked_sort: Option<(SortCol, bool)> = None;

    // Bar 1: counts + filter + refresh.
    components::toolbar_strip(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<TunnelsState>(shell_id);
                let total_count = st.tunnels.len();
                let active_count = st
                    .tunnels
                    .iter()
                    .filter(|t| is_active_status(&t.status))
                    .count();
                let active_conns: u64 = st.tunnels.iter().map(|t| t.active_connections).sum();
                let refreshing = st.pending_list.is_some();

                ui.row()
                    .size(7.0, 7.0)
                    .rounded_full()
                    .bg(if active_count > 0 {
                        palette.success
                    } else {
                        palette.text_muted
                    });
                let active_label = format!("活跃 {active_count}/{total_count}");
                if active_count > 0 {
                    ui.text(active_label)
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.text_primary);
                } else {
                    ui.text(active_label)
                        .text_sm()
                        .text_color(palette.text_muted);
                }
                ui.text(format!("· 连接 {active_conns}"))
                    .text_sm()
                    .text_color(palette.text_muted);
                ui.vertical_separator();

                let filter_resp = ui
                    .text_input(&mut st.filter_keyword)
                    .w(150.0)
                    .small()
                    .placeholder("筛选地址 / 类型 / 备注...")
                    .response();
                if focus_filter {
                    ui.focus(&filter_resp);
                }
                if filter_resp.focused()
                    && !st.filter_keyword.is_empty()
                    && ui.key_pressed(Key::Escape)
                {
                    st.filter_keyword.clear();
                }
                if !st.filter_keyword.is_empty()
                    && ui
                        .button("×")
                        .ghost()
                        .small()
                        .w(24.0)
                        .tooltip("清空筛选")
                        .clicked()
                {
                    st.filter_keyword.clear();
                }

                ui.checkbox(&mut st.only_running, "仅运行中");
                if ui.checkbox(&mut st.show_all_shells, "全部目标").changed() {
                    do_refresh = true;
                }
                ui.spacer();
                if refreshing {
                    ui.spinner();
                }
                ui.checkbox(&mut st.auto_refresh, "5s 自动");
                if ui.button("刷新").outline().small().clicked() {
                    do_refresh = true;
                    do_refresh_logs = true;
                }
            });
    });

    ui.column().h(4).w_fill();

    // Bar 2: create form.
    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<TunnelsState>(shell_id);
                let creating = st.pending_create.is_some();
                let kind_opts: Vec<(String, String)> = ["socks5", "local_forward", "remote_forward"]
                    .iter()
                    .map(|k| ((*k).to_string(), format_kind_combo_label(k).to_string()))
                    .collect();
                let mut chosen_kind = st.kind.clone();
                if !kind_opts.iter().any(|(v, _)| *v == chosen_kind) {
                    chosen_kind = "socks5".to_string();
                }
                ui.select(&mut chosen_kind, &kind_opts)
                    .w(112.0)
                    .small();
                if chosen_kind != st.kind {
                    st.kind = chosen_kind;
                }
                let is_socks5 = st.kind.eq_ignore_ascii_case("socks5");

                ui.text("监听")
                    .text_sm()
                    .text_color(palette.text_muted);
                let listen_resp = ui
                    .text_input(&mut st.listen_addr)
                    .mono()
                    .small()
                    .w(140.0)
                    .placeholder("127.0.0.1:1080")
                    .response();

                let mut target_submitted = false;
                if is_socks5 {
                    let has_auth = !st.username.trim().is_empty() || !st.password.is_empty();
                    let auth_label = if has_auth { "认证* ▼" } else { "认证 ▼" };
                    let auth_tip = if has_auth {
                        format!("已配置 SOCKS5 认证用户: {}", st.username.trim())
                    } else {
                        "配置可选 SOCKS5 用户名与密码".to_string()
                    };
                    let auth_resp = ui
                        .button(auth_label)
                        .ghost()
                        .small()
                        .tooltip(auth_tip)
                        .response();
                    ui.popover(&auth_resp).children(|ui| {
                        ui.column().w(230.0).gap(6).children(|ui| {
                            ui.text("SOCKS5 认证 (可选)")
                                .text_sm()
                                .font_semibold()
                                .text_color(palette.text_primary);
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                ui.text("用户")
                                    .text_sm()
                                    .text_color(palette.text_muted);
                                ui.text_input(&mut st.username)
                                    .w_fill()
                                    .small()
                                    .placeholder("留空则免认证");
                            });
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                ui.text("密码")
                                    .text_sm()
                                    .text_color(palette.text_muted);
                                ui.text_input(&mut st.password)
                                    .w_fill()
                                    .small()
                                    .password()
                                    .placeholder("可选密码");
                            });
                            ui.row().w_fill().items_center().gap(6).children(|ui| {
                                if ui.button("完成").outline().small().clicked() {
                                    ui.close_popover();
                                }
                                if has_auth && ui.button("清空").ghost().small().clicked() {
                                    st.username.clear();
                                    st.password.clear();
                                }
                            });
                        });
                    });
                } else {
                    ui.text("→").text_sm().text_color(palette.text_muted);
                    ui.text("目标")
                        .text_sm()
                        .text_color(palette.text_muted);
                    let target_resp = ui
                        .text_input(&mut st.target_addr)
                        .mono()
                        .small()
                        .w(140.0)
                        .placeholder("127.0.0.1:3306")
                        .response();
                    target_submitted = target_resp.submitted();
                }

                ui.text("备注")
                    .text_sm()
                    .text_color(palette.text_muted);
                let remark_resp = ui
                    .text_input(&mut st.remark)
                    .small()
                    .w(110.0)
                    .placeholder("可选备注")
                    .response();
                if !creating
                    && (listen_resp.submitted() || target_submitted || remark_resp.submitted())
                {
                    do_create = true;
                }
                if ui
                    .button("添加并启动")
                    .primary()
                    .small()
                    .disabled(creating)
                    .clicked()
                {
                    do_create = true;
                }
                if creating {
                    ui.spinner();
                }
            });
    });

    // Error banner.
    let err_copy = state
        .workbench_store
        .get::<TunnelsState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        let mut closed = false;
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .px(12)
            .py(4)
            .children(|ui| {
                ui.text(err.as_str()).text_sm().text_color(palette.danger);
                ui.spacer();
                if ui.button("关闭").outline().small().clicked() {
                    closed = true;
                }
            });
        if closed {
            state
                .workbench_store
                .get_or_default::<TunnelsState>(shell_id)
                .error = None;
        }
        components::hline(ui, &palette);
    }

    // Inline confirm bar when deleting a running tunnel.
    let confirm_copy = state
        .workbench_store
        .get::<TunnelsState>(shell_id)
        .and_then(|s| s.pending_confirm_delete.clone());
    if let Some((confirm_id, confirm_summary)) = confirm_copy {
        let mut cancel_confirm = false;
        ui.column()
            .w_fill()
            .bg(palette.danger_soft)
            .px(10)
            .py(3)
            .children(|ui| {
                ui.row().fill().items_center().gap(6).children(|ui| {
                    ui.text("确认停止并删除运行中的隧道:")
                        .text_sm()
                        .font_semibold()
                        .text_color(palette.danger);
                    ui.text(confirm_summary.as_str())
                        .mono()
                        .text_sm()
                        .text_color(palette.text_primary)
                        .truncate()
                        .w_fill()
                        .tooltip(confirm_summary.clone());
                    ui.text("Esc 取消")
                        .text_sm()
                        .text_color(palette.text_muted);
                    if ui.button("取消").outline().small().clicked() {
                        cancel_confirm = true;
                    }
                    if ui.button("确认删除").danger().small().clicked() {
                        delete_id = Some(confirm_id.clone());
                        cancel_confirm = true;
                    }
                });
            });
        components::hline(ui, &palette);
        if cancel_confirm {
            state
                .workbench_store
                .get_or_default::<TunnelsState>(shell_id)
                .pending_confirm_delete = None;
        }
    }

    let (
        tunnels_all_empty,
        mut visible_rows,
        selected_id,
        sort_col,
        sort_asc,
        logs_expanded,
        active_log_tid,
        show_all_shells,
    ) = {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        let kw = st.filter_keyword.trim().to_ascii_lowercase();
        let filtered: Vec<TunnelRecord> = st
            .tunnels
            .iter()
            .filter(|item| matches_filter(item, &kw, st.only_running))
            .cloned()
            .collect();
        (
            st.tunnels.is_empty(),
            filtered,
            st.selected_id.clone(),
            st.sort_col,
            st.sort_asc,
            st.logs_expanded,
            st.selected_log_tunnel_id.clone(),
            st.show_all_shells,
        )
    };
    visible_rows.sort_by(|a, b| compare_rows(a, b, sort_col, sort_asc));

    let (_, win_h) = ui.window_size();
    let logs_max_h = ((win_h - 62.0 - 90.0) * 0.62).clamp(120.0, 240.0);
    let reserved_log_h = if logs_expanded {
        logs_max_h.clamp(140.0, 260.0)
    } else {
        metrics::SUB_BAR_H + 2.0
    };
    let table_pane_h = (win_h - 62.0 - 30.0 - 30.0 - 4.0 - reserved_log_h - 12.0)
        .max(120.0);

    let mut selected_row: Option<usize> = selected_id
        .as_deref()
        .and_then(|id| visible_rows.iter().position(|r| r.id == id));

    if visible_rows.is_empty() {
        let msg = if tunnels_all_empty {
            "暂无隧道记录 — 选择类型并填写监听地址后按 Enter 或点击「添加并启动」"
        } else {
            "没有匹配当前筛选条件的隧道"
        };
        wb_empty_table_hint(ui, &palette, msg);
    } else {
        let columns = [
            TableColumn::new("类型").w(68.0).sortable(),
            TableColumn::new("监听 → 目标").w(260.0).sortable(),
            TableColumn::new("状态").w(78.0).sortable(),
            TableColumn::new("流量 / 连接").w(152.0).sortable(),
            TableColumn::new("备注 / 错误").w_fill().sortable(),
            TableColumn::new("操作").w(140.0),
        ];
        let sort_index = match sort_col {
            SortCol::Kind => 0,
            SortCol::Topology => 1,
            SortCol::Status => 2,
            SortCol::Traffic => 3,
            SortCol::Note => 4,
        };
        let mut sort: Option<Sort> = Some(if sort_asc {
            Sort::ascending(sort_index)
        } else {
            Sort::descending(sort_index)
        });

        let table = ui
            .table(&columns, visible_rows.len())
            .row_height(26.0)
            .h(table_pane_h)
            .selected(&mut selected_row)
            .sort(&mut sort)
            .show(|row, i| {
                let item = &visible_rows[i];
                let active = is_active_status(&item.status);
                let is_socks5 = item.kind.eq_ignore_ascii_case("socks5");
                let listen_ep = format_endpoint(&item.listen_host, item.listen_port);
                let target_ep = format_endpoint(&item.target_host, item.target_port);
                let topology = wb_tunnel_endpoint_summary(
                    &item.kind,
                    &item.listen_host,
                    item.listen_port,
                    &item.target_host,
                    item.target_port,
                );
                let created_str = format_ms_datetime(item.created_at_ms);
                let row_resp = row.response();

                if row_resp.double_clicked() {
                    filter_log_id = Some(item.id.clone());
                }

                row.cell(|ui| {
                    ui.context_menu(&row_resp).children(|ui| {
                        if ui.menu_item("复制拓扑 (监听 → 目标)").clicked() {
                            copy_req = Some(topology.clone());
                        }
                        if ui.menu_item("复制监听地址").clicked() {
                            copy_req = Some(listen_ep.clone());
                        }
                        if !is_socks5 && target_ep != "-" && ui.menu_item("复制目标地址").clicked()
                        {
                            copy_req = Some(target_ep.clone());
                        }
                        if is_socks5 {
                            if ui.menu_item("复制 curl -x socks5://...").clicked() {
                                let h = connect_host_url(&item.listen_host);
                                copy_req = Some(format!(
                                    "curl -x socks5://{h}:{} http://127.0.0.1/",
                                    item.listen_port
                                ));
                            }
                        } else {
                            let host = connect_host(&item.listen_host);
                            if ui.menu_item("复制 nc 连接命令").clicked() {
                                copy_req = Some(format!("nc -nv {host} {}", item.listen_port));
                            }
                            if ui.menu_item("复制 ssh 连接命令").clicked() {
                                copy_req = Some(format!("ssh -p {} user@{host}", item.listen_port));
                            }
                        }
                        ui.menu_separator();
                        if ui.menu_item("筛选此隧道日志").clicked() {
                            filter_log_id = Some(item.id.clone());
                        }
                        ui.menu_separator();
                        if active {
                            if ui.menu_item("停止隧道").clicked() {
                                stop_id = Some(item.id.clone());
                            }
                        } else if ui.menu_item("启动隧道").clicked() {
                            start_id = Some(item.id.clone());
                        }
                        if ui.menu_item("删除隧道").clicked() {
                            if active {
                                request_confirm_delete = Some((item.id.clone(), topology.clone()));
                            } else {
                                delete_id = Some(item.id.clone());
                            }
                        }
                    });
                    let (tag, desc, fg) = type_tag_spec(&item.kind, &palette);
                    ui.column()
                        .bg(palette.badge_neutral_bg)
                        .border(1.0, palette.border)
                        .rounded(2.0)
                        .px(5)
                        .py(1)
                        .children(|ui| {
                            ui.text(tag)
                                .text_sm()
                                .font_semibold()
                                .text_color(fg)
                                .tooltip(format!("{desc}\n编号: {}", item.id));
                        });
                });
                let mut topo_tip = format!(
                    "{topology}\n编号: {}\n创建时间: {created_str}",
                    item.id
                );
                if show_all_shells && !item.shell_id.is_empty() {
                    topo_tip.push_str(&format!("\n目标: {}", item.shell_id));
                }
                row.text(topology.as_str())
                    .mono()
                    .text_sm()
                    .truncate()
                    .tooltip(topo_tip);
                let (st_label, dot_c, txt_c) = status_display(&item.status, &palette);
                row.cell(|ui| {
                    ui.row().items_center().gap(4).children(|ui| {
                        ui.row().size(6.0, 6.0).rounded_full().bg(dot_c);
                        ui.text(st_label)
                            .text_sm()
                            .text_color(txt_c)
                            .tooltip(format!(
                                "状态: {}\n创建时间: {created_str}",
                                item.status
                            ));
                    });
                });
                let traffic_str = format!(
                    "{} / {} · {}",
                    format_bytes(item.bytes_rx),
                    format_bytes(item.bytes_tx),
                    item.active_connections
                );
                let traffic_tip = format!(
                    "接收: {}\n发送: {}\n活跃连接: {} / 累计连接: {}",
                    format_bytes(item.bytes_rx),
                    format_bytes(item.bytes_tx),
                    item.active_connections,
                    item.total_connections
                );
                let traffic_color = if item.active_connections > 0 {
                    palette.text_primary
                } else {
                    palette.text_muted
                };
                row.text(traffic_str)
                    .mono()
                    .text_sm()
                    .text_color(traffic_color)
                    .truncate()
                    .tooltip(traffic_tip);
                let (note, is_err) = note_text(item);
                row.cell(|ui| {
                    if note.is_empty() {
                        if show_all_shells
                            && !item.shell_id.is_empty()
                            && item.shell_id != shell_id
                        {
                            ui.text(format!("[{}]", item.shell_id))
                                .mono()
                                .text_sm()
                                .text_color(palette.text_muted)
                                .truncate()
                                .tooltip(format!("所属目标: {}", item.shell_id));
                        } else {
                            ui.text("—")
                                .text_sm()
                                .text_color(palette.text_disabled);
                        }
                    } else {
                        let mut tip = if is_err && !item.remark.is_empty() {
                            format!("错误: {note}\n备注: {}", item.remark)
                        } else {
                            note.to_string()
                        };
                        if show_all_shells && !item.shell_id.is_empty() {
                            tip.push_str(&format!("\n所属目标: {}", item.shell_id));
                        }
                        ui.text(note)
                            .text_sm()
                            .text_color(if is_err {
                                palette.danger
                            } else {
                                palette.text_muted
                            })
                            .truncate()
                            .tooltip(tip);
                    }
                });
                let mut row_op: Option<u8> = None;
                row.cell(|ui| {
                    ui.row().items_center().gap(4).children(|ui| {
                        if active {
                            if ui.button("停止").ghost().small().clicked() {
                                row_op = Some(1);
                            }
                        } else if ui.button("启动").ghost().small().clicked() {
                            row_op = Some(2);
                        }
                        let log_active = logs_expanded && active_log_tid == item.id;
                        let log_btn = ui.button("日志").small();
                        let log_btn = if log_active {
                            log_btn.primary()
                        } else {
                            log_btn.ghost()
                        };
                        if log_btn.clicked() {
                            row_op = Some(3);
                        }
                        if ui
                            .button("×")
                            .ghost()
                            .small()
                            .w(22.0)
                            .tooltip(if active {
                                "删除隧道 (运行中将二次确认)"
                            } else {
                                "删除隧道"
                            })
                            .clicked()
                        {
                            row_op = Some(4);
                        }
                    });
                });
                match row_op {
                    Some(1) => stop_id = Some(item.id.clone()),
                    Some(2) => start_id = Some(item.id.clone()),
                    Some(3) => filter_log_id = Some(item.id.clone()),
                    Some(4) => {
                        if active {
                            request_confirm_delete = Some((item.id.clone(), topology.clone()));
                        } else {
                            delete_id = Some(item.id.clone());
                        }
                    }
                    _ => {}
                }
                row.tooltip(format!("{} · {}", topology, item.id));
            });

        if table.sort_changed() {
            if let Some(s) = sort {
                let col = match s.column {
                    0 => SortCol::Kind,
                    1 => SortCol::Topology,
                    2 => SortCol::Status,
                    3 => SortCol::Traffic,
                    _ => SortCol::Note,
                };
                clicked_sort = Some((col, s.direction == SortDirection::Ascending));
            }
        }
        if selected_row != selected_id.as_deref().and_then(|id| visible_rows.iter().position(|r| r.id == id)) {
            if let Some(i) = selected_row {
                if let Some(item) = visible_rows.get(i) {
                    next_selected = Some(item.id.clone());
                }
            }
        }
    }

    if let Some(tid) = filter_log_id {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        st.selected_log_tunnel_id = tid;
        st.logs_expanded = true;
        do_refresh_logs = true;
    }

    // Bottom collapsible logs drawer.
    {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        let was_expanded = st.logs_expanded;
        let logs_loading = st.pending_logs.is_some();
        let log_salt = format!("tun_logs_{shell_id}");
        let logs_refresh = wb_tunnel_logs_panel(
            ui,
            &palette,
            TunnelLogsPanelSpec {
                id_salt: &log_salt,
                title: "隧道日志",
                all_filter_label: "全部隧道",
                empty_hint: "暂无隧道日志 — 启动代理隧道并产生流量后将自动记录",
                loading: logs_loading,
                max_height: logs_max_h,
            },
            &mut st.logs_expanded,
            &mut st.selected_log_tunnel_id,
            &st.tunnels,
            &st.logs,
        );
        if logs_refresh || (!was_expanded && st.logs_expanded) {
            do_refresh_logs = true;
        }
    }

    if let Some((col, asc)) = clicked_sort {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        st.sort_col = col;
        st.sort_asc = asc;
    }
    if let Some(sel) = next_selected {
        state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id)
            .selected_id = Some(sel);
    }
    if let Some(confirm) = request_confirm_delete {
        state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id)
            .pending_confirm_delete = Some(confirm);
    }
    if let Some(txt) = copy_req {
        ui.copy_text(txt);
        state.toast_info("已复制到剪贴板");
    }

    if do_create {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        match parse_host_port(&st.listen_addr, true) {
            Ok((lh, lp)) => {
                let is_socks5 = st.kind.eq_ignore_ascii_case("socks5");
                let target_res = if is_socks5 {
                    Ok((String::new(), 0u16))
                } else {
                    parse_host_port(&st.target_addr, false)
                };
                match target_res {
                    Ok((th, tp)) => {
                        st.error = None;
                        st.action_started_at = Some(Instant::now());
                        st.pending_create = Some(backend.create_tunnel(CreateTunnelInput {
                            shell_id: Some(shell_id.to_string()),
                            kind: st.kind.clone(),
                            listen_host: lh,
                            listen_port: lp,
                            target_host: th,
                            target_port: tp,
                            username: (is_socks5 && !st.username.trim().is_empty())
                                .then(|| st.username.trim().to_string()),
                            password: (is_socks5 && !st.password.is_empty())
                                .then(|| st.password.clone()),
                            remark: st.remark.trim().to_string(),
                        }));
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
        if st.logs_expanded {
            do_refresh_logs = true;
        }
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
        let filter =
            (!st.selected_log_tunnel_id.is_empty()).then(|| st.selected_log_tunnel_id.clone());
        st.pending_logs = Some(backend.list_tunnel_logs(filter));
    }
    if st.auto_refresh {
        ui.request_repaint_after(Duration::from_secs(5));
    }
}
