//! Window 1 MainActivity full-bleed dense target table.

use std::cmp::Ordering;
use std::collections::HashSet;

use egui::{
    pos2, Align, CornerRadius, FontId, Frame, Layout, Margin, Modifiers, Rect, RichText, Sense,
    Stroke, Ui, Vec2,
};
use egui_extras::{Column, TableBuilder};

use crate::backend::{PublicShellProfile, RuntimeKind};
use crate::ui::components::{
    ghost_button, hline, paint_table_header_bg, secondary_button, sidebar_nav_item,
    target_status_dot, BadgeTone,
};
use crate::ui::pages::{
    get_table_hovered_row, paint_table_cell_bg, save_page_state, set_table_hovered_row,
    sort_header_button, take_page_state,
};
use crate::ui::state::{
    BatchTestProgress, DesktopAppState, TargetConnState, UiEvent, WorkbenchTab,
};
use crate::ui::theme::{self, metrics, Palette};

pub const STATE_KEY: &str = "page:home";

const SIDEBAR_MIN_WINDOW_W: f32 = 980.0;
const RUNTIME_ORDER: [RuntimeKind; 4] = [
    RuntimeKind::Java,
    RuntimeKind::NetFramework,
    RuntimeKind::NetCore,
    RuntimeKind::NodeJs,
];

const DB_KIND_ORDER: [(&str, &str); 4] = [
    ("sqlserver", "SQL Server"),
    ("oracle", "Oracle"),
    ("mysql", "MySQL"),
    ("postgres", "PostgreSQL"),
];

fn runtime_display_name(rt: RuntimeKind) -> &'static str {
    match rt {
        RuntimeKind::Java => "Java",
        RuntimeKind::NetFramework => ".NET Framework",
        RuntimeKind::NetCore => ".NET Core",
        RuntimeKind::NodeJs => "Node.js",
        RuntimeKind::Php => "PHP",
        RuntimeKind::Asp => "ASP",
        RuntimeKind::Aspx => "ASPX",
    }
}

fn is_database_shell(shell: &PublicShellProfile) -> bool {
    shell.payload.eq_ignore_ascii_case("dbshell")
        || shell.url.trim().to_ascii_lowercase().starts_with("jdbc:")
}

fn database_kind_key(shell: &PublicShellProfile) -> &'static str {
    let url = shell.url.trim().to_ascii_lowercase();
    if url.starts_with("jdbc:sqlserver:") {
        "sqlserver"
    } else if url.starts_with("jdbc:oracle:") {
        "oracle"
    } else if url.starts_with("jdbc:mysql:") {
        "mysql"
    } else if url.starts_with("jdbc:postgresql:") {
        "postgres"
    } else {
        "other"
    }
}

fn database_kind_label(kind: &str) -> &'static str {
    match kind {
        "sqlserver" => "SQL Server",
        "oracle" => "Oracle",
        "mysql" => "MySQL",
        "postgres" => "PostgreSQL",
        _ => "其他数据库",
    }
}

fn shell_payload_label(shell: &PublicShellProfile) -> &'static str {
    if is_database_shell(shell) {
        database_kind_label(database_kind_key(shell))
    } else {
        runtime_display_name(shell.runtime)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetSortCol {
    Status,
    #[default]
    Remark,
    Url,
    Runtime,
    Profile,
    Proxy,
    Latency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeStatusFilter {
    #[default]
    All,
    Online,
    Offline,
    Unknown,
    Opened,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbShellFilter {
    All,
    Kind(&'static str),
}

#[derive(Default)]
pub struct HomePageState {
    pub sort_col: TargetSortCol,
    pub sort_asc: bool,
    pub status_filter: HomeStatusFilter,
    pub runtime_filter: Option<RuntimeKind>,
    pub db_filter: Option<DbShellFilter>,
    pub selection_anchor: Option<String>,
    initialized: bool,
}

impl HomePageState {
    pub fn has_filters(&self) -> bool {
        self.status_filter != HomeStatusFilter::All
            || self.runtime_filter.is_some()
            || self.db_filter.is_some()
    }

    pub fn clear_filters(&mut self) {
        self.status_filter = HomeStatusFilter::All;
        self.runtime_filter = None;
        self.db_filter = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CellTone {
    Primary,
    Muted,
    Danger,
}

struct RowClick {
    row_idx: usize,
    sid: String,
    secondary: bool,
    modifiers: Modifiers,
}

#[derive(Default)]
struct TableActions {
    clicked: Option<RowClick>,
    double_clicked_open: Option<(String, Option<WorkbenchTab>)>,
    test: Option<String>,
    test_modal: Option<String>,
    edit: Option<String>,
    clone_target: Option<String>,
    share_link: Option<String>,
    delete: Option<String>,
    close_session: Option<String>,
    copy_text: Option<String>,
    batch_test_selected: bool,
    cancel_batch_test: bool,
    copy_selected_urls: bool,
    export_selected_json: bool,
    collapse_selection: bool,
    clear_filters: bool,
    new_shell: bool,
    new_database_shell: bool,
    import: bool,
    refresh: bool,
}

struct RowCtx<'a> {
    row_idx: usize,
    palette: &'a Palette,
    sid: &'a str,
    url: &'a str,
    tsv_line: &'a str,
    is_sel: bool,
    is_hov: bool,
    win_open: bool,
    is_multi_selected: bool,
    selected_count: usize,
}

struct TextCellSpec<'a> {
    col_salt: u8,
    text: &'a str,
    monospace: bool,
    tone: CellTone,
    show_tooltip: bool,
}

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut page = take_page_state::<HomePageState>(state, STATE_KEY);
    if !page.initialized {
        page.initialized = true;
        page.sort_asc = true;
    }

    let palette = state.palette();
    let q = state.global_search.trim().to_ascii_lowercase();

    let mut rows: Vec<(PublicShellProfile, TargetConnState)> = state
        .shells
        .iter()
        .filter_map(|s| {
            let conn = state.shell_states.get(&s.id).cloned().unwrap_or_default();
            let status_ok = match page.status_filter {
                HomeStatusFilter::All => true,
                HomeStatusFilter::Online => matches!(conn, TargetConnState::Online { .. }),
                HomeStatusFilter::Offline => matches!(conn, TargetConnState::Offline { .. }),
                HomeStatusFilter::Unknown => {
                    matches!(conn, TargetConnState::Unknown | TargetConnState::Testing)
                }
                HomeStatusFilter::Opened => state.is_target_window_open(&s.id),
            };
            if !status_ok {
                return None;
            }
            let is_db = is_database_shell(s);
            if let Some(db_filter) = &page.db_filter {
                if !is_db {
                    return None;
                }
                if let DbShellFilter::Kind(kind) = db_filter {
                    if database_kind_key(s) != *kind {
                        return None;
                    }
                }
            } else if let Some(rt) = page.runtime_filter {
                if is_db || s.runtime != rt {
                    return None;
                }
            }
            let proxy_txt = format_proxy(s);
            let query_ok = q.is_empty()
                || s.remark.to_ascii_lowercase().contains(&q)
                || s.url.to_ascii_lowercase().contains(&q)
                || s.runtime.as_str().contains(&q)
                || s.payload.to_ascii_lowercase().contains(&q)
                || s.cryption.to_ascii_lowercase().contains(&q)
                || s.c2_profile.to_ascii_lowercase().contains(&q)
                || proxy_txt.to_ascii_lowercase().contains(&q);
            if query_ok {
                Some((s.clone(), conn))
            } else {
                None
            }
        })
        .collect();

    sort_rows(&mut rows, page.sort_col, page.sort_asc);
    reconcile_visible_selection(state, &mut page, &rows);
    handle_home_keyboard(ui, state, &mut page, &rows);

    let avail_w = ui.available_width().max(1.0);
    let avail_h = ui.available_height().max(180.0);
    let show_sidebar = state.sidebar_open && avail_w >= SIDEBAR_MIN_WINDOW_W;

    if show_sidebar {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                Vec2::new(metrics::SIDEBAR_NAV_W, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_filter_sidebar(ui, &palette, state, &mut page, avail_h);
                },
            );
            let right_w = (avail_w - metrics::SIDEBAR_NAV_W).max(320.0);
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, avail_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    render_main_table_pane(ui, &palette, state, &mut page, &rows);
                },
            );
        });
    } else {
        render_main_table_pane(ui, &palette, state, &mut page, &rows);
    }

    save_page_state(state, STATE_KEY, page);
}

