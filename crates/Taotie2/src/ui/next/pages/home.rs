//! Window 1 MainActivity full-bleed dense target table (cpui port).

use std::collections::BTreeSet;

use cpui::{Align, Key, Sort, SortDirection, TableColumn, Ui};

use crate::backend::{PublicShellProfile, RuntimeKind};
use crate::ui::next::state::{DesktopAppState, TargetConnState, UiEvent, WorkbenchTab};
use crate::ui::next::theme::{metrics, Palette};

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

impl TargetSortCol {
    fn column_index(self) -> usize {
        match self {
            TargetSortCol::Status => 0,
            TargetSortCol::Remark => 1,
            TargetSortCol::Url => 2,
            TargetSortCol::Runtime => 3,
            TargetSortCol::Profile => 4,
            TargetSortCol::Proxy => 5,
            TargetSortCol::Latency => 6,
        }
    }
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

/// Read the home page state out of the store, replacing it with the default until saved back.
fn take_page_state(state: &mut DesktopAppState) -> HomePageState {
    std::mem::take(state.pages_store.get_or_default::<HomePageState>(STATE_KEY))
}

fn save_page_state(state: &mut DesktopAppState, page: HomePageState) {
    *state.pages_store.get_or_default::<HomePageState>(STATE_KEY) = page;
}

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let mut page = take_page_state(state);
    if !page.initialized {
        page.initialized = true;
        page.sort_asc = true;
    }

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
    let show_sidebar = state.sidebar_open && avail_w >= SIDEBAR_MIN_WINDOW_W;

    if show_sidebar {
        ui.row().fill().children(|ui| {
            render_filter_sidebar(ui, state, &mut page);
            ui.column().fill().children(|ui| {
                render_main_table_pane(ui, state, &mut page, &rows);
            });
        });
    } else {
        render_main_table_pane(ui, state, &mut page, &rows);
    }

    save_page_state(state, page);
}

