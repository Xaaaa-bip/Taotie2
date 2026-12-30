//! TunnelsTab: SOCKS5 dynamic proxy & tunnel management with live stats, 5s polling, and unified logs drawer.

use std::cmp::Ordering;
use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, CornerRadius, Frame, Margin, PopupCloseBehavior, RichText, Stroke, StrokeKind,
    Ui, Vec2,
};
use egui_extras::{Column, TableBuilder};

use crate::backend::{CreateTunnelInput, PendingResult, TunnelLogEntry, TunnelRecord};
use crate::ui::components::{
    copy_to_clipboard, danger_primary_button, error_banner, format_bytes, ghost_button, hline,
    primary_button, secondary_button, set_table_hovered_row, toolbar_strip,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{self, metrics, Palette};
use crate::ui::workbench::common::{
    format_endpoint, format_ms_datetime, parse_host_port, take_tab_refresh, wb_empty_table_hint,
    wb_header_cell, wb_sortable_header_cell, wb_table_cell_bg_hover, wb_tunnel_endpoint_summary,
    wb_tunnel_logs_panel, workbench_table_frame, TunnelLogsPanelSpec,
};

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

fn status_display<'a>(status: &'a str, palette: &Palette) -> (&'a str, Color32, Color32) {
    match status.trim().to_ascii_lowercase().as_str() {
        "active" | "running" => ("运行中", palette.success, palette.text_primary),
        "starting" | "pending" => ("启动中", palette.warning, palette.text_primary),
        "error" | "failed" => ("异常", palette.danger, palette.danger),
        "stopped" | "closed" | "idle" => ("已停止", palette.text_muted, palette.text_muted),
        "" => ("未知", palette.text_muted, palette.text_muted),
        _ => (status.trim(), palette.text_muted, palette.text_muted),
    }
}

fn type_tag_spec(kind: &str, palette: &Palette) -> (&'static str, &'static str, Color32) {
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

fn paint_status_dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 14.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().circle_filled(rect.center(), 3.0, color);
    }
}

fn paint_type_tag(ui: &mut Ui, palette: &Palette, kind: &str, tunnel_id: &str) {
    let (tag, desc, fg) = type_tag_spec(kind, palette);
    let resp = Frame::NONE
        .fill(palette.badge_neutral_bg)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_INSET))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(tag)
                        .font(theme::semibold_font_for(ui, metrics::FONT_XS))
                        .color(fg),
                )
                .selectable(false),
            );
        })
        .response;
    resp.on_hover_text(format!("{desc}\n编号: {tunnel_id}"));
}

fn row_action_button(ui: &mut Ui, palette: &Palette, label: &str, active: bool) -> egui::Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        if active {
            w.inactive.weak_bg_fill = palette.bg_selected;
            w.inactive.bg_fill = palette.bg_selected;
            w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        } else {
            w.inactive.weak_bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_fill = Color32::TRANSPARENT;
            w.inactive.bg_stroke = Stroke::NONE;
        }
        w.hovered.weak_bg_fill = palette.bg_hover;
        w.hovered.bg_fill = palette.bg_hover;
        w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        w.active.weak_bg_fill = palette.bg_selected;
        w.active.bg_fill = palette.bg_selected;
        w.active.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        ui.spacing_mut().button_padding = Vec2::new(5.0, 1.0);
        ui.add(
            egui::Button::new(
                RichText::new(label)
                    .size(metrics::FONT_SM)
                    .color(if active {
                        palette.accent_text
                    } else {
                        palette.text_primary
                    }),
            )
            .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
            .min_size(Vec2::new(0.0, 20.0)),
        )
    })
    .inner
}