fn reconcile_visible_selection(
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    let visible_ids: HashSet<&str> = rows.iter().map(|(s, _)| s.id.as_str()).collect();
    state
        .selected_shell_ids
        .retain(|id| visible_ids.contains(id.as_str()));

    if let Some(ref sid) = state.selected_shell_id {
        if visible_ids.contains(sid.as_str()) {
            if state.selected_shell_ids.is_empty() {
                state.selected_shell_ids.insert(sid.clone());
            }
        } else {
            let fallback = rows
                .iter()
                .find(|(s, _)| state.selected_shell_ids.contains(&s.id))
                .map(|(s, _)| s.id.clone());
            if let Some(id) = fallback {
                state.selected_shell_id = Some(id);
            } else {
                state.select_single_shell(rows.first().map(|(s, _)| s.id.clone()));
            }
        }
    } else if let Some(first_selected) = rows
        .iter()
        .find(|(s, _)| state.selected_shell_ids.contains(&s.id))
        .map(|(s, _)| s.id.clone())
    {
        state.selected_shell_id = Some(first_selected);
    } else {
        state.select_single_shell(rows.first().map(|(s, _)| s.id.clone()));
    }

    if !page
        .selection_anchor
        .as_deref()
        .is_some_and(|a| visible_ids.contains(a))
    {
        page.selection_anchor = state.selected_shell_id.clone();
    }
}

fn selected_ids_in_order(
    rows: &[(PublicShellProfile, TargetConnState)],
    state: &DesktopAppState,
) -> Vec<String> {
    let mut ids: Vec<String> = rows
        .iter()
        .filter(|(s, _)| state.selected_shell_ids.contains(&s.id))
        .map(|(s, _)| s.id.clone())
        .collect();
    if ids.is_empty() {
        if let Some(ref sid) = state.selected_shell_id {
            if rows.iter().any(|(s, _)| &s.id == sid) {
                ids.push(sid.clone());
            }
        }
    }
    ids
}

fn selected_urls_joined(
    rows: &[(PublicShellProfile, TargetConnState)],
    state: &DesktopAppState,
) -> Option<String> {
    let ids: HashSet<String> = selected_ids_in_order(rows, state).into_iter().collect();
    let urls: Vec<&str> = rows
        .iter()
        .filter(|(s, _)| ids.contains(&s.id))
        .map(|(s, _)| s.url.as_str())
        .collect();
    if urls.is_empty() {
        None
    } else {
        Some(urls.join("\n"))
    }
}

fn select_visible_range(
    state: &mut DesktopAppState,
    rows: &[(PublicShellProfile, TargetConnState)],
    anchor_id: Option<&str>,
    target_idx: usize,
    keep_existing: bool,
) {
    if rows.is_empty() {
        return;
    }
    let clamped = target_idx.min(rows.len() - 1);
    let anchor_idx = anchor_id
        .and_then(|aid| rows.iter().position(|(s, _)| s.id == aid))
        .unwrap_or(clamped);
    let (lo, hi) = if anchor_idx <= clamped {
        (anchor_idx, clamped)
    } else {
        (clamped, anchor_idx)
    };
    if !keep_existing {
        state.selected_shell_ids.clear();
    }
    for (s, _) in &rows[lo..=hi] {
        state.selected_shell_ids.insert(s.id.clone());
    }
    state.selected_shell_id = Some(rows[clamped].0.id.clone());
}

fn handle_home_keyboard(
    ui: &Ui,
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    if ui.ctx().wants_keyboard_input() {
        return;
    }

    let (
        arrow_down,
        arrow_up,
        shift_held,
        enter_pressed,
        delete_pressed,
        select_all,
        copy_pressed,
        test_pressed,
        esc_pressed,
    ) = ui.input(|i| {
        let cmd_plain = i.modifiers.command && !i.modifiers.shift && !i.modifiers.alt;
        let copy_event = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
        (
            i.key_pressed(egui::Key::ArrowDown),
            i.key_pressed(egui::Key::ArrowUp),
            i.modifiers.shift,
            !i.modifiers.command && !i.modifiers.alt && i.key_pressed(egui::Key::Enter),
            !i.modifiers.command && !i.modifiers.alt && i.key_pressed(egui::Key::Delete),
            cmd_plain && i.key_pressed(egui::Key::A),
            copy_event || (cmd_plain && i.key_pressed(egui::Key::C)),
            cmd_plain && i.key_pressed(egui::Key::T),
            !i.modifiers.any() && i.key_pressed(egui::Key::Escape),
        )
    });

    if esc_pressed {
        if state.selected_shell_ids.len() > 1 {
            let primary = state
                .selected_shell_id
                .clone()
                .or_else(|| rows.first().map(|(s, _)| s.id.clone()));
            state.select_single_shell(primary.clone());
            page.selection_anchor = primary;
        } else if page.has_filters() || !state.global_search.is_empty() {
            page.clear_filters();
            state.global_search.clear();
        }
        return;
    }

    if rows.is_empty() {
        return;
    }

    let current_idx = state
        .selected_shell_id
        .as_deref()
        .and_then(|sid| rows.iter().position(|(s, _)| s.id == sid));

    if arrow_down {
        let next_idx = current_idx
            .map(|i| (i + 1).min(rows.len() - 1))
            .unwrap_or(0);
        if shift_held {
            let anchor = page
                .selection_anchor
                .clone()
                .or_else(|| state.selected_shell_id.clone());
            select_visible_range(state, rows, anchor.as_deref(), next_idx, false);
        } else {
            let next_id = rows[next_idx].0.id.clone();
            state.select_single_shell(Some(next_id.clone()));
            page.selection_anchor = Some(next_id);
        }
    } else if arrow_up {
        let prev_idx = current_idx.map(|i| i.saturating_sub(1)).unwrap_or(0);
        if shift_held {
            let anchor = page
                .selection_anchor
                .clone()
                .or_else(|| state.selected_shell_id.clone());
            select_visible_range(state, rows, anchor.as_deref(), prev_idx, false);
        } else {
            let prev_id = rows[prev_idx].0.id.clone();
            state.select_single_shell(Some(prev_id.clone()));
            page.selection_anchor = Some(prev_id);
        }
    } else if select_all {
        state.selected_shell_ids = rows.iter().map(|(s, _)| s.id.clone()).collect();
        if state.selected_shell_id.is_none() {
            state.selected_shell_id = rows.first().map(|(s, _)| s.id.clone());
        }
    } else if copy_pressed {
        if let Some(urls) = selected_urls_joined(rows, state) {
            state.emit_event(UiEvent::CopyText(urls));
        }
    } else if test_pressed {
        let ids = selected_ids_in_order(rows, state);
        if ids.len() > 1 {
            state.emit_event(UiEvent::BatchTestShells(ids));
        } else if let Some(sid) = ids.into_iter().next() {
            state.emit_event(UiEvent::TestShell(sid));
        }
    } else if let Some(ref sid) = state.selected_shell_id {
        if enter_pressed {
            state.emit_event(UiEvent::OpenWorkbench {
                shell_id: sid.clone(),
                tab: None,
            });
        } else if delete_pressed {
            state.emit_event(UiEvent::ConfirmDeleteShell(sid.clone()));
        }
    }
}