fn reconcile_visible_selection(
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    let visible_ids: std::collections::HashSet<&str> =
        rows.iter().map(|(s, _)| s.id.as_str()).collect();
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
    let ids: std::collections::HashSet<String> =
        selected_ids_in_order(rows, state).into_iter().collect();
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

fn handle_home_keyboard(
    ui: &mut Ui<'_>,
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    // Escape: collapse multi-selection, then clear filters + search.
    if ui.key_pressed(Key::Escape) {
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

    if ui.key_pressed(Key::F5) {
        state.emit_event(UiEvent::RefreshShells);
        state.emit_event(UiEvent::RefreshHealth);
    }

    if ui.shortcut_pressed(cpui::Shortcut::command('f')) {
        state.focus_search_requested = true;
    }

    if ui.key_pressed(Key::Delete) {
        if let Some(ref sid) = state.selected_shell_id {
            state.emit_event(UiEvent::ConfirmDeleteShell(sid.clone()));
        }
    }
}

// ---------------------------------------------------------------------------
// Filter sidebar (left, 164px)
// ---------------------------------------------------------------------------

fn render_filter_sidebar(ui: &mut Ui<'_>, state: &mut DesktopAppState, page: &mut HomePageState) {
    let palette = state.palette();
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

    ui.column()
        .w(metrics::SIDEBAR_NAV_W)
        .h_fill()
        .bg(palette.bg_base)
        .border(1.0, palette.divider)
        .p(8)
        .children(|ui| {
            // Header: title + reset.
            ui.row().w_fill().justify_between().children(|ui| {
                ui.text("筛选")
                    .font_semibold()
                    .text_color(palette.text_primary);
                let reset = ui.button("重置").ghost().small().disabled(!has_any_filter);
                if reset.clicked() {
                    page.clear_filters();
                    state.global_search.clear();
                }
            });
            ui.row().w_fill().h(4);
            ui.column().w_fill().h(1.0).bg(palette.divider);
            ui.row().w_fill().h(6);

            ui.column().fill().gap(2).children(|ui| {
                ui.text("状态")
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.text_muted);
                ui.row().w_fill().h(2);

                let status_items: [(&str, HomeStatusFilter, usize); 4] = [
                    ("全部", HomeStatusFilter::All, total_count),
                    ("在线", HomeStatusFilter::Online, online_count),
                    ("离线", HomeStatusFilter::Offline, offline_count),
                    ("未检测", HomeStatusFilter::Unknown, unknown_count),
                ];
                for (label, filter, count) in status_items {
                    if sidebar_nav_item(
                        ui,
                        &palette,
                        label,
                        Some(count),
                        page.status_filter == filter,
                    )
                    .clicked()
                    {
                        page.status_filter = filter;
                    }
                }
                if opened_count > 0 || page.status_filter == HomeStatusFilter::Opened {
                    let active = page.status_filter == HomeStatusFilter::Opened;
                    if sidebar_nav_item(ui, &palette, "已开窗", Some(opened_count), active)
                        .clicked()
                    {
                        page.status_filter = if active {
                            HomeStatusFilter::All
                        } else {
                            HomeStatusFilter::Opened
                        };
                    }
                }

                ui.row().w_fill().h(10);
                ui.text("载荷")
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.text_muted);
                ui.row().w_fill().h(2);

                let payload_all_active = page.runtime_filter.is_none() && page.db_filter.is_none();
                if sidebar_nav_item(ui, &palette, "全部", Some(total_count), payload_all_active)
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
                    let active = page.runtime_filter == Some(rt) && page.db_filter.is_none();
                    if sidebar_nav_item(ui, &palette, runtime_display_name(rt), Some(count), active)
                        .clicked()
                    {
                        page.db_filter = None;
                        page.runtime_filter = if active { None } else { Some(rt) };
                    }
                }

                ui.row().w_fill().h(10);
                ui.text("数据库")
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.text_muted);
                ui.row().w_fill().h(2);

                let db_all_active = matches!(page.db_filter, Some(DbShellFilter::All));
                if sidebar_nav_item(ui, &palette, "全部", Some(db_count), db_all_active).clicked()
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
                    let active =
                        matches!(&page.db_filter, Some(DbShellFilter::Kind(k)) if *k == key);
                    if count == 0 && !active {
                        continue;
                    }
                    if sidebar_nav_item(ui, &palette, label, Some(count), active).clicked() {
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
}

/// A full-width sidebar nav row: label left, count right, active highlight.
fn sidebar_nav_item(
    ui: &mut Ui<'_>,
    palette: &Palette,
    label: &str,
    count: Option<usize>,
    active: bool,
) -> cpui::Response {
    let count_color = if active {
        palette.text_primary
    } else {
        palette.text_muted
    };
    let label_color = palette.text_primary;
    let row = ui
        .row()
        .w_fill()
        .h(metrics::CONTROL_H)
        .px(6)
        .items_center()
        .rounded_sm()
        .when(active, |c| c.bg(palette.accent_soft))
        .hover(|s| s.bg(palette.bg_hover));
    let (_, resp) = row.children_with_response(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.text(label)
                    .text_sm()
                    .text_color(label_color)
                    .when(active, |t| t.font_semibold());
                if let Some(n) = count {
                    ui.text(n).text_sm().text_color(count_color);
                }
            });
    });
    resp
}

// ---------------------------------------------------------------------------
// Main pane: context strip + table
// ---------------------------------------------------------------------------

fn render_main_table_pane(
    ui: &mut Ui<'_>,
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    let palette = state.palette();
    let batch_snapshot = state.batch_test_progress.clone();
    let selected_count = state.selected_shell_ids.len();

    ui.column().fill().children(|ui| {
        if batch_snapshot.is_some() || selected_count > 1 {
            render_context_strip(
                ui,
                &palette,
                state,
                batch_snapshot.as_ref(),
                selected_count,
                rows,
            );
        }
        render_target_table(ui, &palette, state, page, rows);
    });
}

#[allow(clippy::too_many_arguments)]
fn render_context_strip(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    batch: Option<&crate::ui::next::state::BatchTestProgress>,
    selected_count: usize,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    let is_batch = batch.is_some();
    ui.column()
        .w_fill()
        .h(metrics::SUB_BAR_H)
        .bg(palette.bg_elevated)
        .border(1.0, palette.divider)
        .children(|ui| {
            ui.row().w_fill().h_fill().px(8).gap(6).children(|ui| {
                if let Some(prog) = batch {
                    render_batch_progress_contents(ui, palette, prog, state);
                } else {
                    render_multiselect_contents(ui, palette, selected_count, state, rows);
                }
            });
        });
    let _ = is_batch;
}

