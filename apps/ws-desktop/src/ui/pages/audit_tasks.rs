//! Global Audit Log table + Async Task Monitor + Chunked File Transfers monitor page.

use std::cmp::Ordering;
use std::collections::HashSet;

use egui::{Align, CornerRadius, FontId, Frame, Layout, Margin, RichText, Stroke, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::{
    AuditEntry, FileTransferRecord, PendingResult, PublicShellProfile, TaskPage, TaskState,
    TaskStatus,
};
use crate::ui::components::{
    error_banner, format_bytes, format_ts_datetime, ghost_button, hline, paint_table_header_bg,
    secondary_button, status_badge, toolbar_strip, BadgeTone,
};
use crate::ui::pages::{
    bordered_table_frame, bottom_detail_bar, compact_toolbar, copy_with_toast, ctrl_f_pressed,
    desktop_tab_button, format_audit_ts, get_table_hovered_row, numbered_code_area,
    paint_table_cell_bg, responsive_bar, save_page_state, search_input_focusable,
    set_table_hovered_row, sort_header_button, take_page_state, task_progress_fraction,
    task_state_badge, truncated_text, CodeAreaSpec, CodeLang,
};
use crate::ui::state::{DesktopAppState, UiEvent, WorkbenchTab};
use crate::ui::theme::{self, metrics, Palette};
use crate::ui::workbench::common::{split_vertical_panes_resizable, SplitPaneSpec};

const STATE_KEY: &str = "page:audit_tasks";
const AUDIT_LIMIT_OPTIONS: [usize; 4] = [100, 200, 500, 1000];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum AuditTasksTab {
    #[default]
    Audit,
    Tasks,
    Transfers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum AuditSortCol {
    #[default]
    Id,
    Time,
    Actor,
    Action,
    Status,
}

#[derive(Default)]
struct AuditTasksPageState {
    initialized: bool,
    active_tab: AuditTasksTab,

    audit_limit: usize,
    audit_search: String,
    audit_status_filter: String,
    audit_shell_filter: String,
    audit_sort_col: AuditSortCol,
    audit_sort_asc: bool,
    audit_rows: Vec<AuditEntry>,
    selected_audit_id: Option<i64>,
    audit_error: Option<String>,

    task_search: String,
    task_state_filter: String,
    selected_task_id: Option<String>,
    task_output_collapsed: bool,
    current_page_idx: usize,
    loaded_page: Option<TaskPage>,
    task_error: Option<String>,
    cancelling_task_ids: HashSet<String>,
    pending_cancel_task_id: Option<String>,

    transfer_search: String,
    transfer_dir_filter: String,
    transfer_status_filter: String,
    selected_transfer_id: Option<String>,
    cancelling_transfer_ids: HashSet<String>,
    pending_cancel_transfer_id: Option<String>,

    pending_audit: Option<PendingResult<Vec<AuditEntry>>>,
    pending_task_page: Option<PendingResult<TaskPage>>,
    pending_cancel_task: Option<PendingResult<()>>,
    pending_evict_tasks: Option<PendingResult<usize>>,
    pending_cancel_transfer: Option<PendingResult<()>>,
}

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut page = take_page_state::<AuditTasksPageState>(state, STATE_KEY);
    if page.audit_limit == 0 {
        page.audit_limit = 200;
    }

    if !page.initialized {
        page.initialized = true;
        page.pending_audit = Some(state.backend.list_audit(page.audit_limit));
        state.emit_event(UiEvent::RefreshTasks);
    }

    poll_pending(state, &mut page);

    let palette = state.palette();

    compact_toolbar(ui, &palette, |ui| {
        let mut next_tab = page.active_tab;
        let mut req_audit = false;
        let mut req_tasks = false;
        let mut req_evict = false;
        let audit_cnt = page.audit_rows.len();
        let task_cnt = state.tasks.len();
        let transfer_cnt = state.transfers.len();
        let audit_busy = page.pending_audit.is_some();
        let evict_busy = page.pending_evict_tasks.is_some();

        let current_tab = next_tab;
        responsive_bar(
            ui,
            620.0,
            |ui| {
                if desktop_tab_button(
                    ui,
                    &palette,
                    &format!("操作审计 ({audit_cnt})"),
                    current_tab == AuditTasksTab::Audit,
                )
                .clicked()
                {
                    next_tab = AuditTasksTab::Audit;
                }
                if desktop_tab_button(
                    ui,
                    &palette,
                    &format!("异步任务 ({task_cnt})"),
                    current_tab == AuditTasksTab::Tasks,
                )
                .clicked()
                {
                    next_tab = AuditTasksTab::Tasks;
                }
                if desktop_tab_button(
                    ui,
                    &palette,
                    &format!("文件传输 ({transfer_cnt})"),
                    current_tab == AuditTasksTab::Transfers,
                )
                .clicked()
                {
                    next_tab = AuditTasksTab::Transfers;
                }
            },
            |ui| match current_tab {
                AuditTasksTab::Audit => {
                    ui.add_enabled_ui(!audit_busy, |ui| {
                        if secondary_button(ui, &palette, "刷新审计").clicked() {
                            req_audit = true;
                        }
                    });
                }
                AuditTasksTab::Tasks => {
                    if secondary_button(ui, &palette, "刷新任务").clicked() {
                        req_tasks = true;
                    }
                    ui.add_enabled_ui(!evict_busy, |ui| {
                        if secondary_button(ui, &palette, "清理已结束").clicked() {
                            req_evict = true;
                        }
                    });
                }
                AuditTasksTab::Transfers => {
                    if secondary_button(ui, &palette, "刷新传输").clicked() {
                        req_tasks = true;
                    }
                }
            },
        );

        page.active_tab = next_tab;
        if req_audit && page.pending_audit.is_none() {
            page.pending_audit = Some(state.backend.list_audit(page.audit_limit));
        }
        if req_tasks {
            state.emit_event(UiEvent::RefreshTasks);
        }
        if req_evict && page.pending_evict_tasks.is_none() {
            page.pending_evict_tasks = Some(state.backend.evict_tasks());
        }
    });

    match page.active_tab {
        AuditTasksTab::Audit => {
            let base_spacing = ui.spacing().item_spacing;
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            if let Some(err) = page.audit_error.clone() {
                Frame::NONE
                    .fill(palette.bg_surface)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = base_spacing;
                        if error_banner(ui, &palette, &err) {
                            page.audit_error = None;
                        }
                    });
                hline(ui, &palette);
            }
            if let Some(err) = page.task_error.clone() {
                Frame::NONE
                    .fill(palette.bg_surface)
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = base_spacing;
                        if error_banner(ui, &palette, &err) {
                            page.task_error = None;
                        }
                    });
                hline(ui, &palette);
            }
            ui.spacing_mut().item_spacing = base_spacing;
            render_audit_tab(ui, &palette, state, &mut page);
        }
        AuditTasksTab::Tasks | AuditTasksTab::Transfers => {
            Frame::NONE
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    if let Some(err) = page.audit_error.clone() {
                        if error_banner(ui, &palette, &err) {
                            page.audit_error = None;
                        }
                        ui.add_space(6.0);
                    }
                    if let Some(err) = page.task_error.clone() {
                        if error_banner(ui, &palette, &err) {
                            page.task_error = None;
                        }
                        ui.add_space(6.0);
                    }

                    match page.active_tab {
                        AuditTasksTab::Tasks => render_tasks_tab(ui, &palette, state, &mut page),
                        AuditTasksTab::Transfers => {
                            render_transfers_tab(ui, &palette, state, &mut page)
                        }
                        AuditTasksTab::Audit => unreachable!(),
                    }
                });
        }
    }

    save_page_state(state, STATE_KEY, page);
}

