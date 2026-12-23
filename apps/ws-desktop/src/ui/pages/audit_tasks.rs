//! Global Audit Log table + Async Task Monitor + Chunked File Transfers monitor page.

use std::cmp::Ordering;

use egui::{Align, Layout, RichText, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::{AuditEntry, PendingResult, TaskPage, TaskState, TaskStatus};
use crate::ui::components::{
    error_banner, format_bytes, format_ts_datetime, ghost_button, paint_table_header_bg,
    secondary_button, status_badge, BadgeTone,
};
use crate::ui::pages::{
    bordered_table_frame, bottom_detail_bar, compact_toolbar, copy_with_toast, ctrl_f_pressed,
    desktop_tab_button, format_audit_ts, get_table_hovered_row, numbered_code_area,
    paint_table_cell_bg, responsive_bar, save_page_state, search_input_focusable,
    set_table_hovered_row, sort_header_button, take_page_state, task_progress_fraction,
    task_state_badge, truncated_cell, truncated_text, CodeAreaSpec, CodeLang,
};
use crate::ui::state::{DesktopAppState, UiEvent, WorkbenchTab};
use crate::ui::theme::Palette;

const STATE_KEY: &str = "page:audit_tasks";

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
    current_page_idx: usize,
    loaded_page: Option<TaskPage>,
    task_error: Option<String>,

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
        let running_cnt = state.running_task_count();
        let transfer_cnt = state.transfers.len();

        responsive_bar(
            ui,
            620.0,
            |ui| {
                if desktop_tab_button(
                    ui,
                    &palette,
                    &format!("操作审计 ({audit_cnt})"),
                    next_tab == AuditTasksTab::Audit,
                )
                .clicked()
                {
                    next_tab = AuditTasksTab::Audit;
                }
                if desktop_tab_button(
                    ui,
                    &palette,
                    &format!("异步任务 ({task_cnt} / 运行中 {running_cnt})"),
                    next_tab == AuditTasksTab::Tasks,
                )
                .clicked()
                {
                    next_tab = AuditTasksTab::Tasks;
                }
                if desktop_tab_button(
                    ui,
                    &palette,
                    &format!("文件传输 ({transfer_cnt})"),
                    next_tab == AuditTasksTab::Transfers,
                )
                .clicked()
                {
                    next_tab = AuditTasksTab::Transfers;
                }
            },
            |ui| {
                if secondary_button(ui, &palette, "刷新审计").clicked() {
                    req_audit = true;
                }
                if secondary_button(ui, &palette, "刷新任务").clicked() {
                    req_tasks = true;
                }
                if secondary_button(ui, &palette, "清理已结束").clicked() {
                    req_evict = true;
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

    ui.add_space(6.0);

    if let Some(err) = page.audit_error.clone() {
        if error_banner(ui, &palette, &err) {
            page.audit_error = None;
        }
        ui.add_space(4.0);
    }
    if let Some(err) = page.task_error.clone() {
        if error_banner(ui, &palette, &err) {
            page.task_error = None;
        }
        ui.add_space(4.0);
    }

    match page.active_tab {
        AuditTasksTab::Audit => render_audit_tab(ui, &palette, state, &mut page),
        AuditTasksTab::Tasks => render_tasks_tab(ui, &palette, state, &mut page),
        AuditTasksTab::Transfers => render_transfers_tab(ui, &palette, state, &mut page),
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
                page.current_page_idx = tp.page;
                page.loaded_page = Some(tp);
                page.task_error = None;
            }
            Err(e) => {
                page.task_error = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_cancel_task) {
        match res {
            Ok(()) => {
                state.toast_info("已请求取消任务");
                state.emit_event(UiEvent::RefreshTasks);
            }
            Err(e) => {
                page.task_error = Some(e.to_string());
            }
        }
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
        match res {
            Ok(()) => {
                state.toast_info("已取消文件传输");
                state.emit_event(UiEvent::RefreshTasks);
            }
            Err(e) => {
                page.task_error = Some(e.to_string());
            }
        }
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
            let ok_q = q.is_empty()
                || r.actor.to_ascii_lowercase().contains(&q)
                || r.action.to_ascii_lowercase().contains(&q)
                || r.shell_id
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&q)
                || r.detail
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&q);
            ok_status && ok_shell && ok_q
        })
        .cloned()
        .collect();

    sort_audit_rows(&mut filtered, page.audit_sort_col, page.audit_sort_asc);

    // Ensure displayed detail row stays visually highlighted in the table
    if page.selected_audit_id.is_none()
        || !filtered
            .iter()
            .any(|e| Some(e.id) == page.selected_audit_id)
    {
        page.selected_audit_id = filtered.first().map(|e| e.id);
    }

    let ok_count = filtered.iter().filter(|r| r.result_status == "ok").count();
    let err_count = filtered.len().saturating_sub(ok_count);
    let focus_search = ctrl_f_pressed(ui);

    responsive_bar(
        ui,
        820.0,
        |ui| {
            search_input_focusable(
                ui,
                &mut page.audit_search,
                268.0,
                "搜索操作人 / 动作 / 目标 / 详情",
                focus_search,
            );

            egui::ComboBox::from_id_salt("audit_status_filter")
                .selected_text(match page.audit_status_filter.as_str() {
                    "ok" => "成功",
                    "error" => "失败",
                    _ => "全部状态",
                })
                .width(92.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut page.audit_status_filter, String::new(), "全部状态");
                    ui.selectable_value(&mut page.audit_status_filter, "ok".to_string(), "成功");
                    ui.selectable_value(&mut page.audit_status_filter, "error".to_string(), "失败");
                });

            egui::ComboBox::from_id_salt("audit_shell_filter")
                .selected_text(if page.audit_shell_filter.is_empty() {
                    "全部目标".to_string()
                } else {
                    state
                        .find_shell(&page.audit_shell_filter)
                        .map(|s| {
                            if s.remark.trim().is_empty() {
                                s.url.clone()
                            } else {
                                s.remark.clone()
                            }
                        })
                        .unwrap_or_else(|| page.audit_shell_filter.clone())
                })
                .width(136.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut page.audit_shell_filter, String::new(), "全部目标");
                    for sh in &state.shells {
                        let lbl = if sh.remark.trim().is_empty() {
                            sh.url.clone()
                        } else {
                            sh.remark.clone()
                        };
                        ui.selectable_value(&mut page.audit_shell_filter, sh.id.clone(), lbl);
                    }
                });

            ui.label(RichText::new("条数:").size(12.0).color(palette.text_muted));
            let prev_limit = page.audit_limit;
            ui.add(
                egui::DragValue::new(&mut page.audit_limit)
                    .range(10..=1000)
                    .speed(10),
            );
            if page.audit_limit != prev_limit && page.pending_audit.is_none() {
                page.pending_audit = Some(state.backend.list_audit(page.audit_limit));
            }
        },
        |ui| {
            if err_count > 0 {
                ui.label(
                    RichText::new(format!("失败 {err_count}"))
                        .size(12.0)
                        .color(palette.danger),
                );
                ui.label(RichText::new("·").size(12.0).color(palette.text_muted));
            }
            ui.label(
                RichText::new(format!("成功 {ok_count}"))
                    .size(12.0)
                    .color(palette.success),
            );
            ui.label(RichText::new("·").size(12.0).color(palette.text_muted));
            ui.label(
                RichText::new(format!("共 {} 条", filtered.len()))
                    .size(12.0)
                    .color(palette.text_muted),
            );
        },
    );

    ui.add_space(6.0);

    let avail_h = ui.available_height().max(260.0);
    let detail_reserve = if filtered.is_empty() { 4.0 } else { 102.0 };
    let table_h = (avail_h - detail_reserve).max(150.0);
    let prev_hover = get_table_hovered_row(ui, "global_audit_table");
    let mut next_hover: Option<usize> = None;

    bordered_table_frame(palette).show(ui, |ui| {
        ui.set_min_height(table_h);
        ui.set_min_width(ui.available_width());

        let scroll_max = (table_h - 34.0).max(90.0);
        TableBuilder::new(ui)
            .id_salt("global_audit_table")
            .striped(false)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .max_scroll_height(scroll_max)
            .column(Column::initial(54.0).at_least(42.0))
            .column(Column::initial(155.0).at_least(140.0))
            .column(Column::initial(84.0).at_least(64.0))
            .column(Column::initial(158.0).at_least(110.0))
            .column(Column::initial(132.0).at_least(90.0))
            .column(Column::initial(74.0).at_least(60.0))
            .column(Column::remainder().at_least(160.0))
            .header(30.0, |mut header| {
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
                            ui.strong(title);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(28.0, filtered.len(), |mut row| {
                    let row_idx = row.index();
                    let entry = &filtered[row_idx];
                    let is_sel = page.selected_audit_id == Some(entry.id);
                    let is_hov = prev_hover == Some(row_idx);
                    row.set_selected(false);

                    let mut select_row = false;

                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, true, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("audit_c0", entry.id)),
                            egui::Sense::click(),
                        );
                        ui.add_space(4.0);
                        truncated_text(ui, palette, &entry.id.to_string(), true, is_sel);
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
                            ui.id().with(("audit_c1", entry.id)),
                            egui::Sense::click(),
                        );
                        let ts_str = format_audit_ts(&entry.ts);
                        truncated_text(ui, palette, &ts_str, true, is_sel);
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
                            ui.id().with(("audit_c2", entry.id)),
                            egui::Sense::click(),
                        );
                        truncated_text(ui, palette, &entry.actor, false, is_sel);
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
                            ui.id().with(("audit_c3", entry.id)),
                            egui::Sense::click(),
                        );
                        truncated_text(ui, palette, &entry.action, true, is_sel)
                            .on_hover_text(&entry.action);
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
                            ui.id().with(("audit_c4", entry.id)),
                            egui::Sense::click(),
                        );
                        let sid = entry.shell_id.as_deref().unwrap_or("-");
                        let lbl = truncated_text(ui, palette, sid, true, is_sel);
                        if sid != "-" {
                            lbl.on_hover_text(sid);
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
                            ui.id().with(("audit_c5", entry.id)),
                            egui::Sense::click(),
                        );
                        let is_ok = entry.result_status == "ok";
                        let color = if is_ok {
                            palette.success
                        } else {
                            palette.danger
                        };
                        let lbl = if is_ok { "成功" } else { "失败" };
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 3.2, color);
                        ui.label(RichText::new(lbl).size(12.0).color(color));
                        if bg.hovered() {
                            next_hover = Some(row_idx);
                        }
                        if bg.clicked() {
                            select_row = true;
                        }
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, false, true);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("audit_c6", entry.id)),
                            egui::Sense::click(),
                        );
                        let detail = entry.detail.as_deref().unwrap_or("-");
                        let lbl = truncated_text(ui, palette, detail, true, is_sel);
                        if detail != "-" {
                            lbl.on_hover_text(detail);
                        }
                        if bg.hovered() {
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
    });

    set_table_hovered_row(ui, "global_audit_table", next_hover);

    if filtered.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("暂无匹配的审计记录，可调整筛选条件或点击右上「刷新」。")
                .size(12.0)
                .color(palette.text_muted),
        );
    }

    ui.add_space(6.0);

    if let Some(entry) = filtered
        .iter()
        .find(|e| Some(e.id) == page.selected_audit_id)
        .or_else(|| filtered.first())
    {
        bottom_detail_bar(ui, palette, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("记录 #{} · {}", entry.id, entry.action))
                        .size(13.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(ref sid) = entry.shell_id {
                        if state.find_shell(sid).is_some()
                            && secondary_button(ui, palette, "打开目标工作台").clicked()
                        {
                            state.emit_event(UiEvent::OpenWorkbench {
                                shell_id: sid.clone(),
                                tab: Some(WorkbenchTab::Audit),
                            });
                        }
                    }
                    if secondary_button(ui, palette, "复制 JSON").clicked() {
                        let json_str = serde_json::to_string_pretty(entry).unwrap_or_default();
                        copy_with_toast(state, json_str);
                    }
                });
            });
            ui.add_space(3.0);
            let status_cn = if entry.result_status == "ok" {
                "成功"
            } else {
                "失败"
            };
            egui::ScrollArea::vertical()
                .id_salt("audit_detail_scroll")
                .max_height(46.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "时间: {}  |  操作人: {}  |  状态: {}  |  目标: {}  |  参数摘要: {}  |  详情: {}",
                            format_audit_ts(&entry.ts),
                            entry.actor,
                            status_cn,
                            entry.shell_id.as_deref().unwrap_or("-"),
                            entry.params_digest.as_deref().unwrap_or("-"),
                            entry.detail.as_deref().unwrap_or("-")
                        ))
                        .size(12.0)
                        .color(palette.text_primary),
                    );
                });
        });
    }
}