fn render_batch_progress_contents(
    ui: &mut Ui<'_>,
    palette: &Palette,
    prog: &crate::ui::next::state::BatchTestProgress,
    state: &mut DesktopAppState,
) {
    let running =
        !prog.cancelled && (prog.completed < prog.total || !prog.remaining_ids.is_empty());

    if running {
        ui.spinner().size(12);
    }

    let ratio = if prog.total == 0 {
        0.0
    } else {
        (prog.completed as f32 / prog.total as f32).clamp(0.0, 1.0)
    };
    ui.progress(ratio as f64).w(76);

    ui.text(format_args!("批量测试 {}/{}", prog.completed, prog.total))
        .text_sm()
        .font_semibold()
        .text_color(palette.text_primary);
    ui.text("·").text_sm().text_color(palette.text_muted);
    ui.text(format_args!("在线 {}", prog.online))
        .text_sm()
        .text_color(palette.success);
    ui.text("·").text_sm().text_color(palette.text_muted);
    ui.text(format_args!("离线 {}", prog.offline))
        .text_sm()
        .text_color(palette.danger);
    if prog.cancelled {
        ui.text("已取消剩余")
            .text_sm()
            .text_color(palette.text_muted);
    }

    if running {
        ui.row().justify_end().children(|ui| {
            if ui.button("取消剩余").outline().small().clicked() {
                state.emit_event(UiEvent::CancelBatchTests);
            }
        });
    }
}

fn render_multiselect_contents(
    ui: &mut Ui<'_>,
    palette: &Palette,
    selected_count: usize,
    state: &mut DesktopAppState,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    // Leading accent bar (matches the egui 2.5px strip).
    ui.column().w(2.5).h_fill().bg(palette.accent);

    ui.text(format_args!("已选 {selected_count} 项"))
        .text_sm()
        .font_semibold()
        .text_color(palette.text_primary);
    if ui.button("批量测试").outline().small().clicked() {
        let ids = selected_ids_in_order(rows, state);
        if ids.len() > 1 {
            state.emit_event(UiEvent::BatchTestShells(ids));
        } else if let Some(sid) = ids.into_iter().next() {
            state.emit_event(UiEvent::TestShell(sid));
        }
    }
    if ui.button("复制 URL").ghost().small().clicked() {
        if let Some(urls) = selected_urls_joined(rows, state) {
            state.emit_event(UiEvent::CopyText(urls));
        }
    }
    if ui.button("导出 JSON").ghost().small().clicked() {
        let ids = selected_ids_in_order(rows, state);
        if !ids.is_empty() {
            state.emit_event(UiEvent::ExportSelectedShellsJson(ids));
        }
    }
    ui.row().justify_end().children(|ui| {
        if ui.button("取消选择").ghost().small().clicked() {
            let primary = state
                .selected_shell_id
                .clone()
                .or_else(|| rows.first().map(|(s, _)| s.id.clone()));
            state.select_single_shell(primary);
        }
    });
}

// ---------------------------------------------------------------------------
// Target table (7 columns)
// ---------------------------------------------------------------------------