fn poll_pending(state: &mut DesktopAppState, page: &mut AuditTasksPageState) {
    if let Some(res) = PendingResult::poll_slot(&mut page.pending_audit) {
        match res {
            Ok(rows) => {
                page.audit_rows = rows;
                page.audit_error = None;
            }
            Err(e) => {
                page.audit_error = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_task_page) {
        match res {
            Ok(tp) => {
                if page.selected_task_id.as_deref() == Some(tp.id.as_str()) {
                    page.current_page_idx = tp.page;
                    page.loaded_page = Some(tp);
                }
                page.task_error = None;
            }
            Err(e) => {
                page.task_error = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_cancel_task) {
        let finished_id = page.pending_cancel_task_id.take();
        match res {
            Ok(()) => {
                state.toast_info("已请求取消任务");
                state.emit_event(UiEvent::RefreshTasks);
            }
            Err(e) => {
                if let Some(id) = finished_id {
                    page.cancelling_task_ids.remove(&id);
                }
                page.task_error = Some(e.to_string());
            }
        }
    }
    if page.pending_cancel_task.is_none() && !page.cancelling_task_ids.is_empty() {
        page.cancelling_task_ids.retain(|id| {
            state
                .tasks
                .iter()
                .any(|t| t.id == *id && matches!(t.state, TaskState::Queued | TaskState::Running))
        });
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_evict_tasks) {
        match res {
            Ok(evicted) => {
                state.toast_info(format!("已清理 {evicted} 个已结束任务"));
                state.emit_event(UiEvent::RefreshTasks);
            }
            Err(e) => {
                page.task_error = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_cancel_transfer) {
        let finished_id = page.pending_cancel_transfer_id.take();
        match res {
            Ok(()) => {
                state.toast_info("已取消文件传输");
                state.emit_event(UiEvent::RefreshTasks);
            }
            Err(e) => {
                if let Some(id) = finished_id {
                    page.cancelling_transfer_ids.remove(&id);
                }
                page.task_error = Some(e.to_string());
            }
        }
    }
    if page.pending_cancel_transfer.is_none() && !page.cancelling_transfer_ids.is_empty() {
        page.cancelling_transfer_ids.retain(|id| {
            state.transfers.iter().any(|tr| {
                tr.id == *id
                    && matches!(
                        tr.status.to_ascii_lowercase().as_str(),
                        "running" | "queued"
                    )
            })
        });
    }
}

fn render_audit_tab(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
) {
    let q = page.audit_search.trim().to_ascii_lowercase();
    let mut filtered: Vec<AuditEntry> = page
        .audit_rows
        .iter()
        .filter(|r| {
            let ok_status =
                page.audit_status_filter.is_empty() || r.result_status == page.audit_status_filter;
            let ok_shell = page.audit_shell_filter.is_empty()
                || r.shell_id.as_deref() == Some(page.audit_shell_filter.as_str());
            let ok_q = if q.is_empty() {
                true
            } else {
                let (target_disp, _) = resolve_shell_display(&state.shells, r.shell_id.as_deref());
                r.actor.to_ascii_lowercase().contains(&q)
                    || r.action.to_ascii_lowercase().contains(&q)
                    || r.shell_id
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
                    || target_disp.to_ascii_lowercase().contains(&q)
                    || r.detail
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
            };
            ok_status && ok_shell && ok_q
        })
        .cloned()
        .collect();

    sort_audit_rows(&mut filtered, page.audit_sort_col, page.audit_sort_asc);

    if page.selected_audit_id.is_none()
        || !filtered
            .iter()
            .any(|e| Some(e.id) == page.selected_audit_id)
    {
        page.selected_audit_id = filtered.first().map(|e| e.id);
    }

    let mut nav_scroll_row: Option<usize> = None;
    if !filtered.is_empty() && !ui.ctx().wants_keyboard_input() {
        let (up, down) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
            )
        });
        if up || down {
            let cur_idx = page
                .selected_audit_id
                .and_then(|id| filtered.iter().position(|e| e.id == id))
                .unwrap_or(0);
            let next_idx = if down {
                (cur_idx + 1).min(filtered.len() - 1)
            } else {
                cur_idx.saturating_sub(1)
            };
            page.selected_audit_id = Some(filtered[next_idx].id);
            nav_scroll_row = Some(next_idx);
        }
    }

    let ok_count = filtered.iter().filter(|r| r.result_status == "ok").count();
    let err_count = filtered.len().saturating_sub(ok_count);
    let focus_search = ctrl_f_pressed(ui);
    let has_audit_filter = !page.audit_search.is_empty()
        || !page.audit_status_filter.is_empty()
        || !page.audit_shell_filter.is_empty();

    let base_spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;

    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = base_spacing;
            responsive_bar(
                ui,
                820.0,
                |ui| {
                    search_input_focusable(
                        ui,
                        &mut page.audit_search,
                        252.0,
                        "搜索操作人 / 动作 / 目标 / 详情",
                        focus_search,
                    );

                    egui::ComboBox::from_id_salt("audit_status_filter")
                        .selected_text(match page.audit_status_filter.as_str() {
                            "ok" => "成功",
                            "error" => "失败",
                            _ => "全部状态",
                        })
                        .width(88.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut page.audit_status_filter,
                                String::new(),
                                "全部状态",
                            );
                            ui.selectable_value(
                                &mut page.audit_status_filter,
                                "ok".to_string(),
                                "成功",
                            );
                            ui.selectable_value(
                                &mut page.audit_status_filter,
                                "error".to_string(),
                                "失败",
                            );
                        });

                    egui::ComboBox::from_id_salt("audit_shell_filter")
                        .selected_text(if page.audit_shell_filter.is_empty() {
                            "全部目标".to_string()
                        } else {
                            resolve_shell_display(&state.shells, Some(&page.audit_shell_filter)).0
                        })
                        .width(136.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut page.audit_shell_filter,
                                String::new(),
                                "全部目标",
                            );
                            for sh in &state.shells {
                                let (lbl, _) = resolve_shell_display(&state.shells, Some(&sh.id));
                                ui.selectable_value(
                                    &mut page.audit_shell_filter,
                                    sh.id.clone(),
                                    lbl,
                                );
                            }
                        });

                    ui.label(
                        RichText::new("条数:")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let prev_limit = page.audit_limit;
                    egui::ComboBox::from_id_salt("audit_limit_combo")
                        .selected_text(format!("{} 条", page.audit_limit))
                        .width(76.0)
                        .show_ui(ui, |ui| {
                            for &opt in &AUDIT_LIMIT_OPTIONS {
                                ui.selectable_value(
                                    &mut page.audit_limit,
                                    opt,
                                    format!("{opt} 条"),
                                );
                            }
                        });
                    if page.audit_limit != prev_limit {
                        page.pending_audit = Some(state.backend.list_audit(page.audit_limit));
                    }

                    ui.add_enabled_ui(has_audit_filter, |ui| {
                        if ghost_button(ui, palette, "重置", false).clicked() {
                            page.audit_search.clear();
                            page.audit_status_filter.clear();
                            page.audit_shell_filter.clear();
                        }
                    });
                },
                |ui| {
                    if err_count > 0 {
                        ui.label(
                            RichText::new(format!("失败 {err_count}"))
                                .size(metrics::FONT_SM)
                                .color(palette.danger),
                        );
                        ui.label(
                            RichText::new("·")
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                    }
                    ui.label(
                        RichText::new(format!("成功 {ok_count}"))
                            .size(metrics::FONT_SM)
                            .color(palette.success),
                    );
                    ui.label(
                        RichText::new("·")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.label(
                        RichText::new(format!("共 {} 条", filtered.len()))
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                },
            );
        });
    hline(ui, palette);

    let render_table = |ui: &mut Ui,
                        page: &mut AuditTasksPageState,
                        shells: &[PublicShellProfile],
                        filtered: &[AuditEntry],
                        table_h: f32| {
        let prev_hover = get_table_hovered_row(ui, "global_audit_table");
        let mut next_hover: Option<usize> = None;

        Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                ui.set_min_width(avail_w);
                ui.set_min_height(table_h);

                let row_count = filtered.len();
                let natural_h =
                    metrics::TABLE_HEADER_H + (row_count as f32 * metrics::TABLE_ROW_H) + 2.0;
                let actual_table_h = natural_h.min(table_h).max(metrics::TABLE_HEADER_H + 2.0);

                ui.allocate_ui_with_layout(
                    egui::vec2(avail_w, actual_table_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                        ui.set_min_width(avail_w);
                        ui.set_max_width(avail_w);

                        let header_rect = egui::Rect::from_min_size(
                            ui.cursor().min,
                            egui::vec2(avail_w, metrics::TABLE_HEADER_H),
                        );
                        ui.painter().rect_filled(
                            header_rect,
                            CornerRadius::ZERO,
                            palette.bg_elevated,
                        );
                        ui.painter().line_segment(
                            [
                                egui::pos2(header_rect.left(), header_rect.bottom() - 0.5),
                                egui::pos2(header_rect.right(), header_rect.bottom() - 0.5),
                            ],
                            Stroke::new(metrics::STROKE_UI, palette.border_strong),
                        );

                        let scroll_max = (actual_table_h - metrics::TABLE_HEADER_H).max(0.0);
                        let mut table = TableBuilder::new(ui)
                            .id_salt("global_audit_table")
                            .striped(false)
                            .resizable(true)
                            .cell_layout(Layout::left_to_right(Align::Center))
                            .min_scrolled_height(0.0)
                            .max_scroll_height(scroll_max)
                            .column(Column::initial(54.0).at_least(42.0))
                            .column(Column::initial(155.0).at_least(140.0))
                            .column(Column::initial(84.0).at_least(64.0))
                            .column(Column::initial(158.0).at_least(110.0))
                            .column(Column::initial(158.0).at_least(110.0))
                            .column(Column::initial(74.0).at_least(60.0))
                            .column(Column::remainder().at_least(160.0));
                        if let Some(row_idx) = nav_scroll_row {
                            table = table.scroll_to_row(row_idx, None);
                        }

                        table
                            .header(metrics::TABLE_HEADER_H, |mut header| {
                                let cols = [
                                    ("ID", Some(AuditSortCol::Id)),
                                    ("时间", Some(AuditSortCol::Time)),
                                    ("操作人", Some(AuditSortCol::Actor)),
                                    ("动作", Some(AuditSortCol::Action)),
                                    ("目标", None),
                                    ("状态", Some(AuditSortCol::Status)),
                                    ("详情", None),
                                ];
                                for (title, sort_opt) in cols {
                                    header.col(|ui| {
                                        paint_table_header_bg(ui, palette);
                                        ui.add_space(4.0);
                                        if let Some(sc) = sort_opt {
                                            if sort_header_button(
                                                ui,
                                                palette,
                                                title,
                                                sc,
                                                page.audit_sort_col,
                                                page.audit_sort_asc,
                                            ) {
                                                if page.audit_sort_col == sc {
                                                    page.audit_sort_asc = !page.audit_sort_asc;
                                                } else {
                                                    page.audit_sort_col = sc;
                                                    page.audit_sort_asc = false;
                                                }
                                            }
                                        } else {
                                            table_header_label(ui, palette, title);
                                        }
                                    });
                                }
                            })
                            .body(|body| {
                                body.rows(metrics::TABLE_ROW_H, filtered.len(), |mut row| {
                                    let row_idx = row.index();
                                    let entry = &filtered[row_idx];
                                    let is_sel = page.selected_audit_id == Some(entry.id);
                                    let is_hov = prev_hover == Some(row_idx);
                                    row.set_selected(false);

                                    let mut select_row = false;

                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, true, false,
                                        );
                                        let bg = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("audit_c0", entry.id)),
                                            egui::Sense::click(),
                                        );
                                        ui.add_space(4.0);
                                        let lbl = truncated_text(
                                            ui,
                                            palette,
                                            &entry.id.to_string(),
                                            true,
                                            false,
                                        );
                                        if bg.hovered() || lbl.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if bg.clicked() {
                                            select_row = true;
                                        }
                                    });
                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, false, false,
                                        );
                                        let bg = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("audit_c1", entry.id)),
                                            egui::Sense::click(),
                                        );
                                        ui.add_space(4.0);
                                        let ts_str = format_audit_ts(&entry.ts);
                                        let lbl = truncated_text(ui, palette, &ts_str, true, false);
                                        if bg.hovered() || lbl.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if bg.clicked() {
                                            select_row = true;
                                        }
                                    });
                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, false, false,
                                        );
                                        let bg = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("audit_c2", entry.id)),
                                            egui::Sense::click(),
                                        );
                                        ui.add_space(4.0);
                                        let lbl =
                                            truncated_text(ui, palette, &entry.actor, false, false);
                                        if bg.hovered() || lbl.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if bg.clicked() {
                                            select_row = true;
                                        }
                                    });
                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, false, false,
                                        );
                                        let bg = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("audit_c3", entry.id)),
                                            egui::Sense::click(),
                                        );
                                        ui.add_space(4.0);
                                        let lbl =
                                            truncated_text(ui, palette, &entry.action, true, false)
                                                .on_hover_text(&entry.action);
                                        if bg.hovered() || lbl.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if bg.clicked() {
                                            select_row = true;
                                        }
                                    });
                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, false, false,
                                        );
                                        let bg = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("audit_c4", entry.id)),
                                            egui::Sense::click(),
                                        );
                                        ui.add_space(4.0);
                                        let (target_disp, target_tip) = resolve_shell_display(
                                            shells,
                                            entry.shell_id.as_deref(),
                                        );
                                        let mut lbl =
                                            truncated_text(ui, palette, &target_disp, false, false);
                                        if let Some(tip) = target_tip {
                                            lbl = lbl.on_hover_text(tip);
                                        }
                                        if bg.hovered() || lbl.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if bg.clicked() {
                                            select_row = true;
                                        }
                                    });
                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, false, false,
                                        );
                                        let bg = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("audit_c5", entry.id)),
                                            egui::Sense::click(),
                                        );
                                        ui.add_space(4.0);
                                        let is_ok = entry.result_status == "ok";
                                        let color = if is_ok {
                                            palette.success
                                        } else {
                                            palette.danger
                                        };
                                        let status_lbl = if is_ok { "成功" } else { "失败" };
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(10.0, 14.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(dot_rect.center(), 3.2, color);
                                        ui.add_space(2.0);
                                        let lbl = ui.label(
                                            RichText::new(status_lbl)
                                                .size(metrics::FONT_SM)
                                                .color(color),
                                        );
                                        if bg.hovered() || lbl.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if bg.clicked() {
                                            select_row = true;
                                        }
                                    });
                                    row.col(|ui| {
                                        paint_table_cell_bg(
                                            ui, palette, row_idx, is_sel, is_hov, false, true,
                                        );
                                        let bg = ui.interact(
                                            ui.max_rect(),
                                            ui.id().with(("audit_c6", entry.id)),
                                            egui::Sense::click(),
                                        );
                                        ui.add_space(4.0);
                                        let detail = entry.detail.as_deref().unwrap_or("-");
                                        let mut lbl =
                                            truncated_text(ui, palette, detail, true, false);
                                        if detail != "-" {
                                            lbl = lbl.on_hover_text(detail);
                                        }
                                        if bg.hovered() || lbl.hovered() {
                                            next_hover = Some(row_idx);
                                        }
                                        if bg.clicked() {
                                            select_row = true;
                                        }
                                    });

                                    if select_row {
                                        page.selected_audit_id = Some(entry.id);
                                    }
                                });
                            });
                    },
                );
            });

        set_table_hovered_row(ui, "global_audit_table", next_hover);
    };

    if filtered.is_empty() {
        let table_h = (ui.available_height() - 32.0).max(140.0);
        ui.spacing_mut().item_spacing = base_spacing;
        render_table(ui, page, &state.shells, &filtered, table_h);
        Frame::NONE
            .fill(palette.bg_surface)
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("暂无匹配的审计记录，可调整筛选条件或点击右上「刷新审计」。")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            });
        return;
    }

    struct AuditSplitCtx<'a> {
        state: &'a mut DesktopAppState,
        page: &'a mut AuditTasksPageState,
        filtered: &'a [AuditEntry],
    }

    let mut split_ctx = AuditSplitCtx {
        state,
        page,
        filtered: &filtered,
    };

    split_vertical_panes_resizable(
        ui,
        palette,
        SplitPaneSpec::new(egui::Id::new("audit_log_vsplit"), 0.58, 160.0, 186.0),
        &mut split_ctx,
        |ui, ctx, top_h| {
            ui.spacing_mut().item_spacing = base_spacing;
            let table_h = top_h.max(120.0);
            render_table(ui, ctx.page, &ctx.state.shells, ctx.filtered, table_h);
        },
        |ui, ctx, bottom_h| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            if let Some(entry) = ctx
                .filtered
                .iter()
                .find(|e| Some(e.id) == ctx.page.selected_audit_id)
                .or_else(|| ctx.filtered.first())
            {
                let (target_disp, target_tip) =
                    resolve_shell_display(&ctx.state.shells, entry.shell_id.as_deref());
                let mut json_pretty = format_audit_detail_json(entry);
                let is_ok = entry.result_status == "ok";
                let status_color = if is_ok {
                    palette.success
                } else {
                    palette.danger
                };
                let status_cn = if is_ok { "成功" } else { "失败" };
                let has_open_target = entry
                    .shell_id
                    .as_deref()
                    .is_some_and(|sid| ctx.state.find_shell(sid).is_some());
                let digest_opt = entry
                    .params_digest
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                Frame::NONE
                    .fill(palette.bg_surface)
                    .inner_margin(Margin::same(0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width().max(180.0));
                        ui.set_min_height(bottom_h.max(120.0));
                        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;

                        toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
                            ui.horizontal(|ui| {
                                let avail_w = ui.available_width();
                                let right_w = if has_open_target { 204.0 } else { 94.0 };
                                let left_w = (avail_w - right_w).max(120.0);

                                ui.allocate_ui_with_layout(
                                    egui::vec2(left_w, metrics::CONTROL_H),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        ui.label(
                                            RichText::new(format!("记录 #{}", entry.id))
                                                .font(theme::semibold_font_for(
                                                    ui,
                                                    metrics::FONT_MD,
                                                ))
                                                .color(palette.text_primary),
                                        );
                                        ui.label(
                                            RichText::new("·")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.label(
                                            RichText::new(&entry.action)
                                                .font(FontId::monospace(metrics::FONT_SM))
                                                .color(palette.accent_text),
                                        )
                                        .on_hover_text(&entry.action);
                                        ui.label(
                                            RichText::new("·")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            egui::vec2(8.0, 14.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            dot_rect.center(),
                                            3.0,
                                            status_color,
                                        );
                                        ui.label(
                                            RichText::new(status_cn)
                                                .size(metrics::FONT_SM)
                                                .color(status_color),
                                        );
                                        ui.label(
                                            RichText::new("·")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.label(
                                            RichText::new(format_audit_ts(&entry.ts))
                                                .font(FontId::monospace(metrics::FONT_SM))
                                                .color(palette.text_muted),
                                        );
                                        ui.label(
                                            RichText::new(format!("· 操作人 {}", entry.actor))
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        if entry.shell_id.is_some() {
                                            let resp = ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("· 目标 {target_disp}"))
                                                        .size(metrics::FONT_SM)
                                                        .color(palette.text_muted),
                                                )
                                                .truncate(),
                                            );
                                            if let Some(tip) = target_tip.as_deref() {
                                                resp.on_hover_text(tip);
                                            }
                                        }
                                    },
                                );

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if secondary_button(ui, palette, "复制 JSON").clicked() {
                                        copy_with_toast(ctx.state, json_pretty.clone());
                                    }
                                    if let Some(ref sid) = entry.shell_id {
                                        if has_open_target
                                            && secondary_button(ui, palette, "打开目标工作台")
                                                .clicked()
                                        {
                                            ctx.state.emit_event(UiEvent::OpenWorkbench {
                                                shell_id: sid.clone(),
                                                tab: Some(WorkbenchTab::Audit),
                                            });
                                        }
                                    }
                                });
                            });
                        });

                        if let Some(digest) = digest_opt {
                            toolbar_strip(ui, palette, metrics::SUB_BAR_H, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(
                                        RichText::new("摘要")
                                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                            .color(palette.text_muted),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(digest)
                                                .monospace()
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_primary),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(digest);
                                });
                            });
                        }

                        let header_rows_h = metrics::SUB_BAR_H
                            + if digest_opt.is_some() {
                                metrics::SUB_BAR_H
                            } else {
                                0.0
                            }
                            + 2.0;
                        let code_h = (bottom_h - header_rows_h).max(90.0);
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing = base_spacing;
                            numbered_code_area(
                                ui,
                                palette,
                                CodeAreaSpec {
                                    id_salt: "audit_detail_json_viewer",
                                    title: "",
                                    editable: false,
                                    show_copy: false,
                                    max_height: code_h,
                                    lang: CodeLang::Json,
                                    wrap: true,
                                },
                                &mut json_pretty,
                                |_| {},
                            );
                        });
                    });
            }
        },
    );
}