fn render_tasks_tab(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
) {
    let focus_search = ctrl_f_pressed(ui);
    ui.horizontal_wrapped(|ui| {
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
                ui.selectable_value(&mut page.task_state_filter, "running".to_string(), "运行中");
                ui.selectable_value(&mut page.task_state_filter, "done".to_string(), "已完成");
                ui.selectable_value(
                    &mut page.task_state_filter,
                    "failed".to_string(),
                    "失败/取消",
                );
            });
    });

    ui.add_space(6.0);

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
                || t.message.to_ascii_lowercase().contains(&q);
            ok_state && ok_q
        })
        .cloned()
        .collect();

    let avail_h = ui.available_height().max(260.0);
    let has_preview = page.loaded_page.is_some();
    let table_h = if has_preview {
        (avail_h * 0.45).clamp(160.0, 280.0)
    } else {
        (avail_h - 8.0).max(180.0)
    };
    let prev_hover = get_table_hovered_row(ui, "global_tasks_table");
    let mut next_hover: Option<usize> = None;

    let mut inspect_req: Option<(String, usize)> = None;
    let mut cancel_req: Option<String> = None;

    bordered_table_frame(palette).show(ui, |ui| {
        ui.set_min_height(table_h);
        ui.set_min_width(ui.available_width());
        let scroll_max = (table_h - 34.0).max(90.0);
        TableBuilder::new(ui)
            .id_salt("global_tasks_table")
            .striped(false)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .max_scroll_height(scroll_max)
            .column(Column::initial(145.0).at_least(100.0))
            .column(Column::initial(125.0).at_least(85.0))
            .column(Column::initial(80.0).at_least(68.0))
            .column(Column::initial(120.0).at_least(95.0))
            .column(Column::initial(58.0).at_least(48.0))
            .column(Column::remainder().at_least(140.0))
            .column(Column::initial(118.0).at_least(102.0))
            .header(30.0, |mut header| {
                for h in ["任务 ID", "类型", "状态", "进度", "页数", "消息", "操作"] {
                    header.col(|ui| {
                        paint_table_header_bg(ui, palette);
                        ui.add_space(4.0);
                        ui.strong(h);
                    });
                }
            })
            .body(|body| {
                body.rows(28.0, tasks.len(), |mut row| {
                    let row_idx = row.index();
                    let t = &tasks[row_idx];
                    let is_sel = page.selected_task_id.as_deref() == Some(t.id.as_str());
                    let is_hov = prev_hover == Some(row_idx);
                    row.set_selected(false);
                    let mut row_clicked = false;

                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, is_sel, is_hov, true, false);
                        let bg = ui.interact(
                            ui.max_rect(),
                            ui.id().with(("task_c0", &t.id)),
                            egui::Sense::click(),
                        );
                        ui.add_space(4.0);
                        truncated_text(ui, palette, &t.id, true, is_sel);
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
                            ui.id().with(("task_c1", &t.id)),
                            egui::Sense::click(),
                        );
                        truncated_text(ui, palette, &t.kind, false, is_sel);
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
                        } else {
                            truncated_text(ui, palette, &t.progress_done.to_string(), true, is_sel);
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
                        truncated_text(ui, palette, &t.pages.to_string(), true, is_sel);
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
                            ui.id().with(("task_c5", &t.id)),
                            egui::Sense::click(),
                        );
                        let msg = t.error.as_deref().unwrap_or(t.message.as_str());
                        truncated_text(ui, palette, msg, false, is_sel);
                        if bg.hovered() {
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
                            }
                            if matches!(t.state, TaskState::Queued | TaskState::Running)
                                && ghost_button(ui, palette, "取消", false).clicked()
                            {
                                cancel_req = Some(t.id.clone());
                            }
                        });
                    });

                    if row_clicked {
                        inspect_req = Some((t.id.clone(), 0));
                    }
                });
            });
    });

    set_table_hovered_row(ui, "global_tasks_table", next_hover);

    if tasks.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("当前没有后台异步任务。")
                .size(12.0)
                .color(palette.text_muted),
        );
    }

    if let Some((tid, pg)) = inspect_req {
        page.selected_task_id = Some(tid.clone());
        page.current_page_idx = pg;
        page.pending_task_page = Some(state.backend.get_task_page(tid, pg));
    }
    if let Some(tid) = cancel_req {
        page.pending_cancel_task = Some(state.backend.cancel_task(tid));
    }

    ui.add_space(6.0);

    if let Some(ref tp) = page.loaded_page.clone() {
        let mut content = tp.content.clone();
        let out_h = (ui.available_height() - 48.0).clamp(140.0, 280.0);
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
                    .add_enabled(tp.page + 1 < tp.pages, egui::Button::new("下一页").small())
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
    }
}