fn render_target_table(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut HomePageState,
    rows: &[(PublicShellProfile, TargetConnState)],
) {
    if rows.is_empty() {
        render_empty_table_state(ui, palette, state, page);
        return;
    }

    let columns = [
        TableColumn::new("状态").w(80.0).sortable(),
        TableColumn::new("备注").w(196.0).sortable(),
        TableColumn::new("URL").w_fill().sortable(),
        TableColumn::new("载荷").w(108.0).sortable(),
        TableColumn::new("流量配置").w(120.0).sortable(),
        TableColumn::new("代理").w(168.0).sortable(),
        TableColumn::new("延迟")
            .w(68.0)
            .align(Align::End)
            .sortable(),
    ];

    // Sort binding: cpui's tri-state mapped onto the two-state page sort.
    let mut sort: Option<Sort> = Some(if page.sort_asc {
        Sort::ascending(page.sort_col.column_index())
    } else {
        Sort::descending(page.sort_col.column_index())
    });

    // Selection bindings: index sets mapped onto shell ids.
    let mut selected_indices: BTreeSet<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, (s, _))| {
            state.selected_shell_ids.contains(&s.id)
                || state.selected_shell_id.as_deref() == Some(s.id.as_str())
        })
        .map(|(i, _)| i)
        .collect();
    let mut primary_index: Option<usize> = state
        .selected_shell_id
        .as_deref()
        .and_then(|sid| rows.iter().position(|(s, _)| s.id == sid))
        .or_else(|| selected_indices.iter().next().copied());
    let primary_before = primary_index;

    let table = ui
        .table(&columns, rows.len())
        .row_height(metrics::TABLE_ROW_H)
        .h_fill()
        .selection(&mut selected_indices)
        .selected(&mut primary_index)
        .sort(&mut sort)
        .show(|row, i| {
            let (shell, conn) = &rows[i];
            let win_open = state.is_target_window_open(&shell.id);
            render_table_row(row, palette, shell, conn, win_open);
        });

    // Header sort → page sort state.
    if table.sort_changed() {
        match sort {
            Some(s) => {
                let col = column_sort_col(s.column);
                let asc = s.direction == SortDirection::Ascending;
                page.sort_col = col;
                page.sort_asc = asc;
            }
            None => {
                page.sort_col = TargetSortCol::Remark;
                page.sort_asc = true;
            }
        }
    }

    // Selection → state (only when the user changed it).
    if table.changed() {
        let mut ids: Vec<String> = selected_indices
            .iter()
            .filter_map(|&i| rows.get(i).map(|(s, _)| s.id.clone()))
            .collect();
        if ids.is_empty() {
            if let Some(primary) = primary_index.and_then(|i| rows.get(i)) {
                ids.push(primary.0.id.clone());
            }
        }
        state.selected_shell_ids = ids.into_iter().collect();
        state.selected_shell_id = primary_index
            .and_then(|i| rows.get(i))
            .map(|(s, _)| s.id.clone())
            .or_else(|| state.selected_shell_ids.iter().next().cloned());
        if let Some(primary) = &state.selected_shell_id {
            page.selection_anchor = Some(primary.clone());
        }
    } else if primary_index != primary_before {
        // The `selected` binding follows the primary row only; sync it back on drift.
        state.selected_shell_id = primary_index
            .and_then(|i| rows.get(i))
            .map(|(s, _)| s.id.clone());
    }

    // Double-click / Enter opens the workbench.
    if let Some(i) = table.activated() {
        if let Some((s, _)) = rows.get(i) {
            let sid = s.id.clone();
            state.select_single_shell(Some(sid.clone()));
            page.selection_anchor = Some(sid.clone());
            state.emit_event(UiEvent::OpenWorkbench {
                shell_id: sid,
                tab: None,
            });
        }
    }
}

fn column_sort_col(index: usize) -> TargetSortCol {
    match index {
        0 => TargetSortCol::Status,
        1 => TargetSortCol::Remark,
        2 => TargetSortCol::Url,
        3 => TargetSortCol::Runtime,
        4 => TargetSortCol::Profile,
        5 => TargetSortCol::Proxy,
        _ => TargetSortCol::Latency,
    }
}