fn render_tasks_tab(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
) {
    let focus_search = ctrl_f_pressed(ui);
    let total_cnt = state.tasks.len();
    let running_cnt = state
        .tasks
        .iter()
        .filter(|t| matches!(t.state, TaskState::Queued | TaskState::Running))
        .count();
    let done_cnt = state
        .tasks
        .iter()
        .filter(|t| matches!(t.state, TaskState::Done))
        .count();
    let failed_cnt = state
        .tasks
        .iter()
        .filter(|t| matches!(t.state, TaskState::Failed | TaskState::Cancelled))
        .count();

    let q = page.task_search.trim().to_ascii_lowercase();
    let tasks: Vec<TaskStatus> = state
        .tasks
        .iter()
        .filter(|t| {
            let ok_state = match page.task_state_filter.as_str() {
                "running" => matches!(t.state, TaskState::Queued | TaskState::Running),
                "done" => matches!(t.state, TaskState::Done),
                "failed" => matches!(t.state, TaskState::Failed | TaskState::Cancelled),
                _ => true,
            };
            let ok_q = q.is_empty()
                || t.id.to_ascii_lowercase().contains(&q)
                || t.kind.to_ascii_lowercase().contains(&q)
                || t.message.to_ascii_lowercase().contains(&q)
                || t.error
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&q);
            ok_state && ok_q
        })
        .cloned()
        .collect();

    let shown_cnt = tasks.len();
    let has_task_filter = !page.task_search.is_empty() || !page.task_state_filter.is_empty();

    responsive_bar(
        ui,
        760.0,
        |ui| {
            search_input_focusable(
                ui,
                &mut page.task_search,
                248.0,
                "搜索任务 ID / 类型 / 消息",
                focus_search,
            );

            egui::ComboBox::from_id_salt("tasks_state_filter")
                .selected_text(match page.task_state_filter.as_str() {
                    "running" => "运行中",
                    "done" => "已完成",
                    "failed" => "失败/取消",
                    _ => "全部状态",
                })
                .width(105.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut page.task_state_filter, String::new(), "全部状态");
                    ui.selectable_value(
                        &mut page.task_state_filter,
                        "running".to_string(),
                        "运行中",
                    );
                    ui.selectable_value(&mut page.task_state_filter, "done".to_string(), "已完成");
                    ui.selectable_value(
                        &mut page.task_state_filter,
                        "failed".to_string(),
                        "失败/取消",
                    );
                });

            ui.add_enabled_ui(has_task_filter, |ui| {
                if ghost_button(ui, palette, "重置", false).clicked() {
                    page.task_search.clear();
                    page.task_state_filter.clear();
                }
            });
        },
        |ui| {
            if running_cnt > 0 {
                ui.label(
                    RichText::new(format!("运行中 {running_cnt}"))
                        .size(metrics::FONT_SM)
                        .color(palette.accent_text),
                );
                ui.label(
                    RichText::new("·")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
            if failed_cnt > 0 {
                ui.label(
                    RichText::new(format!("失败/取消 {failed_cnt}"))
                        .size(metrics::FONT_SM)
                        .color(palette.danger),
                );
                ui.label(
                    RichText::new("·")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
            ui.label(
                RichText::new(format!("已完成 {done_cnt}"))
                    .size(metrics::FONT_SM)
                    .color(palette.success),
            );
            ui.label(
                RichText::new("·")
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
            let total_lbl = if shown_cnt == total_cnt {
                format!("共 {total_cnt} 条")
            } else {
                format!("显示 {shown_cnt} / {total_cnt}")
            };
            ui.label(
                RichText::new(total_lbl)
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
        },
    );

    ui.add_space(6.0);

    let selected_task: Option<TaskStatus> = page
        .selected_task_id
        .as_deref()
        .and_then(|id| state.tasks.iter().find(|t| t.id == id))
        .cloned();

    let avail_h = ui.available_height().max(260.0);
    let table_h = match (&selected_task, page.task_output_collapsed) {
        (Some(_), false) => (avail_h * 0.42).clamp(140.0, 260.0),
        (Some(t), true) => {
            let strip_h = if t.error.as_deref().is_some_and(|e| !e.trim().is_empty()) {
                118.0
            } else {
                68.0
            };
            (avail_h - strip_h).max(150.0)
        }
        (None, _) => (avail_h - 8.0).max(180.0),
    };
    let prev_hover = get_table_hovered_row(ui, "global_tasks_table");
    let mut next_hover: Option<usize> = None;

    let mut inspect_req: Option<(String, usize, bool)> = None;
    let mut cancel_req: Option<String> = None;

    bordered_table_frame(palette).show(ui, |ui| {
        ui.set_min_height(table_h);
        ui.set_min_width(ui.available_width());
        let scroll_max = (table_h - metrics::TABLE_HEADER_H - 4.0).max(90.0);
        TableBuilder::new(ui)
            .id_salt("global_tasks_table")
            .striped(false)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .max_scroll_height(scroll_max)
            .column(Column::initial(145.0).at_least(100.0))
            .column(Column::initial(125.0).at_least(85.0))
            .column(Column::initial(80.0).at_least(68.0))
            .column(Column::initial(126.0).at_least(98.0))
            .column(Column::initial(58.0).at_least(48.0))
            .column(Column::remainder().at_least(140.0))
            .column(Column::initial(126.0).at_least(108.0))
            .header(metrics::TABLE_HEADER_H, |mut header| {
                for h in ["任务 ID", "类型", "状态", "进度", "页数", "消息", "操作"] {
                    header.col(|ui| {
                        paint_table_header_bg(ui, palette);
                        ui.add_space(4.0);
                        table_header_label(ui, palette, h);
                    });
                }
            })
            .body(|body| {
                body.rows(metrics::TABLE_ROW_H, tasks.len(), |mut row| {
                    let row_idx = row.index();
                    let t = &tasks[row_idx];
                    let is_sel = page.selected_task_id.as_deref() == Some(t.id.as_str());
                    let is_hov = prev_hover == Some(row_idx);
                    row.set_selected(false);
                    let mut row_clicked = false;
                    let mut force_expand = false;

                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, true, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("task_c0", &t.id)),
                            egui::Sense::click(),
                        );
                        ui.add_space(4.0);
                        let lbl = truncated_text(ui, palette, &t.id, true, is_sel);
                        if bg.hovered() || lbl.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            row_clicked = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("task_c1", &t.id)),
                            egui::Sense::click(),
                        );
                        let lbl = truncated_text(ui, palette, &t.kind, false, is_sel);
                        if bg.hovered() || lbl.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            row_clicked = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("task_c2", &t.id)),
                            egui::Sense::click(),
                        );
                        task_state_badge(ui, palette, t.state);
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            row_clicked = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("task_c3", &t.id)),
                            egui::Sense::click(),
                        );
                        if let Some(frac) = task_progress_fraction(t) {
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .desired_height(14.0)
                                    .show_percentage(),
                            );
                        } else if matches!(t.state, TaskState::Queued | TaskState::Running) {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(13.0).color(palette.text_muted));
                                let txt = if t.progress_done > 0 {
                                    format!("已处理 {}", t.progress_done)
                                } else {
                                    "执行中...".to_string()
                                };
                                truncated_text(ui, palette, &txt, true, is_sel);
                            });
                        } else {
                            let txt = if t.progress_done > 0 {
                                format!("已处理 {}", t.progress_done)
                            } else {
                                "-".to_string()
                            };
                            truncated_text(ui, palette, &txt, true, is_sel);
                        }
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            row_clicked = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("task_c4", &t.id)),
                            egui::Sense::click(),
                        );
                        let lbl = truncated_text(ui, palette, &t.pages.to_string(), true, is_sel);
                        if bg.hovered() || lbl.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            row_clicked = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("task_c5", &t.id)),
                            egui::Sense::click(),
                        );
                        let msg = t.error.as_deref().unwrap_or(t.message.as_str());
                        let mut lbl = truncated_text(ui, palette, msg, false, is_sel);
                        if !msg.trim().is_empty() {
                            lbl = lbl.on_hover_text(msg);
                        }
                        if bg.hovered() || lbl.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            row_clicked = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, true);
                        ui.horizontal(|ui| {
                            if ghost_button(ui, palette, "查看", false).clicked() {
                                row_clicked = true;
                                force_expand = true;
                            }
                            if matches!(t.state, TaskState::Queued | TaskState::Running) {
                                let is_cancelling = page.cancelling_task_ids.contains(&t.id);
                                if is_cancelling {
                                    ui.add_enabled_ui(false, |ui| {
                                        let _ = ghost_button(ui, palette, "取消中...", false);
                                    });
                                } else {
                                    ui.add_enabled_ui(page.pending_cancel_task.is_none(), |ui| {
                                        if ghost_button(ui, palette, "取消", false).clicked() {
                                            cancel_req = Some(t.id.clone());
                                        }
                                    });
                                }
                            }
                        });
                    });

                    if row_clicked {
                        inspect_req = Some((t.id.clone(), 0, force_expand));
                    }
                });
            });
    });

    set_table_hovered_row(ui, "global_tasks_table", next_hover);

    if tasks.is_empty() {
        ui.add_space(6.0);
        let empty_hint = if has_task_filter {
            "暂无匹配的异步任务，可点击「重置」清除筛选。"
        } else {
            "当前没有后台异步任务。"
        };
        ui.label(
            RichText::new(empty_hint)
                .size(metrics::FONT_SM)
                .color(palette.text_muted),
        );
    }

    if let Some((tid, pg, force_expand)) = inspect_req {
        let is_new_task = page.selected_task_id.as_deref() != Some(tid.as_str());
        page.selected_task_id = Some(tid.clone());
        if is_new_task || force_expand {
            page.task_output_collapsed = false;
        }
        if is_new_task {
            page.loaded_page = None;
        }
        page.current_page_idx = pg;
        page.pending_task_page = Some(state.backend.get_task_page(tid, pg));
    }
    if let Some(tid) = cancel_req {
        page.cancelling_task_ids.insert(tid.clone());
        page.pending_cancel_task_id = Some(tid.clone());
        page.pending_cancel_task = Some(state.backend.cancel_task(tid));
    }

    if let Some(sel_task) = selected_task {
        ui.add_space(6.0);
        let (target_disp, target_tip) =
            resolve_shell_display(&state.shells, sel_task.shell_id.as_deref());
        let has_loaded_for_sel = page
            .loaded_page
            .as_ref()
            .is_some_and(|tp| tp.id == sel_task.id);

        bottom_detail_bar(ui, palette, |ui| {
            responsive_bar(
                ui,
                680.0,
                |ui| {
                    ui.label(
                        RichText::new(&sel_task.id)
                            .font(theme::semibold_font_for(ui, metrics::FONT_MD))
                            .color(palette.text_primary),
                    );
                    ui.label(
                        RichText::new(format!("· {}", sel_task.kind))
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    task_state_badge(ui, palette, sel_task.state);
                    if sel_task.shell_id.is_some() {
                        let resp = ui.label(
                            RichText::new(format!("· 目标 {target_disp}"))
                                .size(metrics::FONT_SM)
                                .color(palette.text_muted),
                        );
                        if let Some(tip) = target_tip.as_deref() {
                            resp.on_hover_text(tip);
                        }
                    }
                    ui.label(
                        RichText::new(format!(
                            "· 创建 {}",
                            format_ts_datetime(sel_task.created_at_ms)
                        ))
                        .font(FontId::monospace(metrics::FONT_SM))
                        .color(palette.text_muted),
                    );
                    if let Some(fin_ms) = sel_task.finished_at_ms {
                        ui.label(
                            RichText::new(format!("· 结束 {}", format_ts_datetime(fin_ms)))
                                .font(FontId::monospace(metrics::FONT_SM))
                                .color(palette.text_muted),
                        );
                    }
                    ui.label(
                        RichText::new(format!(
                            "· {} 页 / {} 字符",
                            sel_task.pages, sel_task.total_chars
                        ))
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                    );
                },
                |ui| {
                    let toggle_lbl = if page.task_output_collapsed {
                        "展开输出"
                    } else {
                        "收起"
                    };
                    if ghost_button(ui, palette, toggle_lbl, false).clicked() {
                        page.task_output_collapsed = !page.task_output_collapsed;
                        if !page.task_output_collapsed
                            && !has_loaded_for_sel
                            && page.pending_task_page.is_none()
                        {
                            page.pending_task_page = Some(
                                state
                                    .backend
                                    .get_task_page(sel_task.id.clone(), page.current_page_idx),
                            );
                        }
                    }
                },
            );

            if let Some(err) = sel_task.error.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.add_space(4.0);
                inline_error_strip(
                    ui,
                    palette,
                    "task_selected_error_scroll",
                    "任务错误",
                    None,
                    err,
                    state,
                );
            } else if !sel_task.message.trim().is_empty() {
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("消息: {}", sel_task.message))
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    )
                    .truncate(),
                )
                .on_hover_text(&sel_task.message);
            }
        });

        if !page.task_output_collapsed {
            ui.add_space(4.0);
            if let Some(tp) = page
                .loaded_page
                .as_ref()
                .filter(|tp| tp.id == sel_task.id)
                .cloned()
            {
                let mut content = tp.content.clone();
                let out_h = (ui.available_height() - 48.0).clamp(130.0, 280.0);
                let title = format!(
                    "任务输出: {} （第 {} / {} 页）",
                    tp.id,
                    tp.page + 1,
                    tp.pages.max(1)
                );
                numbered_code_area(
                    ui,
                    palette,
                    CodeAreaSpec {
                        id_salt: "audit_task_page_output",
                        title: &title,
                        editable: false,
                        show_copy: true,
                        max_height: out_h,
                        lang: CodeLang::Auto,
                        wrap: false,
                    },
                    &mut content,
                    |ui| {
                        if ui.small_button("刷新本页").clicked() {
                            page.pending_task_page =
                                Some(state.backend.get_task_page(tp.id.clone(), tp.page));
                        }
                        if ui
                            .add_enabled(
                                tp.page + 1 < tp.pages,
                                egui::Button::new("下一页").small(),
                            )
                            .clicked()
                        {
                            page.pending_task_page =
                                Some(state.backend.get_task_page(tp.id.clone(), tp.page + 1));
                        }
                        if ui
                            .add_enabled(tp.page > 0, egui::Button::new("上一页").small())
                            .clicked()
                        {
                            page.pending_task_page =
                                Some(state.backend.get_task_page(tp.id.clone(), tp.page - 1));
                        }
                    },
                );
            } else if page.pending_task_page.is_some() {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(13.0).color(palette.text_muted));
                    ui.label(
                        RichText::new("正在加载任务分页输出...")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                });
            } else if sel_task.pages == 0 {
                ui.label(
                    RichText::new("该任务暂无分页输出。")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
        }
    }
}