/// L1 destructive row action: restrained `×` ghost button (muted at rest, danger on hover).
fn row_delete_ghost_button(ui: &mut Ui, palette: &Palette, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, 20.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let pressed = resp.is_pointer_button_down_on();
        if hovered || pressed {
            ui.painter().rect(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.danger_soft,
                Stroke::new(metrics::STROKE_UI, palette.danger),
                StrokeKind::Inside,
            );
        }
        let fg = if hovered || pressed {
            palette.danger
        } else {
            palette.text_muted
        };
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "×",
            theme::semibold_font_for(ui, metrics::FONT_MD),
            fg,
        );
    }
    resp.on_hover_text(tooltip)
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

    // Shortcuts: Ctrl+F focuses filter, Esc cancels inline delete confirmation
    let popup_open = ui.memory(|m| m.any_popup_open());
    let focus_filter =
        !popup_open && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
    if !popup_open {
        let has_confirm = state
            .workbench_store
            .get::<TunnelsState>(shell_id)
            .is_some_and(|s| s.pending_confirm_delete.is_some());
        if has_confirm && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            state
                .workbench_store
                .get_or_default::<TunnelsState>(shell_id)
                .pending_confirm_delete = None;
        }
    }

    let mut next_selected: Option<String> = None;
    let mut copy_req: Option<String> = None;
    let mut clicked_sort: Option<SortCol> = None;

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        // Bar 1 (SUB_BAR_H = 26): status dot + counts + filter + only-running + all-shells + auto-poll + refresh
        toolbar_strip(ui, &palette, metrics::SUB_BAR_H, |ui| {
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
            let avail_w = if ui.available_width().is_finite() {
                ui.available_width().max(200.0)
            } else {
                800.0
            };

            ui.horizontal(|ui| {
                ui.set_min_height(metrics::CONTROL_H);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

                paint_status_dot(
                    ui,
                    if active_count > 0 {
                        palette.success
                    } else {
                        palette.text_muted
                    },
                );
                let active_label = format!("活跃 {active_count}/{total_count}");
                if active_count > 0 {
                    ui.label(
                        RichText::new(active_label)
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.text_primary),
                    );
                } else {
                    ui.label(
                        RichText::new(active_label)
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                }
                ui.label(
                    RichText::new(format!("· 连接 {active_conns}"))
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                ui.separator();

                let filter_id = egui::Id::new(("tun_filter", shell_id));
                if focus_filter {
                    ui.memory_mut(|m| m.request_focus(filter_id));
                }
                let filter_w = (avail_w * 0.20).clamp(88.0, 160.0);
                let filter_resp = ui.add(
                    egui::TextEdit::singleline(&mut st.filter_keyword)
                        .id(filter_id)
                        .desired_width(filter_w)
                        .vertical_align(egui::Align::Center)
                        .hint_text("筛选地址 / 类型 / 备注..."),
                );
                if filter_resp.has_focus()
                    && !st.filter_keyword.is_empty()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                {
                    st.filter_keyword.clear();
                    filter_resp.surrender_focus();
                }
                if !st.filter_keyword.is_empty()
                    && row_delete_ghost_button(ui, &palette, "清空筛选").clicked()
                {
                    st.filter_keyword.clear();
                }

                ui.checkbox(
                    &mut st.only_running,
                    RichText::new("仅运行中")
                        .size(metrics::FONT_SM)
                        .color(palette.text_primary),
                );

                if ui
                    .checkbox(
                        &mut st.show_all_shells,
                        RichText::new("全部目标")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    )
                    .changed()
                {
                    do_refresh = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    if secondary_button(ui, &palette, "刷新").clicked() {
                        do_refresh = true;
                        do_refresh_logs = true;
                    }
                    ui.checkbox(
                        &mut st.auto_refresh,
                        RichText::new("5s 自动")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    if refreshing {
                        ui.spinner();
                    }
                });
            });
        });

        ui.add_space(4.0);

        // Bar 2 (TOOLBAR_H = 30): clean single-row SOCKS5 / tunnel create form
        toolbar_strip(ui, &palette, metrics::TOOLBAR_H, |ui| {
            let st = state
                .workbench_store
                .get_or_default::<TunnelsState>(shell_id);
            let creating = st.pending_create.is_some();
            let is_socks5 = st.kind.eq_ignore_ascii_case("socks5");
            let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let avail_w = if ui.available_width().is_finite() {
                ui.available_width().max(200.0)
            } else {
                800.0
            };

            ui.horizontal(|ui| {
                ui.set_min_height(metrics::CONTROL_H);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

                egui::ComboBox::from_id_salt(("tun_kind", shell_id))
                    .selected_text(format_kind_combo_label(&st.kind))
                    .width(106.0)
                    .show_ui(ui, |ui| {
                        for k in ["socks5", "local_forward", "remote_forward"] {
                            ui.selectable_value(
                                &mut st.kind,
                                k.to_string(),
                                format_kind_combo_label(k),
                            );
                        }
                    });

                let ep_w = if is_socks5 {
                    ((avail_w - 340.0) * 0.42).clamp(108.0, 168.0)
                } else {
                    ((avail_w - 385.0) * 0.36).clamp(92.0, 148.0)
                };
                let remark_w = if is_socks5 {
                    ((avail_w - 340.0) * 0.36).clamp(80.0, 160.0)
                } else {
                    ((avail_w - 385.0) * 0.22).clamp(60.0, 112.0)
                };

                ui.label(
                    RichText::new("监听")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                let listen_resp = ui.add(
                    egui::TextEdit::singleline(&mut st.listen_addr)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(ep_w)
                        .vertical_align(egui::Align::Center)
                        .hint_text("127.0.0.1:1080"),
                );

                let mut target_submitted = false;
                if is_socks5 {
                    // Compact auth popup button for optional SOCKS5 username/password
                    let auth_popup_id = ui.make_persistent_id(("tun_socks_auth_popup", shell_id));
                    let auth_open = ui.memory(|m| m.is_popup_open(auth_popup_id));
                    let has_auth = !st.username.trim().is_empty() || !st.password.is_empty();
                    let auth_label = if has_auth {
                        "认证* ▼"
                    } else {
                        "认证 ▼"
                    };
                    let auth_btn = ghost_button(ui, &palette, auth_label, auth_open || has_auth)
                        .on_hover_text(if has_auth {
                            format!("已配置 SOCKS5 认证用户: {}", st.username.trim())
                        } else {
                            "配置可选 SOCKS5 用户名与密码".to_string()
                        });
                    if auth_btn.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(auth_popup_id));
                    }
                    egui::popup_above_or_below_widget(
                        ui,
                        auth_popup_id,
                        &auth_btn,
                        egui::AboveOrBelow::Below,
                        PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(210.0);
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                            ui.label(
                                RichText::new("SOCKS5 认证 (可选)")
                                    .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                    .color(palette.text_primary),
                            );
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("用户")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.username)
                                        .desired_width(156.0)
                                        .vertical_align(egui::Align::Center)
                                        .hint_text("留空则免认证"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("密码")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.password)
                                        .password(true)
                                        .desired_width(156.0)
                                        .vertical_align(egui::Align::Center)
                                        .hint_text("可选密码"),
                                );
                            });
                            ui.horizontal(|ui| {
                                if secondary_button(ui, &palette, "完成").clicked() {
                                    ui.memory_mut(|m| m.close_popup());
                                }
                                if has_auth && ghost_button(ui, &palette, "清空", false).clicked()
                                {
                                    st.username.clear();
                                    st.password.clear();
                                }
                            });
                        },
                    );
                } else {
                    ui.label(
                        RichText::new("→")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.label(
                        RichText::new("目标")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let target_resp = ui.add(
                        egui::TextEdit::singleline(&mut st.target_addr)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(ep_w)
                            .vertical_align(egui::Align::Center)
                            .hint_text("127.0.0.1:3306"),
                    );
                    target_submitted = target_resp.lost_focus() || target_resp.has_focus();
                }

                ui.label(
                    RichText::new("备注")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                let remark_resp = ui.add(
                    egui::TextEdit::singleline(&mut st.remark)
                        .desired_width(remark_w)
                        .vertical_align(egui::Align::Center)
                        .hint_text("可选备注"),
                );

                if !creating
                    && enter_pressed
                    && ((listen_resp.lost_focus() || listen_resp.has_focus())
                        || target_submitted
                        || (remark_resp.lost_focus() || remark_resp.has_focus()))
                {
                    do_create = true;
                }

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
        });

        // Error banner (if any)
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

        // Inline L3 confirm bar when deleting a RUNNING tunnel
        let confirm_copy = state
            .workbench_store
            .get::<TunnelsState>(shell_id)
            .and_then(|s| s.pending_confirm_delete.clone());
        if let Some((confirm_id, confirm_summary)) = confirm_copy {
            let mut cancel_confirm = false;
            let strip_resp = Frame::NONE
                .fill(palette.danger_soft)
                .inner_margin(Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    let avail_w = ui.available_width();
                    if avail_w.is_finite() && avail_w > 0.0 {
                        ui.set_min_width(avail_w);
                    }
                    ui.set_min_height(metrics::CONTROL_H);
                    ui.horizontal(|ui| {
                        ui.set_min_height(metrics::CONTROL_H);
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        ui.label(
                            RichText::new("确认停止并删除运行中的隧道:")
                                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.danger),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(&confirm_summary)
                                    .monospace()
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_primary),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&confirm_summary);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            if danger_primary_button(ui, &palette, "确认删除").clicked() {
                                delete_id = Some(confirm_id.clone());
                                cancel_confirm = true;
                            }
                            if secondary_button(ui, &palette, "取消").clicked() {
                                cancel_confirm = true;
                            }
                            ui.label(
                                RichText::new("Esc 取消")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        });
                    });
                });
            let r = strip_resp.response.rect;
            ui.painter().rect_filled(
                egui::Rect::from_min_max(r.left_top(), egui::pos2(r.left() + 3.0, r.bottom())),
                CornerRadius::ZERO,
                palette.danger,
            );
            ui.painter().line_segment(
                [egui::pos2(r.left(), r.bottom()), r.right_bottom()],
                Stroke::new(metrics::STROKE_UI, palette.divider),
            );
            if cancel_confirm {
                state
                    .workbench_store
                    .get_or_default::<TunnelsState>(shell_id)
                    .pending_confirm_delete = None;
            }
        }

        // Snapshot filter/sort/selection state for the 6-column table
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

        let total_w = if ui.available_width().is_finite() {
            ui.available_width().max(16.0)
        } else {
            800.0
        };
        let total_h = if ui.available_height().is_finite() {
            ui.available_height().max(80.0)
        } else {
            420.0
        };
        let log_id_salt = format!("tun_logs_{shell_id}");
        let log_max_h = (total_h * 0.62)
            .min((total_h - 84.0).max(metrics::SUB_BAR_H))
            .max(metrics::SUB_BAR_H);
        let reserved_log_h = if logs_expanded {
            let min_h = (metrics::SUB_BAR_H + 44.0)
                .min(log_max_h)
                .max(metrics::SUB_BAR_H);
            let max_h = log_max_h.max(min_h);
            let default_h = 180.0_f32.clamp(min_h, max_h);
            ui.ctx()
                .data(|d| {
                    d.get_temp::<f32>(egui::Id::new(("wb_tunnel_logs_h", log_id_salt.as_str())))
                })
                .unwrap_or(default_h)
                .clamp(min_h, max_h)
        } else {
            metrics::SUB_BAR_H + metrics::STROKE_UI
        };
        let table_pane_h = (total_h - reserved_log_h).max(48.0);
        let table_id = format!("tun_tbl_{shell_id}");

        // Upper region: unified 6-column high-density table
        ui.allocate_ui_with_layout(
            Vec2::new(total_w, table_pane_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_height(table_pane_h);
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                ui.painter()
                    .rect_filled(ui.max_rect(), CornerRadius::ZERO, palette.bg_surface);

                workbench_table_frame(&palette)
                    .with_full_width_header_bg()
                    .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let width_bucket = (total_w / 8.0).round() as i32;
                    fn build_table<'a>(
                        ui: &'a mut Ui,
                        shell_id: &str,
                        width_bucket: i32,
                        max_scroll_h: f32,
                    ) -> TableBuilder<'a> {
                        TableBuilder::new(ui)
                            .id_salt(("tun_table_v3", shell_id, width_bucket))
                            .striped(false)
                            .resizable(true)
                            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                            .min_scrolled_height(0.0)
                            .max_scroll_height(max_scroll_h)
                            .column(Column::initial(68.0).at_least(58.0))
                            .column(Column::initial(260.0).at_least(130.0))
                            .column(Column::initial(78.0).at_least(64.0))
                            .column(Column::initial(152.0).at_least(100.0))
                            .column(Column::remainder().at_least(84.0))
                            .column(Column::exact(120.0))
                    }

                    if visible_rows.is_empty() {
                        build_table(ui, shell_id, width_bucket, metrics::TABLE_HEADER_H + 2.0)
                            .header(metrics::TABLE_HEADER_H, |mut header| {
                                for (label, col) in [
                                    ("类型", SortCol::Kind),
                                    ("监听 → 目标", SortCol::Topology),
                                    ("状态", SortCol::Status),
                                    ("流量 / 连接", SortCol::Traffic),
                                    ("备注 / 错误", SortCol::Note),
                                ] {
                                    header.col(|ui| {
                                        if wb_sortable_header_cell(
                                            ui, &palette, label, col, sort_col, sort_asc,
                                        ) {
                                            clicked_sort = Some(col);
                                        }
                                    });
                                }
                                header.col(|ui| {
                                    wb_header_cell(ui, &palette, "操作", false, 0.0);
                                });
                            })
                            .body(|_| {});
                        let empty_msg = if tunnels_all_empty {
                            "暂无隧道记录 — 选择类型并填写监听地址后按 Enter 或点击「添加并启动」"
                        } else {
                            "没有匹配当前筛选条件的隧道"
                        };
                        wb_empty_table_hint(ui, &palette, empty_msg);
                    } else {
                        let body_max_h = (table_pane_h - metrics::TABLE_HEADER_H - 2.0)
                            .max(metrics::TABLE_ROW_H);
                        let mut next_hovered: Option<usize> = None;

                        build_table(ui, shell_id, width_bucket, body_max_h)
                            .header(metrics::TABLE_HEADER_H, |mut header| {
                                for (label, col) in [
                                    ("类型", SortCol::Kind),
                                    ("监听 → 目标", SortCol::Topology),
                                    ("状态", SortCol::Status),
                                    ("流量 / 连接", SortCol::Traffic),
                                    ("备注 / 错误", SortCol::Note),
                                ] {
                                    header.col(|ui| {
                                        if wb_sortable_header_cell(
                                            ui, &palette, label, col, sort_col, sort_asc,
                                        ) {
                                            clicked_sort = Some(col);
                                        }
                                    });
                                }
                                header.col(|ui| {
                                    wb_header_cell(ui, &palette, "操作", false, 0.0);
                                });
                            })
                            .body(|body| {
                                body.rows(metrics::TABLE_ROW_H, visible_rows.len(), |mut row| {
                                    let row_idx = row.index();
                                    let item = &visible_rows[row_idx];
                                    let is_sel = selected_id.as_deref() == Some(item.id.as_str());
                                    let active = is_active_status(&item.status);
                                    let is_socks5 = item.kind.eq_ignore_ascii_case("socks5");
                                    let listen_ep =
                                        format_endpoint(&item.listen_host, item.listen_port);
                                    let target_ep =
                                        format_endpoint(&item.target_host, item.target_port);
                                    let topology = wb_tunnel_endpoint_summary(
                                        &item.kind,
                                        &item.listen_host,
                                        item.listen_port,
                                        &item.target_host,
                                        item.target_port,
                                    );
                                    let created_str = format_ms_datetime(item.created_at_ms);

                                    let mut bind_row = |ui: &Ui, resp: egui::Response| {
                                        if resp.hovered() || ui.rect_contains_pointer(resp.rect) {
                                            next_hovered = Some(row_idx);
                                        }
                                        if resp.clicked() {
                                            next_selected = Some(item.id.clone());
                                        }
                                        resp.context_menu(|ui| {
                                            if ui.button("复制拓扑 (监听 → 目标)").clicked()
                                            {
                                                copy_req = Some(topology.clone());
                                                ui.close_menu();
                                            }
                                            if ui.button("复制监听地址").clicked() {
                                                copy_req = Some(listen_ep.clone());
                                                ui.close_menu();
                                            }
                                            if !is_socks5
                                                && target_ep != "-"
                                                && ui.button("复制目标地址").clicked()
                                            {
                                                copy_req = Some(target_ep.clone());
                                                ui.close_menu();
                                            }
                                            if is_socks5 {
                                                if ui.button("复制 curl -x socks5://...").clicked()
                                                {
                                                    let h = connect_host_url(&item.listen_host);
                                                    copy_req = Some(format!(
                                                        "curl -x socks5://{h}:{} http://127.0.0.1/",
                                                        item.listen_port
                                                    ));
                                                    ui.close_menu();
                                                }
                                            } else {
                                                let host = connect_host(&item.listen_host);
                                                if ui.button("复制 nc 连接命令").clicked() {
                                                    copy_req = Some(format!(
                                                        "nc -nv {host} {}",
                                                        item.listen_port
                                                    ));
                                                    ui.close_menu();
                                                }
                                                if ui.button("复制 ssh 连接命令").clicked() {
                                                    copy_req = Some(format!(
                                                        "ssh -p {} user@{host}",
                                                        item.listen_port
                                                    ));
                                                    ui.close_menu();
                                                }
                                            }
                                            ui.separator();
                                            if ui.button("筛选此隧道日志").clicked() {
                                                filter_log_id = Some(item.id.clone());
                                                ui.close_menu();
                                            }
                                            ui.separator();
                                            if active {
                                                if ui.button("停止隧道").clicked() {
                                                    stop_id = Some(item.id.clone());
                                                    ui.close_menu();
                                                }
                                            } else if ui.button("启动隧道").clicked() {
                                                start_id = Some(item.id.clone());
                                                ui.close_menu();
                                            }
                                            if ui.button("删除隧道").clicked() {
                                                if active {
                                                    request_confirm_delete =
                                                        Some((item.id.clone(), topology.clone()));
                                                } else {
                                                    delete_id = Some(item.id.clone());
                                                }
                                                ui.close_menu();
                                            }
                                        });
                                    };

                                    // Col 1: Type short tag
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tun_type", shell_id, row_idx)),
                                            &table_id,
                                            is_sel,
                                            true,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        paint_type_tag(ui, &palette, &item.kind, &item.id);
                                        bind_row(ui, resp);
                                    });

                                    // Col 2: Single-column Topology
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tun_topo", shell_id, row_idx)),
                                            &table_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        let mut topo_tip = format!(
                                            "{topology}\n编号: {}\n创建时间: {created_str}",
                                            item.id
                                        );
                                        if show_all_shells && !item.shell_id.is_empty() {
                                            topo_tip
                                                .push_str(&format!("\n目标: {}", item.shell_id));
                                        }
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&topology)
                                                    .monospace()
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_primary),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        )
                                        .on_hover_text(topo_tip);
                                        bind_row(ui, resp);
                                    });

                                    // Col 3: Status dot + concise label
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tun_stat", shell_id, row_idx)),
                                            &table_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        let (st_label, dot_c, txt_c) =
                                            status_display(&item.status, &palette);
                                        ui.add_space(8.0);
                                        paint_status_dot(ui, dot_c);
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(st_label)
                                                    .size(metrics::FONT_SM)
                                                    .color(txt_c),
                                            )
                                            .selectable(false),
                                        )
                                        .on_hover_text(
                                            format!(
                                                "状态: {}\n创建时间: {created_str}",
                                                item.status
                                            ),
                                        );
                                        bind_row(ui, resp);
                                    });

                                    // Col 4: Traffic / Active Connections (right-aligned mono)
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tun_tr", shell_id, row_idx)),
                                            &table_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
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
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.add_space(8.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(traffic_str)
                                                            .monospace()
                                                            .size(metrics::FONT_SM)
                                                            .color(
                                                                if item.active_connections > 0 {
                                                                    palette.text_primary
                                                                } else {
                                                                    palette.text_muted
                                                                },
                                                            ),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                )
                                                .on_hover_text(traffic_tip);
                                            },
                                        );
                                        bind_row(ui, resp);
                                    });

                                    // Col 5: Note / Error (truncated with full hover tooltip)
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tun_note", shell_id, row_idx)),
                                            &table_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(8.0);
                                        let (text, is_err) = note_text(item);
                                        if text.is_empty() {
                                            if show_all_shells
                                                && !item.shell_id.is_empty()
                                                && item.shell_id != shell_id
                                            {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(format!(
                                                            "[{}]",
                                                            item.shell_id
                                                        ))
                                                        .monospace()
                                                        .size(metrics::FONT_SM)
                                                        .color(palette.text_muted),
                                                    )
                                                    .truncate()
                                                    .selectable(false),
                                                )
                                                .on_hover_text(format!(
                                                    "所属目标: {}",
                                                    item.shell_id
                                                ));
                                            } else {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new("—")
                                                            .size(metrics::FONT_SM)
                                                            .color(palette.text_disabled),
                                                    )
                                                    .selectable(false),
                                                );
                                            }
                                        } else {
                                            let mut tooltip = if is_err && !item.remark.is_empty() {
                                                format!("错误: {text}\n备注: {}", item.remark)
                                            } else {
                                                text.to_string()
                                            };
                                            if show_all_shells && !item.shell_id.is_empty() {
                                                tooltip.push_str(&format!(
                                                    "\n所属目标: {}",
                                                    item.shell_id
                                                ));
                                            }
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(text)
                                                        .size(metrics::FONT_SM)
                                                        .color(if is_err {
                                                            palette.danger
                                                        } else {
                                                            palette.text_muted
                                                        }),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            )
                                            .on_hover_text(tooltip);
                                        }
                                        bind_row(ui, resp);
                                    });

                                    // Col 6: Actions (停止/启动 + 日志 + L1 × ghost delete)
                                    let mut row_op: Option<u8> = None;
                                    row.col(|ui| {
                                        let resp = wb_table_cell_bg_hover(
                                            ui,
                                            &palette,
                                            egui::Id::new(("tun_op", shell_id, row_idx)),
                                            &table_id,
                                            is_sel,
                                            false,
                                            row_idx,
                                        );
                                        ui.add_space(6.0);
                                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                                        if active {
                                            if row_action_button(ui, &palette, "停止", false)
                                                .clicked()
                                            {
                                                row_op = Some(1);
                                            }
                                        } else if row_action_button(ui, &palette, "启动", false)
                                            .clicked()
                                        {
                                            row_op = Some(2);
                                        }
                                        let log_active = logs_expanded && active_log_tid == item.id;
                                        if row_action_button(ui, &palette, "日志", log_active)
                                            .clicked()
                                        {
                                            row_op = Some(3);
                                        }
                                        if row_delete_ghost_button(
                                            ui,
                                            &palette,
                                            if active {
                                                "删除隧道 (运行中将二次确认)"
                                            } else {
                                                "删除隧道"
                                            },
                                        )
                                        .clicked()
                                        {
                                            row_op = Some(4);
                                        }
                                        bind_row(ui, resp);
                                    });
                                    match row_op {
                                        Some(1) => stop_id = Some(item.id.clone()),
                                        Some(2) => start_id = Some(item.id.clone()),
                                        Some(3) => filter_log_id = Some(item.id.clone()),
                                        Some(4) => {
                                            if active {
                                                request_confirm_delete =
                                                    Some((item.id.clone(), topology));
                                            } else {
                                                delete_id = Some(item.id.clone());
                                            }
                                        }
                                        _ => {}
                                    }
                                });
                            });
                        set_table_hovered_row(ui, &table_id, next_hovered);
                    }
                });
            },
        );

        if let Some(tid) = filter_log_id {
            let st = state
                .workbench_store
                .get_or_default::<TunnelsState>(shell_id);
            st.selected_log_tunnel_id = tid;
            st.logs_expanded = true;
            do_refresh_logs = true;
            ui.ctx().request_repaint();
        }

        // Bottom region: unified collapsible & draggable tunnel logs drawer
        {
            let st = state
                .workbench_store
                .get_or_default::<TunnelsState>(shell_id);
            let was_expanded = st.logs_expanded;
            let logs_loading = st.pending_logs.is_some();
            let logs_refresh = wb_tunnel_logs_panel(
                ui,
                &palette,
                TunnelLogsPanelSpec {
                    id_salt: &log_id_salt,
                    title: "隧道日志",
                    all_filter_label: "全部隧道",
                    empty_hint: "暂无隧道日志 — 启动代理隧道并产生流量后将自动记录",
                    loading: logs_loading,
                    max_height: log_max_h,
                },
                &mut st.logs_expanded,
                &mut st.selected_log_tunnel_id,
                &st.tunnels,
                &st.logs,
            );
            if logs_refresh || (!was_expanded && st.logs_expanded) {
                do_refresh_logs = true;
            }
            if was_expanded != st.logs_expanded {
                ui.ctx().request_repaint();
            }
        }
    });

    if let Some(col) = clicked_sort {
        let st = state
            .workbench_store
            .get_or_default::<TunnelsState>(shell_id);
        if st.sort_col == col {
            st.sort_asc = !st.sort_asc;
        } else {
            st.sort_col = col;
            st.sort_asc = true;
        }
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
        copy_to_clipboard(ui.ctx(), &txt);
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
                        st.pending_create = Some(
                            backend.create_tunnel(CreateTunnelInput {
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
        ui.ctx().request_repaint_after(Duration::from_secs(5));
    }
}