fn render_filter_sidebar(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    avail_h: f32,
) {
    let total_count = state.shells.len();
    let mut online_count = 0usize;
    let mut offline_count = 0usize;
    let mut unknown_count = 0usize;
    let mut opened_count = 0usize;
    let mut runtime_counts = [0usize; RUNTIME_ORDER.len()];
    let mut db_count = 0usize;
    let mut db_kind_counts = [0usize; DB_KIND_ORDER.len()];

    for shell in &state.shells {
        match state.shell_states.get(&shell.id) {
            Some(TargetConnState::Online { .. }) => online_count += 1,
            Some(TargetConnState::Offline { .. }) => offline_count += 1,
            _ => unknown_count += 1,
        }
        if state.is_target_window_open(&shell.id) {
            opened_count += 1;
        }
        if is_database_shell(shell) {
            db_count += 1;
            let kind = database_kind_key(shell);
            if let Some(idx) = DB_KIND_ORDER.iter().position(|(k, _)| *k == kind) {
                db_kind_counts[idx] += 1;
            }
        } else if let Some(idx) = RUNTIME_ORDER.iter().position(|r| *r == shell.runtime) {
            runtime_counts[idx] += 1;
        }
    }

    let has_any_filter = page.has_filters() || !state.global_search.is_empty();

    let resp = Frame::NONE
        .fill(palette.bg_base)
        .inner_margin(Margin::symmetric(8, 8))
        .show(ui, |ui| {
            ui.set_min_width((metrics::SIDEBAR_NAV_W - 16.0).max(80.0));
            ui.set_min_height((avail_h - 16.0).max(120.0));

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("筛选")
                        .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                        .color(palette.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(has_any_filter, |ui| {
                            ghost_button(ui, palette, "重置", false)
                        })
                        .inner
                        .clicked()
                    {
                        page.clear_filters();
                        state.global_search.clear();
                    }
                });
            });
            ui.add_space(4.0);
            hline(ui, palette);
            ui.add_space(6.0);

            egui::ScrollArea::vertical()
                .id_salt("home_filter_sidebar_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;

                    ui.label(
                        RichText::new("状态")
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.text_muted),
                    );
                    ui.add_space(2.0);

                    let status_items: [(&str, HomeStatusFilter, usize); 4] = [
                        ("全部", HomeStatusFilter::All, total_count),
                        ("在线", HomeStatusFilter::Online, online_count),
                        ("离线", HomeStatusFilter::Offline, offline_count),
                        ("未检测", HomeStatusFilter::Unknown, unknown_count),
                    ];
                    for (label, filter, count) in status_items {
                        if sidebar_nav_item(
                            ui,
                            palette,
                            label,
                            Some(count),
                            page.status_filter == filter,
                        )
                        .clicked()
                        {
                            page.status_filter = filter;
                        }
                    }
                    if (opened_count > 0 || page.status_filter == HomeStatusFilter::Opened)
                        && sidebar_nav_item(
                            ui,
                            palette,
                            "已开窗",
                            Some(opened_count),
                            page.status_filter == HomeStatusFilter::Opened,
                        )
                        .clicked()
                    {
                        page.status_filter = if page.status_filter == HomeStatusFilter::Opened {
                            HomeStatusFilter::All
                        } else {
                            HomeStatusFilter::Opened
                        };
                    }

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("载荷")
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.text_muted),
                    );
                    ui.add_space(2.0);

                    let payload_all_active =
                        page.runtime_filter.is_none() && page.db_filter.is_none();
                    if sidebar_nav_item(
                        ui,
                        palette,
                        "全部",
                        Some(total_count),
                        payload_all_active,
                    )
                    .clicked()
                    {
                        page.runtime_filter = None;
                        page.db_filter = None;
                    }
                    for (idx, rt) in RUNTIME_ORDER.iter().copied().enumerate() {
                        let count = runtime_counts[idx];
                        if count == 0 && page.runtime_filter != Some(rt) {
                            continue;
                        }
                        let active =
                            page.runtime_filter == Some(rt) && page.db_filter.is_none();
                        if sidebar_nav_item(
                            ui,
                            palette,
                            runtime_display_name(rt),
                            Some(count),
                            active,
                        )
                        .clicked()
                        {
                            page.db_filter = None;
                            page.runtime_filter = if active { None } else { Some(rt) };
                        }
                    }

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("数据库")
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.text_muted),
                    );
                    ui.add_space(2.0);

                    let db_all_active = matches!(page.db_filter, Some(DbShellFilter::All));
                    if sidebar_nav_item(ui, palette, "全部", Some(db_count), db_all_active).clicked()
                    {
                        page.runtime_filter = None;
                        page.db_filter = if db_all_active {
                            None
                        } else {
                            Some(DbShellFilter::All)
                        };
                    }
                    for (idx, (key, label)) in DB_KIND_ORDER.iter().copied().enumerate() {
                        let count = db_kind_counts[idx];
                        let active = matches!(
                            &page.db_filter,
                            Some(DbShellFilter::Kind(k)) if *k == key
                        );
                        if count == 0 && !active {
                            continue;
                        }
                        if sidebar_nav_item(ui, palette, label, Some(count), active).clicked() {
                            page.runtime_filter = None;
                            page.db_filter = if active {
                                None
                            } else {
                                Some(DbShellFilter::Kind(key))
                            };
                        }
                    }
                });
        });

    let r = resp.response.rect;
    ui.painter().line_segment(
        [pos2(r.right(), r.top()), pos2(r.right(), r.bottom())],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
}