fn render_transfers_tab(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
) {
    let focus_search = ctrl_f_pressed(ui);
    let total_cnt = state.transfers.len();
    let active_cnt = state
        .transfers
        .iter()
        .filter(|tr| {
            matches!(
                tr.status.to_ascii_lowercase().as_str(),
                "running" | "queued"
            )
        })
        .count();
    let failed_cnt = state
        .transfers
        .iter()
        .filter(|tr| tr.status.eq_ignore_ascii_case("failed"))
        .count();

    let q = page.transfer_search.trim().to_ascii_lowercase();
    let filtered: Vec<FileTransferRecord> = state
        .transfers
        .iter()
        .filter(|tr| {
            let dir_lower = tr.direction.to_ascii_lowercase();
            let ok_dir =
                page.transfer_dir_filter.is_empty() || dir_lower == page.transfer_dir_filter;
            let st_lower = tr.status.to_ascii_lowercase();
            let ok_status = match page.transfer_status_filter.as_str() {
                "running" => matches!(st_lower.as_str(), "running" | "queued"),
                "done" => matches!(st_lower.as_str(), "done" | "completed"),
                "failed" => matches!(st_lower.as_str(), "failed" | "cancelled"),
                _ => true,
            };
            let ok_q = if q.is_empty() {
                true
            } else {
                let (target_disp, _) = resolve_shell_display(&state.shells, Some(&tr.shell_id));
                tr.shell_id.to_ascii_lowercase().contains(&q)
                    || target_disp.to_ascii_lowercase().contains(&q)
                    || tr.remote_path.to_ascii_lowercase().contains(&q)
                    || tr.local_name.to_ascii_lowercase().contains(&q)
                    || tr
                        .error
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&q)
            };
            ok_dir && ok_status && ok_q
        })
        .cloned()
        .collect();

    if page.selected_transfer_id.is_none()
        || !filtered
            .iter()
            .any(|tr| Some(tr.id.as_str()) == page.selected_transfer_id.as_deref())
    {
        page.selected_transfer_id = filtered.first().map(|tr| tr.id.clone());
    }

    let has_tr_filter = !page.transfer_search.is_empty()
        || !page.transfer_dir_filter.is_empty()
        || !page.transfer_status_filter.is_empty();

    responsive_bar(
        ui,
        780.0,
        |ui| {
            search_input_focusable(
                ui,
                &mut page.transfer_search,
                236.0,
                "搜索目标 / 远端路径 / 错误",
                focus_search,
            );

            egui::ComboBox::from_id_salt("transfer_dir_filter")
                .selected_text(match page.transfer_dir_filter.as_str() {
                    "upload" => "上传",
                    "download" => "下载",
                    _ => "全部方向",
                })
                .width(88.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut page.transfer_dir_filter, String::new(), "全部方向");
                    ui.selectable_value(
                        &mut page.transfer_dir_filter,
                        "upload".to_string(),
                        "上传",
                    );
                    ui.selectable_value(
                        &mut page.transfer_dir_filter,
                        "download".to_string(),
                        "下载",
                    );
                });

            egui::ComboBox::from_id_salt("transfer_status_filter")
                .selected_text(match page.transfer_status_filter.as_str() {
                    "running" => "进行中",
                    "done" => "已完成",
                    "failed" => "失败/取消",
                    _ => "全部状态",
                })
                .width(98.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut page.transfer_status_filter,
                        String::new(),
                        "全部状态",
                    );
                    ui.selectable_value(
                        &mut page.transfer_status_filter,
                        "running".to_string(),
                        "进行中",
                    );
                    ui.selectable_value(
                        &mut page.transfer_status_filter,
                        "done".to_string(),
                        "已完成",
                    );
                    ui.selectable_value(
                        &mut page.transfer_status_filter,
                        "failed".to_string(),
                        "失败/取消",
                    );
                });

            ui.add_enabled_ui(has_tr_filter, |ui| {
                if ghost_button(ui, palette, "重置", false).clicked() {
                    page.transfer_search.clear();
                    page.transfer_dir_filter.clear();
                    page.transfer_status_filter.clear();
                }
            });
        },
        |ui| {
            if active_cnt > 0 {
                ui.label(
                    RichText::new(format!("进行中 {active_cnt}"))
                        .size(metrics::FONT_SM)
                        .color(palette.accent_text),
                );
                ui.label(
                    RichText::new("·")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
            if failed_cnt > 0 {
                ui.label(
                    RichText::new(format!("失败 {failed_cnt}"))
                        .size(metrics::FONT_SM)
                        .color(palette.danger),
                );
                ui.label(
                    RichText::new("·")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
            }
            let cnt_lbl = if filtered.len() == total_cnt {
                format!("共 {total_cnt} 条")
            } else {
                format!("显示 {} / {total_cnt}", filtered.len())
            };
            ui.label(
                RichText::new(cnt_lbl)
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
        },
    );

    ui.add_space(6.0);

    let selected_tr = page
        .selected_transfer_id
        .as_deref()
        .and_then(|id| filtered.iter().find(|tr| tr.id == id))
        .or_else(|| filtered.first())
        .cloned();
    let has_err_detail = selected_tr
        .as_ref()
        .and_then(|tr| tr.error.as_deref())
        .is_some_and(|e| !e.trim().is_empty());

    let avail_h = ui.available_height().max(220.0);
    let err_reserve = if has_err_detail { 96.0 } else { 4.0 };
    let table_h = (avail_h - err_reserve).max(140.0);
    let prev_hover = get_table_hovered_row(ui, "global_transfers_table");
    let mut next_hover: Option<usize> = None;
    let mut cancel_tr: Option<String> = None;

    bordered_table_frame(palette).show(ui, |ui| {
        ui.set_min_height(table_h);
        ui.set_min_width(ui.available_width());
        let max_scroll = (table_h - metrics::TABLE_HEADER_H - 4.0).max(90.0);
        TableBuilder::new(ui)
            .id_salt("global_transfers_table")
            .striped(false)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .max_scroll_height(max_scroll)
            .column(Column::initial(64.0).at_least(54.0))
            .column(Column::initial(136.0).at_least(92.0))
            .column(Column::remainder().at_least(180.0))
            .column(Column::initial(78.0).at_least(68.0))
            .column(Column::initial(114.0).at_least(90.0))
            .column(Column::initial(135.0).at_least(110.0))
            .column(Column::initial(145.0).at_least(120.0))
            .column(Column::initial(76.0).at_least(60.0))
            .header(metrics::TABLE_HEADER_H, |mut header| {
                for h in [
                    "方向",
                    "目标",
                    "远端路径",
                    "状态",
                    "进度",
                    "传输量",
                    "更新时间",
                    "操作",
                ] {
                    header.col(|ui| {
                        paint_table_header_bg(ui, palette);
                        ui.add_space(4.0);
                        table_header_label(ui, palette, h);
                    });
                }
            })
            .body(|body| {
                body.rows(metrics::TABLE_ROW_H, filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let tr = &filtered[row_idx];
                    let is_sel = page.selected_transfer_id.as_deref() == Some(tr.id.as_str());
                    let is_hov = prev_hover == Some(row_idx);
                    row.set_selected(false);
                    let mut select_row = false;

                    let st_lower = tr.status.to_ascii_lowercase();

                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, true, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("tr_c0", &tr.id)),
                            egui::Sense::click(),
                        );
                        ui.add_space(4.0);
                        let dir_lower = tr.direction.to_ascii_lowercase();
                        let dir_cn = match dir_lower.as_str() {
                            "upload" => "上传",
                            "download" => "下载",
                            other => other,
                        };
                        status_badge(ui, palette, dir_cn, BadgeTone::Info);
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("tr_c1", &tr.id)),
                            egui::Sense::click(),
                        );
                        let (target_disp, target_tip) =
                            resolve_shell_display(&state.shells, Some(&tr.shell_id));
                        let mut lbl = truncated_text(ui, palette, &target_disp, false, is_sel);
                        if let Some(tip) = target_tip {
                            lbl = lbl.on_hover_text(tip);
                        }
                        if bg.hovered() || lbl.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("tr_c2", &tr.id)),
                            egui::Sense::click(),
                        );
                        let lbl = truncated_text(ui, palette, &tr.remote_path, true, is_sel)
                            .on_hover_text(&tr.remote_path);
                        if bg.hovered() || lbl.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("tr_c3", &tr.id)),
                            egui::Sense::click(),
                        );
                        let (st_cn, tone) = match st_lower.as_str() {
                            "done" | "completed" => ("已完成", BadgeTone::Success),
                            "running" => ("运行中", BadgeTone::Info),
                            "queued" => ("排队中", BadgeTone::Warning),
                            "failed" => ("失败", BadgeTone::Danger),
                            "cancelled" => ("已取消", BadgeTone::Warning),
                            _ => (tr.status.as_str(), BadgeTone::Neutral),
                        };
                        status_badge(ui, palette, st_cn, tone);
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("tr_c4", &tr.id)),
                            egui::Sense::click(),
                        );
                        if tr.bytes_total > 0 {
                            let frac =
                                (tr.bytes_done as f32 / tr.bytes_total as f32).clamp(0.0, 1.0);
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .desired_height(14.0)
                                    .show_percentage(),
                            );
                        } else if matches!(st_lower.as_str(), "running" | "queued") {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(13.0).color(palette.text_muted));
                                truncated_text(
                                    ui,
                                    palette,
                                    &format_bytes(tr.bytes_done),
                                    true,
                                    is_sel,
                                );
                            });
                        } else {
                            truncated_text(ui, palette, "-", true, is_sel);
                        }
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("tr_c5", &tr.id)),
                            egui::Sense::click(),
                        );
                        let txt = format!(
                            "{} / {}",
                            format_bytes(tr.bytes_done),
                            format_bytes(tr.bytes_total)
                        );
                        let lbl = truncated_text(ui, palette, &txt, true, is_sel);
                        if bg.hovered() || lbl.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("tr_c6", &tr.id)),
                            egui::Sense::click(),
                        );
                        let lbl = truncated_text(
                            ui,
                            palette,
                            &format_ts_datetime(tr.updated_at_ms),
                            true,
                            is_sel,
                        );
                        if bg.hovered() || lbl.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, true);
                        if matches!(st_lower.as_str(), "running" | "queued") {
                            let is_cancelling = page.cancelling_transfer_ids.contains(&tr.id);
                            if is_cancelling {
                                ui.add_enabled_ui(false, |ui| {
                                    let _ = ghost_button(ui, palette, "取消中...", false);
                                });
                            } else {
                                ui.add_enabled_ui(page.pending_cancel_transfer.is_none(), |ui| {
                                    if ghost_button(ui, palette, "取消", false).clicked() {
                                        cancel_tr = Some(tr.id.clone());
                                    }
                                });
                            }
                        }
                    });

                    if select_row {
                        page.selected_transfer_id = Some(tr.id.clone());
                    }
                });
            });
    });

    set_table_hovered_row(ui, "global_transfers_table", next_hover);

    if let Some(tid) = cancel_tr {
        page.cancelling_transfer_ids.insert(tid.clone());
        page.pending_cancel_transfer_id = Some(tid.clone());
        page.pending_cancel_transfer = Some(state.backend.cancel_transfer(tid));
    }

    if filtered.is_empty() {
        ui.add_space(6.0);
        let empty_hint = if has_tr_filter {
            "暂无匹配的文件传输记录，可点击「重置」清除筛选。"
        } else {
            "当前无文件分块传输任务。"
        };
        ui.label(
            RichText::new(empty_hint)
                .size(metrics::FONT_SM)
                .color(palette.text_muted),
        );
    }

    if let Some(tr) = selected_tr {
        if let Some(err) = tr.error.as_deref().filter(|s| !s.trim().is_empty()) {
            ui.add_space(6.0);
            let (target_disp, _) = resolve_shell_display(&state.shells, Some(&tr.shell_id));
            let dir_lower = tr.direction.to_ascii_lowercase();
            let dir_cn = match dir_lower.as_str() {
                "upload" => "上传",
                "download" => "下载",
                other => other,
            };
            let ctx = format!("{dir_cn} · {target_disp} · {}", tr.remote_path);
            bottom_detail_bar(ui, palette, |ui| {
                inline_error_strip(
                    ui,
                    palette,
                    "transfer_selected_error_scroll",
                    "传输失败详情",
                    Some(&ctx),
                    err,
                    state,
                );
            });
        }
    }
}