fn render_table_row(
    row: &mut cpui::TableRow<'_, '_>,
    palette: &Palette,
    shell: &PublicShellProfile,
    conn: &TargetConnState,
    win_open: bool,
) {
    // 0. 状态: colored dot + label (+ window-open icon hint in the tooltip).
    let (dot_color, status_lbl, status_color) = match conn {
        TargetConnState::Online { .. } => (palette.success, "在线", palette.success),
        TargetConnState::Testing => (palette.warning, "检测中", palette.warning),
        TargetConnState::Offline { .. } => (palette.danger, "离线", palette.danger),
        TargetConnState::Unknown => (palette.text_muted, "未检测", palette.text_muted),
    };
    let status_tip = format_status_tooltip(conn, win_open);
    row.cell(|ui| {
        ui.row().gap(5).items_center().children(|ui| {
            ui.row().size(6.0, 6.0).rounded_full().bg(dot_color);
            ui.text(status_lbl).text_color(status_color).font_semibold();
        });
    });
    if let Some(tip) = status_tip {
        row.tooltip(tip);
    }

    // 1. 备注
    let remark = non_empty(&shell.remark, "-");
    let remark_muted = shell.remark.trim().is_empty();
    {
        let text = remark.to_string();
        let muted = remark_muted;
        row.cell(|ui| {
            render_cell_text(ui, palette, &text, muted, false);
        });
    }

    // 2. URL (mono)
    {
        let url = shell.url.clone();
        row.cell(|ui| {
            ui.text(url.as_str()).mono().truncate();
        });
    }

    // 3. 载荷 (mono)
    {
        let rt = shell_payload_label(shell).to_string();
        row.cell(|ui| {
            ui.text(rt.as_str()).mono().truncate();
        });
    }

    // 4. 流量配置
    {
        let prof = non_empty(&shell.c2_profile, "默认直连").to_string();
        let prof_muted = shell.c2_profile.trim().is_empty();
        row.cell(|ui| {
            render_cell_text(ui, palette, &prof, prof_muted, false);
        });
    }

    // 5. 代理
    {
        let px = format_proxy(shell);
        let px_muted = px == "直连";
        row.cell(|ui| {
            render_cell_text(ui, palette, &px, px_muted, false);
        });
    }

    // 6. 延迟 (right-aligned, error tooltip when offline)
    {
        let (lat, lat_color) = match conn {
            TargetConnState::Online {
                latency_ms: Some(ms),
                ..
            } => (format!("{ms} ms"), palette.text_primary),
            TargetConnState::Online {
                latency_ms: None, ..
            } => ("-".to_string(), palette.text_muted),
            TargetConnState::Testing => ("...".to_string(), palette.text_muted),
            TargetConnState::Offline { error, .. } => {
                (offline_latency_label(error).to_string(), palette.danger)
            }
            TargetConnState::Unknown => ("-".to_string(), palette.text_muted),
        };
        let offline_err = match conn {
            TargetConnState::Offline { error, .. } if !error.trim().is_empty() => {
                Some(error.clone())
            }
            _ => None,
        };
        row.cell(|ui| {
            ui.text(lat.as_str()).text_color(lat_color);
        });
        if let Some(err) = offline_err {
            row.tooltip(err);
        }
    }
}

fn render_cell_text(ui: &mut Ui<'_>, palette: &Palette, text: &str, muted: bool, mono: bool) {
    ui.text(text)
        .truncate()
        .when(mono, |t| t.mono())
        .when(muted, |t| t.muted())
        .when(!muted, |t| t.text_color(palette.text_primary));
}

fn render_empty_table_state(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut HomePageState,
) {
    let total_count = state.shells.len();
    ui.column().fill().p(24).children(|ui| {
        ui.row().fill().children(|ui| {
            ui.column()
                .fill()
                .items_center()
                .justify_center()
                .gap(6)
                .children(|ui| {
                    if state.pending_shells.is_some() && total_count == 0 {
                        ui.spinner().size(16);
                        ui.text("正在读取本地目标库...").text_sm().muted();
                    } else if total_count == 0 {
                        ui.heading("目标库为空");
                        ui.text("点击下方按钮或右键空白处添加目标配置")
                            .text_sm()
                            .muted();
                        ui.row().w_fill().h(6);
                        ui.row().gap(8).children(|ui| {
                            if ui.button("+ 新建目标").primary().small().clicked() {
                                state.emit_event(UiEvent::OpenCreateShellModal);
                            }
                            if ui.button("导入配置...").outline().small().clicked() {
                                state.emit_event(UiEvent::ImportShellsJson);
                            }
                        });
                    } else {
                        ui.text("未匹配到符合条件的目标").text_sm().muted();
                        ui.row().w_fill().h(6);
                        if ui.button("清空筛选").outline().small().clicked() {
                            page.clear_filters();
                            state.global_search.clear();
                        }
                    }
                    let _ = palette;
                });
        });
    });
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
        let ord: std::cmp::Ordering = match col {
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

/// Kept for Phase 2 (context menu / row inline actions reference these tabs).
#[allow(dead_code)]
const DIRECT_MODULE_TABS: [WorkbenchTab; 6] = [
    WorkbenchTab::BaseInfo,
    WorkbenchTab::CmdExec,
    WorkbenchTab::InteractiveShell,
    WorkbenchTab::FileManager,
    WorkbenchTab::Database,
    WorkbenchTab::Repeater,
];