fn render_main_table_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    let mut actions = TableActions::default();

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        render_context_strip(ui, palette, state, &mut actions);
        render_full_bleed_table(ui, palette, state, page, rows, &mut actions);
    });

    apply_table_actions(state, page, rows, actions);
}

fn render_context_strip(
    ui: &mut Ui,
    palette: &Palette,
    state: &DesktopAppState,
    actions: &mut TableActions,
) {
    let batch_snapshot = state.batch_test_progress.clone();
    let selected_count = state.selected_shell_ids.len();
    if batch_snapshot.is_none() && selected_count <= 1 {
        return;
    }

    let is_batch = batch_snapshot.is_some();
    let resp = Frame::NONE
        .fill(palette.bg_elevated)
        .inner_margin(Margin::symmetric(8, 1))
        .show(ui, |ui| {
            let avail_w = ui.available_width();
            if avail_w.is_finite() && avail_w > 0.0 {
                ui.set_min_width(avail_w);
            }
            ui.set_min_height((metrics::SUB_BAR_H - 2.0).max(metrics::CONTROL_H));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if let Some(ref prog) = batch_snapshot {
                    render_batch_progress_contents(ui, palette, prog, actions);
                } else {
                    render_multiselect_contents(ui, palette, selected_count, actions);
                }
            });
        });

    let r = resp.response.rect;
    ui.painter().line_segment(
        [pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );
    if !is_batch && selected_count > 1 {
        let bar = Rect::from_min_max(r.left_top(), pos2(r.left() + 2.5, r.bottom()));
        ui.painter().rect_filled(bar, 0.0, palette.accent);
    }
}

fn render_batch_progress_contents(
    ui: &mut Ui,
    palette: &Palette,
    prog: &BatchTestProgress,
    actions: &mut TableActions,
) {
    let running =
        !prog.cancelled && (prog.completed < prog.total || !prog.remaining_ids.is_empty());
    if running {
        ui.add(egui::Spinner::new().size(12.0));
    }

    let (bar_alloc, _) =
        ui.allocate_exact_size(Vec2::new(76.0, metrics::CONTROL_H), Sense::hover());
    if ui.is_rect_visible(bar_alloc) {
        let track = Rect::from_center_size(bar_alloc.center(), Vec2::new(76.0, 5.0));
        ui.painter()
            .rect_filled(track, CornerRadius::same(2), palette.border);
        let ratio = if prog.total == 0 {
            0.0
        } else {
            (prog.completed as f32 / prog.total as f32).clamp(0.0, 1.0)
        };
        let fill_w = (track.width() * ratio).max(if prog.completed > 0 { 2.0 } else { 0.0 });
        if fill_w > 0.0 {
            let fill = Rect::from_min_size(track.min, Vec2::new(fill_w, track.height()));
            ui.painter()
                .rect_filled(fill, CornerRadius::same(2), palette.accent);
        }
    }

    ui.label(
        RichText::new(format!("批量测试 {}/{}", prog.completed, prog.total))
            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
            .color(palette.text_primary),
    );
    ui.label(
        RichText::new("·")
            .size(metrics::FONT_SM)
            .color(palette.text_muted),
    );
    ui.label(
        RichText::new(format!("在线 {}", prog.online))
            .size(metrics::FONT_SM)
            .color(palette.success),
    );
    ui.label(
        RichText::new("·")
            .size(metrics::FONT_SM)
            .color(palette.text_muted),
    );
    ui.label(
        RichText::new(format!("离线 {}", prog.offline))
            .size(metrics::FONT_SM)
            .color(palette.danger),
    );
    if prog.cancelled {
        ui.label(
            RichText::new("已取消剩余")
                .size(metrics::FONT_SM)
                .color(palette.text_muted),
        );
    }

    if running {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if secondary_button(ui, palette, "取消剩余").clicked() {
                actions.cancel_batch_test = true;
            }
        });
    }
}

fn render_multiselect_contents(
    ui: &mut Ui,
    palette: &Palette,
    selected_count: usize,
    actions: &mut TableActions,
) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(format!("已选 {selected_count} 项"))
            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
            .color(palette.text_primary),
    );
    if secondary_button(ui, palette, "批量测试").clicked() {
        actions.batch_test_selected = true;
    }
    if ghost_button(ui, palette, "复制 URL", false).clicked() {
        actions.copy_selected_urls = true;
    }
    if ghost_button(ui, palette, "导出 JSON", false).clicked() {
        actions.export_selected_json = true;
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ghost_button(ui, palette, "取消选择", false).clicked() {
            actions.collapse_selection = true;
        }
    });
}