/// Resolve a target `shell_id` into `(display_label, hover_tooltip)` showing `remark` or truncated `url`.
fn resolve_shell_display(
    shells: &[PublicShellProfile],
    shell_id: Option<&str>,
) -> (String, Option<String>) {
    let Some(sid) = shell_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return ("-".to_string(), None);
    };
    if let Some(sh) = shells.iter().find(|s| s.id == sid) {
        let remark = sh.remark.trim();
        let display = if !remark.is_empty() {
            remark.to_string()
        } else {
            truncate_display(&sh.url, 32)
        };
        let tip = if !remark.is_empty() {
            format!("{remark}\n{}\nID: {sid}", sh.url)
        } else {
            format!("{}\nID: {sid}", sh.url)
        };
        (display, Some(tip))
    } else {
        (truncate_display(sid, 18), Some(format!("ID: {sid}")))
    }
}

fn truncate_display(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars || max_chars <= 3 {
        return s.to_string();
    }
    let prefix: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{prefix}…")
}

fn format_audit_detail_json(entry: &AuditEntry) -> String {
    let parsed_detail = entry.detail.as_deref().and_then(|raw| {
        let trimmed = raw.trim();
        if (trimmed.starts_with('{') && trimmed.ends_with('}'))
            || (trimmed.starts_with('[') && trimmed.ends_with(']'))
        {
            serde_json::from_str::<serde_json::Value>(trimmed).ok()
        } else {
            None
        }
    });
    let detail_value = parsed_detail.unwrap_or_else(|| match entry.detail.as_deref() {
        Some(s) => serde_json::Value::String(s.to_string()),
        None => serde_json::Value::Null,
    });
    let obj = serde_json::json!({
        "id": entry.id,
        "ts": entry.ts,
        "actor": entry.actor,
        "shell_id": entry.shell_id,
        "action": entry.action,
        "params_digest": entry.params_digest,
        "result_status": entry.result_status,
        "detail": detail_value,
    });
    serde_json::to_string_pretty(&obj)
        .unwrap_or_else(|_| serde_json::to_string_pretty(entry).unwrap_or_default())
}