fn render_transfers_tab(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
) {
    let transfers = state.transfers.clone();
    let avail_h = ui.available_height().max(220.0);
    bordered_table_frame(palette).show(ui, |ui| {
        ui.set_min_height(avail_h - 4.0);
        ui.set_min_width(ui.available_width());
        let mut cancel_tr: Option<String> = None;
        let max_scroll = (avail_h - 36.0).max(160.0);
        TableBuilder::new(ui)
            .id_salt("global_transfers_table")
            .striped(false)
            .resizable(true)
            .cell_layout(Layout::left_to_right(Align::Center))
            .max_scroll_height(max_scroll)
            .column(Column::initial(64.0).at_least(54.0))
            .column(Column::initial(110.0).at_least(80.0))
            .column(Column::remainder().at_least(180.0))
            .column(Column::initial(78.0).at_least(68.0))
            .column(Column::initial(110.0).at_least(90.0))
            .column(Column::initial(135.0).at_least(110.0))
            .column(Column::initial(145.0).at_least(120.0))
            .column(Column::initial(64.0).at_least(54.0))
            .header(30.0, |mut header| {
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
                        ui.strong(h);
                    });
                }
            })
            .body(|body| {
                body.rows(28.0, transfers.len(), |mut row| {
                    let row_idx = row.index();
                    let tr = &transfers[row_idx];
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, false, false, true, false);
                        ui.add_space(4.0);
                        let dir_lower = tr.direction.to_ascii_lowercase();
                        let dir_cn = match dir_lower.as_str() {
                            "upload" => "上传",
                            "download" => "下载",
                            other => other,
                        };
                        status_badge(ui, palette, dir_cn, BadgeTone::Info);
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, false, false, false, false);
                        truncated_cell(ui, palette, &tr.shell_id, true, false);
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, false, false, false, false);
                        truncated_cell(ui, palette, &tr.remote_path, true, false)
                            .on_hover_text(&tr.remote_path);
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, false, false, false, false);
                        let st_lower = tr.status.to_ascii_lowercase();
                        let (st_cn, tone) = match st_lower.as_str() {
                            "done" | "completed" => ("已完成", BadgeTone::Success),
                            "running" => ("运行中", BadgeTone::Info),
                            "queued" => ("排队中", BadgeTone::Warning),
                            "failed" => ("失败", BadgeTone::Danger),
                            "cancelled" => ("已取消", BadgeTone::Warning),
                            _ => (tr.status.as_str(), BadgeTone::Neutral),
                        };
                        status_badge(ui, palette, st_cn, tone);
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, false, false, false, false);
                        let frac = if tr.bytes_total > 0 {
                            (tr.bytes_done as f32 / tr.bytes_total as f32).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_height(14.0)
                                .show_percentage(),
                        );
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, false, false, false, false);
                        let txt = format!(
                            "{} / {}",
                            format_bytes(tr.bytes_done),
                            format_bytes(tr.bytes_total)
                        );
                        truncated_cell(ui, palette, &txt, true, false);
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, false, false, false, false);
                        truncated_cell(
                            ui,
                            palette,
                            &format_ts_datetime(tr.updated_at_ms),
                            true,
                            false,
                        );
                    });
                    row.col(|ui| {
                        paint_table_cell_bg(ui, palette, row_idx, false, false, false, true);
                        if (tr.status == "running" || tr.status == "queued")
                            && ghost_button(ui, palette, "取消", false).clicked()
                        {
                            cancel_tr = Some(tr.id.clone());
                        }
                    });
                });
            });

        if let Some(tid) = cancel_tr {
            page.pending_cancel_transfer = Some(state.backend.cancel_transfer(tid));
        }
    });
    if transfers.is_empty() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("当前无文件分块传输任务。")
                .size(12.0)
                .color(palette.text_muted),
        );
    }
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