fn render_full_bleed_table(
    ui: &mut Ui,
    palette: &Palette,
    state: &DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
    actions: &mut TableActions,
) {
    let avail_h = ui.available_height().max(140.0);
    let prev_hover = get_table_hovered_row(ui, "home_targets_main_table");
    let mut next_hover: Option<usize> = None;
    let selected_count = state.selected_shell_ids.len();

    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(avail_h);

            let scroll_max = (avail_h - metrics::TABLE_HEADER_H - 4.0).max(80.0);
            let min_tbl_w = ui.available_width().max(920.0);
            egui::ScrollArea::horizontal()
                .id_salt("home_targets_table_hscroll")
                .max_height(avail_h)
                .auto_shrink([false, true])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    ui.set_min_width(min_tbl_w);
                    ui.spacing_mut().item_spacing.x = 0.0;
                    TableBuilder::new(ui)
                        .id_salt("home_targets_main_table")
                        .striped(false)
                        .resizable(true)
                        .cell_layout(Layout::left_to_right(Align::Center))
                        .max_scroll_height(scroll_max)
                        .column(Column::initial(80.0).at_least(72.0))
                        .column(Column::initial(196.0).at_least(110.0))
                        .column(Column::remainder().at_least(180.0))
                        .column(Column::initial(108.0).at_least(76.0))
                        .column(Column::initial(120.0).at_least(84.0))
                        .column(Column::initial(168.0).at_least(96.0))
                        .column(Column::initial(68.0).at_least(56.0))
                        .header(metrics::TABLE_HEADER_H, |mut header| {
                            let cols = [
                                ("状态", TargetSortCol::Status, false),
                                ("备注", TargetSortCol::Remark, false),
                                ("URL", TargetSortCol::Url, false),
                                ("载荷", TargetSortCol::Runtime, false),
                                ("流量配置", TargetSortCol::Profile, false),
                                ("代理", TargetSortCol::Proxy, false),
                                ("延迟", TargetSortCol::Latency, true),
                            ];
                            for (title, sc, right_align) in cols {
                                header.col(|ui| {
                                    paint_table_header_bg(ui, palette);
                                    if right_align {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.add_space(8.0);
                                                if sort_header_button(
                                                    ui,
                                                    palette,
                                                    title,
                                                    sc,
                                                    page.sort_col,
                                                    page.sort_asc,
                                                ) {
                                                    toggle_sort(page, sc);
                                                }
                                            },
                                        );
                                    } else {
                                        ui.add_space(6.0);
                                        if sort_header_button(
                                            ui,
                                            palette,
                                            title,
                                            sc,
                                            page.sort_col,
                                            page.sort_asc,
                                        ) {
                                            toggle_sort(page, sc);
                                        }
                                    }
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(metrics::TABLE_ROW_H, rows.len(), |mut row| {
                                let row_idx = row.index();
                                let (shell, conn) = &rows[row_idx];
                                let is_sel = state.selected_shell_ids.contains(shell.id.as_str())
                                    || state.selected_shell_id.as_deref()
                                        == Some(shell.id.as_str());
                                let is_hov = prev_hover == Some(row_idx);
                                let win_open = state.is_target_window_open(&shell.id);
                                let is_multi_selected = is_sel && selected_count > 1;
                                row.set_selected(false);

                                let sid = shell.id.as_str();
                                let status_lbl = match conn {
                                    TargetConnState::Online { .. } => "在线",
                                    TargetConnState::Testing => "检测中",
                                    TargetConnState::Offline { .. } => "离线",
                                    TargetConnState::Unknown => "未检测",
                                };
                                let remark_placeholder = shell.remark.trim().is_empty();
                                let remark_str = non_empty(&shell.remark, "-");
                                let rt = shell_payload_label(shell);
                                let prof_placeholder = shell.c2_profile.trim().is_empty();
                                let prof = non_empty(&shell.c2_profile, "默认直连");
                                let px = format_proxy(shell);
                                let px_placeholder = px == "直连";
                                let (lat, lat_tone) = match conn {
                                    TargetConnState::Online {
                                        latency_ms: Some(ms),
                                        ..
                                    } => (format!("{ms} ms"), CellTone::Primary),
                                    TargetConnState::Online {
                                        latency_ms: None, ..
                                    } => ("-".to_string(), CellTone::Muted),
                                    TargetConnState::Testing => {
                                        ("...".to_string(), CellTone::Muted)
                                    }
                                    TargetConnState::Offline { error, .. } => {
                                        (offline_latency_label(error).to_string(), CellTone::Danger)
                                    }
                                    TargetConnState::Unknown => ("-".to_string(), CellTone::Muted),
                                };
                                let tsv_line = format!(
                                    "{status_lbl}\t{remark_str}\t{}\t{rt}\t{prof}\t{px}\t{lat}",
                                    shell.url
                                );
                                let status_tip = format_status_tooltip(conn, win_open);
                                let row_ctx = RowCtx {
                                    row_idx,
                                    palette,
                                    sid,
                                    url: shell.url.as_str(),
                                    tsv_line: tsv_line.as_str(),
                                    is_sel,
                                    is_hov,
                                    win_open,
                                    is_multi_selected,
                                    selected_count,
                                };

                                // 0. 状态
                                row.col(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, true, false,
                                    );
                                    let mut cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid, 0u8)),
                                        Sense::click(),
                                    );
                                    ui.add_space(6.0);
                                    let dot_origin = ui.cursor().min;
                                    target_status_dot(ui, palette, conn, 4.0);
                                    let dot_rect = Rect::from_min_size(
                                        dot_origin,
                                        Vec2::new(10.0, metrics::TABLE_ROW_H),
                                    );
                                    let status_tone = if matches!(conn, TargetConnState::Unknown) {
                                        CellTone::Muted
                                    } else {
                                        CellTone::Primary
                                    };
                                    let mut lbl = cell_label(
                                        ui,
                                        palette,
                                        status_lbl,
                                        false,
                                        is_sel,
                                        status_tone,
                                    );
                                    let mut extra_hov =
                                        lbl.hovered() || ui.rect_contains_pointer(dot_rect);
                                    if win_open {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.add_space(5.0);
                                                let mut icon_resp =
                                                    paint_open_window_icon(ui, palette);
                                                if let Some(ref tip) = status_tip {
                                                    icon_resp = icon_resp.on_hover_text(tip);
                                                }
                                                extra_hov |= icon_resp.hovered();
                                            },
                                        );
                                    }
                                    if let Some(ref tip) = status_tip {
                                        lbl = lbl.on_hover_text(tip);
                                        cell_resp = cell_resp.on_hover_text(tip);
                                        extra_hov |= lbl.hovered();
                                    }
                                    bind_row_cell_events(
                                        cell_resp,
                                        extra_hov,
                                        status_lbl,
                                        &row_ctx,
                                        &mut next_hover,
                                        actions,
                                    );
                                });

                                // 1. 备注
                                row.col(|ui| {
                                    render_text_col(
                                        ui,
                                        TextCellSpec {
                                            col_salt: 1u8,
                                            text: remark_str,
                                            monospace: false,
                                            tone: if remark_placeholder {
                                                CellTone::Muted
                                            } else {
                                                CellTone::Primary
                                            },
                                            show_tooltip: !remark_placeholder,
                                        },
                                        &row_ctx,
                                        &mut next_hover,
                                        actions,
                                    );
                                });

                                // 2. URL
                                row.col(|ui| {
                                    render_text_col(
                                        ui,
                                        TextCellSpec {
                                            col_salt: 2u8,
                                            text: shell.url.as_str(),
                                            monospace: true,
                                            tone: CellTone::Primary,
                                            show_tooltip: true,
                                        },
                                        &row_ctx,
                                        &mut next_hover,
                                        actions,
                                    );
                                });

                                // 3. 运行时
                                row.col(|ui| {
                                    render_text_col(
                                        ui,
                                        TextCellSpec {
                                            col_salt: 3u8,
                                            text: rt,
                                            monospace: true,
                                            tone: CellTone::Primary,
                                            show_tooltip: true,
                                        },
                                        &row_ctx,
                                        &mut next_hover,
                                        actions,
                                    );
                                });

                                // 4. 流量配置
                                row.col(|ui| {
                                    render_text_col(
                                        ui,
                                        TextCellSpec {
                                            col_salt: 4u8,
                                            text: prof,
                                            monospace: false,
                                            tone: if prof_placeholder {
                                                CellTone::Muted
                                            } else {
                                                CellTone::Primary
                                            },
                                            show_tooltip: !prof_placeholder,
                                        },
                                        &row_ctx,
                                        &mut next_hover,
                                        actions,
                                    );
                                });

                                // 5. 代理
                                row.col(|ui| {
                                    render_text_col(
                                        ui,
                                        TextCellSpec {
                                            col_salt: 5u8,
                                            text: px.as_str(),
                                            monospace: false,
                                            tone: if px_placeholder {
                                                CellTone::Muted
                                            } else {
                                                CellTone::Primary
                                            },
                                            show_tooltip: !px_placeholder,
                                        },
                                        &row_ctx,
                                        &mut next_hover,
                                        actions,
                                    );
                                });

                                // 6. 延迟
                                row.col(|ui| {
                                    paint_table_cell_bg(
                                        ui, palette, row_idx, is_sel, is_hov, false, true,
                                    );
                                    let cell_resp = ui.interact(
                                        ui.max_rect(),
                                        ui.id().with(("home_cell", sid, 6u8)),
                                        Sense::click(),
                                    );
                                    let offline_err = match conn {
                                        TargetConnState::Offline { error, .. }
                                            if !error.trim().is_empty() =>
                                        {
                                            Some(error.as_str())
                                        }
                                        _ => None,
                                    };
                                    let mut lbl_hov = false;
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add_space(8.0);
                                        let mut lbl =
                                            cell_label(ui, palette, &lat, true, is_sel, lat_tone);
                                        if let Some(err) = offline_err {
                                            lbl = lbl.on_hover_text(err);
                                        }
                                        lbl_hov = lbl.hovered();
                                    });
                                    bind_row_cell_events(
                                        cell_resp,
                                        lbl_hov,
                                        lat.as_str(),
                                        &row_ctx,
                                        &mut next_hover,
                                        actions,
                                    );
                                });
                            });
                        });
                });

            if rows.is_empty() {
                render_empty_table_state(ui, palette, state, actions);
            }

            let empty_rect = ui.available_rect_before_wrap();
            if empty_rect.height() > 2.0 && empty_rect.width() > 2.0 {
                let empty_ctx = ui.allocate_rect(empty_rect, Sense::click());
                empty_ctx.context_menu(|ui| {
                    ui.set_min_width(172.0);
                    if ui.button("新建目标 (Ctrl+N)").clicked() {
                        actions.new_shell = true;
                        ui.close_menu();
                    }
                    if ui.button("新建数据库 Shell (SQL Server)...").clicked() {
                        actions.new_database_shell = true;
                        ui.close_menu();
                    }
                    if ui.button("导入配置...").clicked() {
                        actions.import = true;
                        ui.close_menu();
                    }
                    if ui.button("刷新列表 (F5)").clicked() {
                        actions.refresh = true;
                        ui.close_menu();
                    }
                });
            }
        });

    set_table_hovered_row(ui, "home_targets_main_table", next_hover);
}