fn table_header_label(ui: &mut Ui, palette: &Palette, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
            .color(palette.text_primary),
    );
}

fn inline_error_strip(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    label: &str,
    context: Option<&str>,
    error_text: &str,
    state: &mut DesktopAppState,
) {
    let resp = Frame::NONE
        .fill(palette.danger_soft)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border_strong))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin {
            left: 10,
            right: 8,
            top: 4,
            bottom: 4,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(label)
                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                        .color(palette.danger),
                );
                if let Some(ctx_text) = context {
                    ui.label(
                        RichText::new("·")
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    let max_ctx_w = (ui.available_width() - 88.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(max_ctx_w, metrics::CONTROL_H),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(ctx_text)
                                        .font(FontId::monospace(metrics::FONT_SM))
                                        .color(palette.text_muted),
                                )
                                .truncate(),
                            )
                            .on_hover_text(ctx_text);
                        },
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if secondary_button(ui, palette, "复制错误").clicked() {
                        copy_with_toast(state, error_text.to_string());
                    }
                });
            });
            ui.add_space(2.0);
            egui::ScrollArea::vertical()
                .id_salt(id_salt)
                .max_height(42.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(error_text)
                                .font(FontId::monospace(metrics::FONT_SM))
                                .color(palette.danger),
                        )
                        .wrap(),
                    );
                });
        });

    let rect = resp.response.rect;
    let bar = egui::Rect::from_min_max(
        rect.left_top(),
        egui::pos2(rect.left() + 3.0, rect.bottom()),
    );
    ui.painter().rect_filled(
        bar,
        CornerRadius::same(metrics::RADIUS_INSET),
        palette.danger,
    );
}

fn sort_audit_rows(rows: &mut [AuditEntry], col: AuditSortCol, asc: bool) {
    rows.sort_by(|a, b| {
        let ord: Ordering = match col {
            AuditSortCol::Id => a.id.cmp(&b.id),
            AuditSortCol::Time => a.ts.cmp(&b.ts),
            AuditSortCol::Actor => a.actor.cmp(&b.actor),
            AuditSortCol::Action => a.action.cmp(&b.action),
            AuditSortCol::Status => a.result_status.cmp(&b.result_status),
        };
        if asc {
            ord
        } else {
            ord.reverse()
        }
    });
}