fn render_text_col(
    ui: &mut Ui,
    spec: TextCellSpec<'_>,
    ctx: &RowCtx<'_>,
    next_hover: &mut Option<usize>,
    actions: &mut TableActions,
) {
    paint_table_cell_bg(
        ui,
        ctx.palette,
        ctx.row_idx,
        ctx.is_sel,
        ctx.is_hov,
        false,
        false,
    );
    let cell_resp = ui.interact(
        ui.max_rect(),
        ui.id().with(("home_cell", ctx.sid, spec.col_salt)),
        Sense::click(),
    );
    ui.add_space(6.0);
    let mut lbl = cell_label(
        ui,
        ctx.palette,
        spec.text,
        spec.monospace,
        ctx.is_sel,
        spec.tone,
    );
    if spec.show_tooltip {
        lbl = lbl.on_hover_text(spec.text);
    }
    bind_row_cell_events(
        cell_resp,
        lbl.hovered(),
        spec.text,
        ctx,
        next_hover,
        actions,
    );
}

fn render_empty_table_state(
    ui: &mut Ui,
    palette: &Palette,
    state: &DesktopAppState,
    actions: &mut TableActions,
) {
    let total_count = state.shells.len();
    ui.add_space(36.0);
    ui.vertical_centered(|ui| {
        if state.pending_shells.is_some() && total_count == 0 {
            ui.horizontal(|ui| {
                let pad = ((ui.available_width() - 160.0) * 0.5).max(0.0);
                ui.add_space(pad);
                ui.spinner();
                ui.label(
                    RichText::new("正在读取本地目标库...")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
        } else if total_count == 0 {
            ui.label(
                RichText::new("目标库为空")
                    .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                    .color(palette.text_primary),
            );
            ui.add_space(3.0);
            ui.label(
                RichText::new("点击下方按钮或右键空白处添加目标配置")
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let pad = ((ui.available_width() - 184.0) * 0.5).max(0.0);
                ui.add_space(pad);
                ui.menu_button(RichText::new("+ 新建目标").color(palette.accent_text), |ui| {
                    if ui.button("普通 WebShell 目标...").clicked() {
                        actions.new_shell = true;
                        ui.close_menu();
                    }
                    if ui.button("数据库 Shell (SQL Server)...").clicked() {
                        actions.new_database_shell = true;
                        ui.close_menu();
                    }
                });
                if secondary_button(ui, palette, "导入配置...").clicked() {
                    actions.import = true;
                }
            });
        } else {
            ui.label(
                RichText::new("未匹配到符合条件的目标")
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            ui.add_space(8.0);
            if secondary_button(ui, palette, "清空筛选").clicked() {
                actions.clear_filters = true;
            }
        }
    });
}

fn toggle_sort(page: &mut HomePageState, sc: TargetSortCol) {
    if page.sort_col == sc {
        page.sort_asc = !page.sort_asc;
    } else {
        page.sort_col = sc;
        page.sort_asc = true;
    }
}

fn truncate_cell_text<'a>(
    ui: &Ui,
    text: &'a str,
    font_id: &FontId,
    color: egui::Color32,
    max_w: f32,
) -> std::borrow::Cow<'a, str> {
    if text.is_empty() || !max_w.is_finite() {
        return std::borrow::Cow::Borrowed(text);
    }
    let full_w = ui.fonts(|f| {
        f.layout_no_wrap(text.to_string(), font_id.clone(), color)
            .size()
            .x
    });
    if full_w <= max_w {
        return std::borrow::Cow::Borrowed(text);
    }

    let boundaries: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let mut lo = 0usize;
    let mut hi = boundaries.len().saturating_sub(1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let prefix = text[..boundaries[mid]].trim_end_matches(['.', ' ']);
        let candidate = format!("{prefix}…");
        let w = ui.fonts(|f| f.layout_no_wrap(candidate, font_id.clone(), color).size().x);
        if w <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let prefix = text[..boundaries[lo]].trim_end_matches(['.', ' ']);
    std::borrow::Cow::Owned(format!("{prefix}…"))
}

fn cell_label(
    ui: &mut Ui,
    palette: &Palette,
    text: &str,
    monospace: bool,
    _selected: bool,
    tone: CellTone,
) -> egui::Response {
    let color = match tone {
        CellTone::Primary => palette.text_primary,
        CellTone::Muted => palette.text_muted,
        CellTone::Danger => palette.danger,
    };
    let font_id = if monospace {
        FontId::monospace(metrics::FONT_MD)
    } else {
        FontId::proportional(metrics::FONT_MD)
    };
    let right_pad = if ui.layout().main_dir() == egui::Direction::LeftToRight {
        4.0
    } else {
        0.0
    };
    let max_w = (ui.available_width() - right_pad).max(12.0);
    let display = truncate_cell_text(ui, text, &font_id, color, max_w);
    let rt = RichText::new(display).font(font_id).color(color);
    ui.add(egui::Label::new(rt).truncate())
}

fn paint_open_window_icon(ui: &mut Ui, palette: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(11.0, 9.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let stroke = Stroke::new(metrics::STROKE_UI, palette.text_muted);
        let box_rect = rect.shrink(0.5);
        ui.painter().rect_stroke(
            box_rect,
            CornerRadius::same(1),
            stroke,
            egui::StrokeKind::Inside,
        );
        let bar_y = (box_rect.top() + 2.5).min(box_rect.bottom() - 1.0);
        ui.painter().line_segment(
            [pos2(box_rect.left(), bar_y), pos2(box_rect.right(), bar_y)],
            stroke,
        );
    }
    resp
}

fn format_status_tooltip(conn: &TargetConnState, win_open: bool) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    match conn {
        TargetConnState::Online {
            info, latency_ms, ..
        } => {
            let mut head = String::from("状态: 在线");
            if let Some(ms) = latency_ms {
                head.push_str(&format!(" ({ms} ms)"));
            }
            lines.push(head);
            let os = info.os.trim();
            let arch = info.arch.trim();
            match (os.is_empty(), arch.is_empty()) {
                (false, false) => lines.push(format!("系统: {os} ({arch})")),
                (false, true) => lines.push(format!("系统: {os}")),
                (true, false) => lines.push(format!("架构: {arch}")),
                (true, true) => {}
            }
            let user = info.user.trim();
            let host = info.hostname.trim();
            match (user.is_empty(), host.is_empty()) {
                (false, false) => lines.push(format!("主机: {user}@{host}")),
                (false, true) => lines.push(format!("用户: {user}")),
                (true, false) => lines.push(format!("主机: {host}")),
                (true, true) => {}
            }
        }
        TargetConnState::Offline { error, .. } => {
            let err = error.trim();
            if err.is_empty() {
                lines.push("状态: 离线".to_string());
            } else {
                lines.push(format!("状态: 离线\n{err}"));
            }
        }
        TargetConnState::Testing => {
            lines.push("状态: 正在检测连接...".to_string());
        }
        TargetConnState::Unknown => {}
    }
    if win_open {
        lines.push("已打开独立工作台窗口".to_string());
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

fn bind_row_cell_events(
    cell_resp: egui::Response,
    extra_hovered: bool,
    cell_text: &str,
    ctx: &RowCtx<'_>,
    next_hover: &mut Option<usize>,
    actions: &mut TableActions,
) {
    if cell_resp.hovered() || extra_hovered {
        *next_hover = Some(ctx.row_idx);
    }
    let modifiers = cell_resp.ctx.input(|i| i.modifiers);
    if cell_resp.clicked() {
        actions.clicked = Some(RowClick {
            row_idx: ctx.row_idx,
            sid: ctx.sid.to_string(),
            secondary: false,
            modifiers,
        });
    } else if cell_resp.secondary_clicked() {
        actions.clicked = Some(RowClick {
            row_idx: ctx.row_idx,
            sid: ctx.sid.to_string(),
            secondary: true,
            modifiers,
        });
    }
    if cell_resp.double_clicked() {
        actions.double_clicked_open = Some((ctx.sid.to_string(), None));
    }

    let sid = ctx.sid.to_string();
    let url = ctx.url.to_string();
    let cell_text = cell_text.to_string();
    let tsv_line = ctx.tsv_line.to_string();
    let win_open = ctx.win_open;
    let is_multi_selected = ctx.is_multi_selected;
    let selected_count = ctx.selected_count;
    let palette = *ctx.palette;

    cell_resp.context_menu(|ui| {
        ui.set_min_width(192.0);
        if is_multi_selected {
            if ui
                .button(format!("批量测试已选 ({selected_count} 项)"))
                .clicked()
            {
                actions.batch_test_selected = true;
                ui.close_menu();
            }
            if ui
                .button(format!("复制已选 URL ({selected_count} 项)"))
                .clicked()
            {
                actions.copy_selected_urls = true;
                ui.close_menu();
            }
            if ui
                .button(format!("导出已选 JSON ({selected_count} 项)"))
                .clicked()
            {
                actions.export_selected_json = true;
                ui.close_menu();
            }
            ui.separator();
            if ui.button("取消选择 (Esc)").clicked() {
                actions.collapse_selection = true;
                ui.close_menu();
            }
            ui.separator();
            if ui.button("新建目标 (Ctrl+N)").clicked() {
                actions.new_shell = true;
                ui.close_menu();
            }
            if ui.button("新建数据库 Shell (SQL Server)...").clicked() {
                actions.new_database_shell = true;
                ui.close_menu();
            }
            if ui.button("导入配置...").clicked() {
                actions.import = true;
                ui.close_menu();
            }
            if ui.button("刷新列表 (F5)").clicked() {
                actions.refresh = true;
                ui.close_menu();
            }
            return;
        }

        if ui
            .button(if win_open {
                "聚焦目标窗口 (Enter)"
            } else {
                "打开工作台 (Enter)"
            })
            .clicked()
        {
            actions.double_clicked_open = Some((sid.clone(), None));
            ui.close_menu();
        }
        ui.menu_button("直达模块", |ui| {
            for tab in [
                WorkbenchTab::BaseInfo,
                WorkbenchTab::CmdExec,
                WorkbenchTab::InteractiveShell,
                WorkbenchTab::FileManager,
                WorkbenchTab::Database,
                WorkbenchTab::Repeater,
            ] {
                if ui.button(tab.label()).clicked() {
                    actions.double_clicked_open = Some((sid.clone(), Some(tab)));
                    ui.close_menu();
                }
            }
        });
        if ui.button("测试连接 (Ctrl+T)").clicked() {
            actions.test = Some(sid.clone());
            ui.close_menu();
        }
        if ui.button("测试连接（详情弹窗）").clicked() {
            actions.test_modal = Some(sid.clone());
            ui.close_menu();
        }
        ui.separator();
        if ui.button("编辑目标 (F2)").clicked() {
            actions.edit = Some(sid.clone());
            ui.close_menu();
        }
        if ui.button("克隆为新目标").clicked() {
            actions.clone_target = Some(sid.clone());
            ui.close_menu();
        }
        if ui
            .button("复制分享链接 (Ctrl+C)")
            .on_hover_text("生成 wsnext://shell/... 链接，另一台 ws-next 主窗口 Ctrl+V 即可导入")
            .clicked()
        {
            actions.share_link = Some(sid.clone());
            ui.close_menu();
        }
        ui.menu_button("复制", |ui| {
            if ui.button("复制单元格").clicked() {
                actions.copy_text = Some(cell_text.clone());
                ui.close_menu();
            }
            if ui.button("仅复制 URL").clicked() {
                actions.copy_text = Some(url.clone());
                ui.close_menu();
            }
            if ui.button("复制整行 (TSV)").clicked() {
                actions.copy_text = Some(tsv_line.clone());
                ui.close_menu();
            }
        });
        if win_open && ui.button("关闭目标窗口").clicked() {
            actions.close_session = Some(sid.clone());
            ui.close_menu();
        }
        ui.separator();
        if ui.button("新建目标 (Ctrl+N)").clicked() {
            actions.new_shell = true;
            ui.close_menu();
        }
        if ui.button("导入配置...").clicked() {
            actions.import = true;
            ui.close_menu();
        }
        if ui.button("刷新列表 (F5)").clicked() {
            actions.refresh = true;
            ui.close_menu();
        }
        ui.separator();
        if ui
            .button(RichText::new("删除目标 (Del)").color(BadgeTone::Danger.colors(&palette).1))
            .clicked()
        {
            actions.delete = Some(sid.clone());
            ui.close_menu();
        }
    });
}

fn apply_table_actions(
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
    actions: TableActions,
) {
    if let Some(click) = actions.clicked {
        if click.secondary {
            if !(state.selected_shell_ids.contains(&click.sid)
                && state.selected_shell_ids.len() > 1)
            {
                state.select_single_shell(Some(click.sid.clone()));
                page.selection_anchor = Some(click.sid);
            }
        } else if click.modifiers.shift {
            let anchor = page
                .selection_anchor
                .clone()
                .or_else(|| state.selected_shell_id.clone());
            select_visible_range(
                state,
                rows,
                anchor.as_deref(),
                click.row_idx,
                click.modifiers.command,
            );
            if page.selection_anchor.is_none() {
                page.selection_anchor = Some(click.sid);
            }
        } else if click.modifiers.command {
            if state.selected_shell_ids.contains(&click.sid) {
                if state.selected_shell_ids.len() > 1 {
                    state.selected_shell_ids.remove(&click.sid);
                    if state.selected_shell_id.as_deref() == Some(click.sid.as_str()) {
                        state.selected_shell_id = rows
                            .iter()
                            .find(|(s, _)| state.selected_shell_ids.contains(&s.id))
                            .map(|(s, _)| s.id.clone());
                    }
                }
            } else {
                state.selected_shell_ids.insert(click.sid.clone());
                state.selected_shell_id = Some(click.sid.clone());
                page.selection_anchor = Some(click.sid);
            }
        } else {
            state.select_single_shell(Some(click.sid.clone()));
            page.selection_anchor = Some(click.sid);
        }
    }

    if let Some((id, tab)) = actions.double_clicked_open {
        state.select_single_shell(Some(id.clone()));
        page.selection_anchor = Some(id.clone());
        state.emit_event(UiEvent::OpenWorkbench { shell_id: id, tab });
    }
    if let Some(id) = actions.test {
        state.emit_event(UiEvent::TestShell(id));
    }
    if let Some(id) = actions.test_modal {
        state.emit_event(UiEvent::OpenTestShellModal(id));
    }
    if let Some(id) = actions.edit {
        state.emit_event(UiEvent::OpenEditShellModal(id));
    }
    if let Some(id) = actions.clone_target {
        state.emit_event(UiEvent::OpenCloneShellModal(id));
    }
    if let Some(id) = actions.share_link {
        state.emit_event(UiEvent::CopyShellLink(id));
    }
    if let Some(id) = actions.delete {
        state.emit_event(UiEvent::ConfirmDeleteShell(id));
    }
    if let Some(id) = actions.close_session {
        state.emit_event(UiEvent::CloseShellSession(id));
    }
    if let Some(txt) = actions.copy_text {
        state.emit_event(UiEvent::CopyText(txt));
    }
    if actions.batch_test_selected {
        let ids = selected_ids_in_order(rows, state);
        if ids.len() > 1 {
            state.emit_event(UiEvent::BatchTestShells(ids));
        } else if let Some(sid) = ids.into_iter().next() {
            state.emit_event(UiEvent::TestShell(sid));
        }
    }
    if actions.cancel_batch_test {
        state.emit_event(UiEvent::CancelBatchTests);
    }
    if actions.copy_selected_urls {
        if let Some(urls) = selected_urls_joined(rows, state) {
            state.emit_event(UiEvent::CopyText(urls));
        }
    }
    if actions.export_selected_json {
        let ids = selected_ids_in_order(rows, state);
        if !ids.is_empty() {
            state.emit_event(UiEvent::ExportSelectedShellsJson(ids));
        }
    }
    if actions.collapse_selection {
        let primary = state
            .selected_shell_id
            .clone()
            .or_else(|| rows.first().map(|(s, _)| s.id.clone()));
        state.select_single_shell(primary.clone());
        page.selection_anchor = primary;
    }
    if actions.clear_filters {
        page.clear_filters();
        state.global_search.clear();
    }
    if actions.new_shell {
        state.emit_event(UiEvent::OpenCreateShellModal);
    }
    if actions.new_database_shell {
        state.emit_event(UiEvent::OpenCreateDatabaseShellModal);
    }
    if actions.import {
        state.emit_event(UiEvent::ImportShellsJson);
    }
    if actions.refresh {
        state.emit_event(UiEvent::RefreshShells);
        state.emit_event(UiEvent::RefreshHealth);
    }
}

fn offline_latency_label(error: &str) -> &'static str {
    let lower = error.to_ascii_lowercase();
    if lower.contains("timeout") || lower.contains("timed out") || error.contains("超时") {
        "超时"
    } else {
        "失败"
    }
}

fn non_empty<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.trim().is_empty() {
        fallback
    } else {
        s.trim()
    }
}

fn format_proxy(shell: &PublicShellProfile) -> String {
    let kind = shell.proxy.kind.trim();
    if kind.is_empty()
        || kind.eq_ignore_ascii_case("off")
        || kind.eq_ignore_ascii_case("no_proxy")
        || kind.eq_ignore_ascii_case("none")
    {
        "直连".to_string()
    } else if shell.proxy.host.trim().is_empty() {
        kind.to_string()
    } else {
        format!("{kind}://{}:{}", shell.proxy.host.trim(), shell.proxy.port)
    }
}

fn conn_rank(c: &TargetConnState) -> u8 {
    match c {
        TargetConnState::Online { .. } => 0,
        TargetConnState::Testing => 1,
        TargetConnState::Unknown => 2,
        TargetConnState::Offline { .. } => 3,
    }
}

fn conn_latency(c: &TargetConnState) -> u64 {
    match c {
        TargetConnState::Online {
            latency_ms: Some(ms),
            ..
        } => *ms,
        TargetConnState::Online {
            latency_ms: None, ..
        } => u64::MAX - 1,
        _ => u64::MAX,
    }
}

fn sort_rows(rows: &mut [(PublicShellProfile, TargetConnState)], col: TargetSortCol, asc: bool) {
    rows.sort_by(|(a_s, a_c), (b_s, b_c)| {
        let ord: Ordering = match col {
            TargetSortCol::Status => conn_rank(a_c).cmp(&conn_rank(b_c)),
            TargetSortCol::Remark => a_s
                .remark
                .to_ascii_lowercase()
                .cmp(&b_s.remark.to_ascii_lowercase()),
            TargetSortCol::Url => a_s
                .url
                .to_ascii_lowercase()
                .cmp(&b_s.url.to_ascii_lowercase()),
            TargetSortCol::Runtime => shell_payload_label(a_s).cmp(shell_payload_label(b_s)),
            TargetSortCol::Profile => a_s
                .c2_profile
                .to_ascii_lowercase()
                .cmp(&b_s.c2_profile.to_ascii_lowercase()),
            TargetSortCol::Proxy => format_proxy(a_s).cmp(&format_proxy(b_s)),
            TargetSortCol::Latency => conn_latency(a_c).cmp(&conn_latency(b_c)),
        };
        if asc {
            ord
        } else {
            ord.reverse()
        }
    });
}
