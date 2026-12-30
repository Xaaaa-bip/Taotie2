//! Global audit log, async tasks, and file transfers page (cpui port of the
//! egui page, layout preserved): three tabs with live counts, multi-dimension
//! filters, sortable audit table with a JSON detail inspector, task output
//! paging, and transfer cancel/error details.

use std::cmp::Ordering;
use std::collections::HashSet;

use cpui::{Sort, SortDirection, TableColumn, Ui};

use crate::backend::{
    AuditEntry, BackendHandle, FileTransferRecord, PendingResult, PublicShellProfile, TaskPage,
    TaskState, TaskStatus,
};
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::{DesktopAppState, UiEvent, WorkbenchTab};
use crate::ui::next::theme::{metrics, Palette};

const STATE_KEY: &str = "audit_tasks_page_state";
const AUDIT_LIMIT_OPTIONS: [usize; 4] = [100, 200, 500, 1000];
/// Fixed top-pane heights (cpui exposes no available-height query).
const AUDIT_TABLE_H: f32 = 330.0;
const TASKS_TABLE_H: f32 = 290.0;
const TRANSFERS_TABLE_H: f32 = 330.0;
const TASK_OUTPUT_H: f32 = 190.0;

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

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let mut page = take_page_state(state);
    if page.audit_limit == 0 {
        page.audit_limit = 200;
    }

    if !page.initialized {
        page.initialized = true;
        page.pending_audit = Some(backend.list_audit(page.audit_limit));
        state.emit_event(UiEvent::RefreshTasks);
    }

    poll_pending(state, &mut page);

    let audit_cnt = page.audit_rows.len();
    let task_cnt = state.tasks.len();
    let transfer_cnt = state.transfers.len();
    let audit_busy = page.pending_audit.is_some();
    let evict_busy = page.pending_evict_tasks.is_some();

    // Toolbar: three tabs with live counts + per-tab actions.
    let mut req_audit = false;
    let mut req_tasks = false;
    let mut req_evict = false;

    components::toolbar_strip(ui, &palette, |ui| {
        ui.row().fill().items_center().px(14).gap(6).children(|ui| {
            let tabs = [
                (AuditTasksTab::Audit, format!("操作审计 ({audit_cnt})")),
                (AuditTasksTab::Tasks, format!("异步任务 ({task_cnt})")),
                (AuditTasksTab::Transfers, format!("文件传输 ({transfer_cnt})")),
            ];
            for (tab, label) in tabs {
                let active = page.active_tab == tab;
                let btn = ui.button(label);
                let btn = if active { btn.primary() } else { btn.ghost() };
                if btn.small().clicked() {
                    page.active_tab = tab;
                }
            }
            components::vline(ui);

            match page.active_tab {
                AuditTasksTab::Audit => {
                    if ui.button("刷新审计")
                        .outline()
                        .small()
                        .disabled(audit_busy)
                        .clicked()
                    {
                        req_audit = true;
                    }
                    if audit_busy {
                        ui.spinner();
                    }
                }
                AuditTasksTab::Tasks => {
                    if ui.button("刷新任务").outline().small().clicked() {
                        req_tasks = true;
                    }
                    if ui.button("清理已结束")
                        .outline()
                        .small()
                        .disabled(evict_busy)
                        .clicked()
                    {
                        req_evict = true;
                    }
                    if evict_busy {
                        ui.spinner();
                    }
                }
                AuditTasksTab::Transfers => {
                    if ui.button("刷新传输").outline().small().clicked() {
                        req_tasks = true;
                    }
                }
            }
        });
    });

    if req_audit && page.pending_audit.is_none() {
        page.pending_audit = Some(backend.list_audit(page.audit_limit));
    }
    if req_tasks {
        state.emit_event(UiEvent::RefreshTasks);
    }
    if req_evict && page.pending_evict_tasks.is_none() {
        page.pending_evict_tasks = Some(backend.evict_tasks());
    }

    // Error banners (audit + task errors share one strip row each).
    for err in [page.audit_error.clone(), page.task_error.clone()] {
        if let Some(err) = err {
            ui.row().w_fill().items_center().px(12).gap(8).children(|ui| {
                ui.text(err.as_str()).text_sm().text_color(palette.danger);
                ui.spacer();
                if ui.button("关闭").outline().small().clicked() {
                    if page.audit_error.is_some() {
                        page.audit_error = None;
                    } else {
                        page.task_error = None;
                    }
                }
            });
            break;
        }
    }

    match page.active_tab {
        AuditTasksTab::Audit => render_audit_tab(ui, &palette, state, &mut page),
        AuditTasksTab::Tasks | AuditTasksTab::Transfers => {
            ui.column().fill().px(12).py(10).children(|ui| {
                if let Some(err) = page.audit_error.clone() {
                    ui.text(err.as_str()).text_sm().text_color(palette.danger);
                }
                if let Some(err) = page.task_error.clone() {
                    ui.text(err.as_str()).text_sm().text_color(palette.danger);
                }
                match page.active_tab {
                    AuditTasksTab::Tasks => render_tasks_tab(ui, &palette, state, &mut page),
                    AuditTasksTab::Transfers => {
                        render_transfers_tab(ui, &palette, state, &mut page);
                    }
                    AuditTasksTab::Audit => unreachable!(),
                }
            });
        }
    }

    save_page_state(state, page);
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

// ---------------------------------------------------------------------------
// Audit tab
// ---------------------------------------------------------------------------

fn render_audit_tab(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
) {
    let backend = state.backend.clone();
    let shells: Vec<PublicShellProfile> = state.shells.clone();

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
                let (target_disp, _) = resolve_shell_display(&shells, r.shell_id.as_deref());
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
        || !filtered.iter().any(|e| Some(e.id) == page.selected_audit_id)
    {
        page.selected_audit_id = filtered.first().map(|e| e.id);
    }

    let ok_count = filtered.iter().filter(|r| r.result_status == "ok").count();
    let err_count = filtered.len().saturating_sub(ok_count);
    let has_audit_filter = !page.audit_search.is_empty()
        || !page.audit_status_filter.is_empty()
        || !page.audit_shell_filter.is_empty();

    // Filter bar: search + status/target/limit comboboxes + reset, counts right.
    let prev_limit = page.audit_limit;
    let status_opts: Vec<(String, String)> = vec![
        (String::new(), "全部状态".into()),
        ("ok".into(), "成功".into()),
        ("error".into(), "失败".into()),
    ];
    let mut shell_opts: Vec<(String, String)> = vec![(String::new(), "全部目标".into())];
    for sh in &shells {
        let (lbl, _) = resolve_shell_display(&shells, Some(&sh.id));
        shell_opts.push((sh.id.clone(), lbl));
    }
    let limit_opts: Vec<(usize, String)> = AUDIT_LIMIT_OPTIONS
        .iter()
        .map(|&n| (n, format!("{n} 条")))
        .collect();

    components::toolbar_strip(ui, palette, |ui| {
        ui.row().fill().items_center().px(12).gap(6).children(|ui| {
            ui.text_input(&mut page.audit_search)
                .w(252.0)
                .placeholder("搜索操作人 / 动作 / 目标 / 详情");

            ui.combobox(&mut page.audit_status_filter, &status_opts).w(88.0);
            ui.combobox(&mut page.audit_shell_filter, &shell_opts).w(136.0);

            ui.text("条数:").text_sm().muted();
            ui.combobox(&mut page.audit_limit, &limit_opts).w(76.0);

            if has_audit_filter {
                if ui.button("重置").ghost().small().clicked() {
                    page.audit_search.clear();
                    page.audit_status_filter.clear();
                    page.audit_shell_filter.clear();
                }
            }

            ui.spacer();
            if err_count > 0 {
                ui.text(format!("失败 {err_count}"))
                    .text_sm()
                    .text_color(palette.danger);
                ui.text("·").text_sm().muted();
            }
            ui.text(format!("成功 {ok_count}"))
                .text_sm()
                .text_color(palette.success);
            ui.text("·").text_sm().muted();
            ui.text(format!("共 {} 条", filtered.len()))
                .text_sm()
                .muted();
        });
    });

    if page.audit_limit != prev_limit {
        page.pending_audit = Some(backend.list_audit(page.audit_limit));
    }

    // Body: fixed-height table on top, JSON detail inspector below.
    ui.column().fill().children(|ui| {
        ui.column()
            .w_fill()
            .h(AUDIT_TABLE_H)
            .children(|ui| render_audit_table(ui, palette, &filtered, &shells, page));
        components::hline(ui, palette);
        ui.column()
            .w_fill()
            .fill()
            .children(|ui| render_audit_detail(ui, palette, state, page, &filtered));
    });
}

fn render_audit_table(
    ui: &mut Ui<'_>,
    palette: &Palette,
    filtered: &[AuditEntry],
    shells: &[PublicShellProfile],
    page: &mut AuditTasksPageState,
) {
    if filtered.is_empty() {
        ui.column().fill().p(12).children(|ui| {
            ui.text("暂无匹配的审计记录，可调整筛选条件或点击右上「刷新审计」。")
                .text_sm()
                .muted();
        });
        return;
    }

    let columns = [
        TableColumn::new("ID").w(54.0).sortable(),
        TableColumn::new("时间").w(155.0).sortable(),
        TableColumn::new("操作人").w(84.0).sortable(),
        TableColumn::new("动作").w(158.0).sortable(),
        TableColumn::new("目标").w(158.0),
        TableColumn::new("状态").w(74.0).sortable(),
        TableColumn::new("详情").w_fill(),
    ];

    let sort_index = audit_sort_index(page.audit_sort_col);
    let mut sort: Option<Sort> = Some(if page.audit_sort_asc {
        Sort::ascending(sort_index)
    } else {
        Sort::descending(sort_index)
    });
    let mut selected_row: Option<usize> = filtered
        .iter()
        .position(|e| Some(e.id) == page.selected_audit_id);
    let selected_before = selected_row;

    let color_success = palette.success;
    let color_danger = palette.danger;

    let table = ui
        .table(&columns, filtered.len())
        .row_height(metrics::TABLE_ROW_H)
        .h_fill()
        .selected(&mut selected_row)
        .sort(&mut sort)
        .show(|row, i| {
            let e = &filtered[i];
            row.text(e.id.to_string()).mono().text_sm().truncate();

            row.text(format_audit_ts(&e.ts))
                .mono()
                .text_sm()
                .muted()
                .truncate();

            row.text(e.actor.as_str()).text_sm().truncate();

            row.text(e.action.as_str())
                .mono()
                .text_sm()
                .muted()
                .truncate();

            let (target_disp, target_tip) = resolve_shell_display(shells, e.shell_id.as_deref());
            row.text(target_disp.as_str()).text_sm().truncate();

            let is_ok = e.result_status == "ok";
            let (status_lbl, status_color) = if is_ok {
                ("成功", color_success)
            } else {
                ("失败", color_danger)
            };
            row.cell(|ui| {
                ui.row().gap(5).items_center().children(|ui| {
                    ui.row().size(6.0, 6.0).rounded_full().bg(status_color);
                    ui.text(status_lbl).text_sm().text_color(status_color);
                });
            });

            let detail = e.detail.as_deref().unwrap_or("-");
            row.text(detail).text_sm().muted().truncate();

            let tip = match (target_tip.as_deref(), e.detail.as_deref()) {
                (Some(t), Some(d)) => format!("{}\n{}", t, d),
                (Some(t), None) => t.to_string(),
                (None, Some(d)) => d.to_string(),
                (None, None) => String::new(),
            };
            if !tip.is_empty() {
                row.tooltip(tip);
            }
        });

    if table.sort_changed() {
        if let Some(s) = sort {
            if let Some(col) = audit_sort_col_for(s.column) {
                page.audit_sort_col = col;
                page.audit_sort_asc = s.direction == SortDirection::Ascending;
            }
        }
    }
    if selected_row != selected_before {
        if let Some(i) = selected_row {
            page.selected_audit_id = Some(filtered[i].id);
        }
    }
}

fn render_audit_detail(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
    filtered: &[AuditEntry],
) {
    let Some(entry) = filtered
        .iter()
        .find(|e| Some(e.id) == page.selected_audit_id)
        .or_else(|| filtered.first())
        .cloned()
    else {
        return;
    };

    let (target_disp, target_tip) =
        resolve_shell_display(&state.shells, entry.shell_id.as_deref());
    let json_pretty = format_audit_detail_json(&entry);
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
        .is_some_and(|sid| state.find_shell(sid).is_some());
    let digest_opt = entry
        .params_digest
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut do_copy = false;
    let mut do_open = false;

    ui.column().fill().children(|ui| {
        // Inspector header: record id, action, status, time, actor, target.
        ui.row()
            .fill()
            .items_center()
            .gap(6)
            .px(12)
            .py(4)
            .children(|ui| {
                ui.text(format!("记录 #{}", entry.id))
                    .text_sm()
                    .font_semibold();
                ui.text("·").text_sm().muted();
                ui.text(entry.action.as_str())
                    .mono()
                    .text_sm()
                    .text_color(palette.accent_text);
                ui.text("·").text_sm().muted();
                ui.row().size(6.0, 6.0).rounded_full().bg(status_color);
                ui.text(status_cn).text_sm().text_color(status_color);
                ui.text("·").text_sm().muted();
                ui.text(format_audit_ts(&entry.ts))
                    .mono()
                    .text_sm()
                    .muted();
                ui.text(format!("· 操作人 {}", entry.actor))
                    .text_sm()
                    .muted();
                if entry.shell_id.is_some() {
                    ui.text(format!("· 目标 {target_disp}"))
                        .text_sm()
                        .muted()
                        .truncate()
                        .when_some(target_tip.clone(), |el, tip| el.tooltip(tip));
                }
                ui.spacer();
                if ui.button("复制 JSON").outline().small().clicked() {
                    do_copy = true;
                }
                if has_open_target
                    && ui.button("打开目标工作台").outline().small().clicked()
                {
                    do_open = true;
                }
            });

        // Optional params digest strip.
        if let Some(digest) = digest_opt {
            ui.row()
                .fill()
                .items_center()
                .gap(6)
                .px(12)
                .children(|ui| {
                    ui.text("摘要").text_sm().font_semibold().muted();
                    ui.text(digest)
                        .mono()
                        .text_sm()
                        .muted()
                        .truncate()
                        .w_fill();
                });
        }

        components::hline(ui, palette);
        ui.column().h(4).w_fill();

        code_block(ui, palette, &json_pretty);
    });

    if do_copy {
        state.emit_event(UiEvent::CopyText(json_pretty));
    }
    if do_open {
        if let Some(sid) = entry.shell_id.clone() {
            state.emit_event(UiEvent::OpenWorkbench {
                shell_id: sid,
                tab: Some(WorkbenchTab::Audit),
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Tasks tab
// ---------------------------------------------------------------------------

fn render_tasks_tab(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
) {
    let backend = state.backend.clone();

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

    let state_opts: Vec<(String, String)> = vec![
        (String::new(), "全部状态".into()),
        ("running".into(), "运行中".into()),
        ("done".into(), "已完成".into()),
        ("failed".into(), "失败/取消".into()),
    ];

    // Filter bar: search + state filter + reset, counts right.
    components::toolbar_strip(ui, palette, |ui| {
        ui.row().fill().items_center().px(12).gap(6).children(|ui| {
            ui.text_input(&mut page.task_search)
                .w(248.0)
                .placeholder("搜索任务 ID / 类型 / 消息");
            ui.combobox(&mut page.task_state_filter, &state_opts).w(105.0);
            if has_task_filter {
                if ui.button("重置").ghost().small().clicked() {
                    page.task_search.clear();
                    page.task_state_filter.clear();
                }
            }
            ui.spacer();
            if running_cnt > 0 {
                ui.text(format!("运行中 {running_cnt}"))
                    .text_sm()
                    .text_color(palette.accent_text);
                ui.text("·").text_sm().muted();
            }
            if failed_cnt > 0 {
                ui.text(format!("失败/取消 {failed_cnt}"))
                    .text_sm()
                    .text_color(palette.danger);
                ui.text("·").text_sm().muted();
            }
            ui.text(format!("已完成 {done_cnt}"))
                .text_sm()
                .text_color(palette.success);
            ui.text("·").text_sm().muted();
            let total_lbl = if shown_cnt == total_cnt {
                format!("共 {total_cnt} 条")
            } else {
                format!("显示 {shown_cnt} / {total_cnt}")
            };
            ui.text(total_lbl).text_sm().muted();
        });
    });

    ui.column().h(6).w_fill();

    let selected_task: Option<TaskStatus> = page
        .selected_task_id
        .as_deref()
        .and_then(|id| state.tasks.iter().find(|t| t.id == id))
        .cloned();

    let cancel_busy = page.pending_cancel_task.is_some();
    let cancelling: HashSet<String> = page.cancelling_task_ids.clone();

    let columns = [
        TableColumn::new("任务 ID").w(145.0),
        TableColumn::new("类型").w(125.0),
        TableColumn::new("状态").w(80.0),
        TableColumn::new("进度").w(126.0),
        TableColumn::new("页数").w(58.0),
        TableColumn::new("消息").w_fill(),
        TableColumn::new("操作").w(126.0),
    ];

    let mut selected_row: Option<usize> = page
        .selected_task_id
        .as_deref()
        .and_then(|id| tasks.iter().position(|t| t.id == id));
    let selected_before = selected_row;

    let mut inspect_req: Option<(String, bool)> = None;
    let mut cancel_req: Option<String> = None;

    let table = ui
        .table(&columns, tasks.len())
        .row_height(metrics::TABLE_ROW_H)
        .h(TASKS_TABLE_H)
        .selected(&mut selected_row)
        .show(|row, i| {
            let t = &tasks[i];

            row.text(t.id.as_str()).mono().text_sm().truncate();
            row.text(t.kind.as_str()).text_sm().truncate();

            row.cell(|ui| {
                components::status_badge(ui, task_state_label(t.state), task_state_tone(t.state));
            });

            if let Some(frac) = task_progress_fraction(t) {
                row.cell(|ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.progress(frac as f64).w(60.0);
                    });
                });
            } else if matches!(t.state, TaskState::Queued | TaskState::Running) {
                let txt = if t.progress_done > 0 {
                    format!("已处理 {}", t.progress_done)
                } else {
                    "执行中...".to_string()
                };
                row.cell(|ui| {
                    ui.row().gap(4).items_center().children(|ui| {
                        ui.spinner();
                        ui.text(txt).text_sm().muted();
                    });
                });
            } else {
                let txt = if t.progress_done > 0 {
                    format!("已处理 {}", t.progress_done)
                } else {
                    "-".to_string()
                };
                row.text(txt).text_sm().muted();
            }

            row.text(t.pages.to_string()).text_sm().muted().truncate();

            let msg = t.error.as_deref().unwrap_or(t.message.as_str());
            let msg_is_err = t.error.is_some();
            row.cell(move |ui| {
                let color = if msg_is_err {
                    Some(palette.danger)
                } else {
                    None
                };
                match color {
                    Some(c) => {
                        ui.text(msg)
                            .text_sm()
                            .text_color(c)
                            .truncate();
                    }
                    None => {
                        ui.text(msg).text_sm().muted().truncate();
                    }
                }
            });
            if !msg.trim().is_empty() {
                row.tooltip(msg);
            }

            row.cell(|ui| {
                ui.row().gap(4).items_center().children(|ui| {
                    if ui.button("查看").ghost().small().clicked() {
                        inspect_req = Some((t.id.clone(), true));
                    }
                    if matches!(t.state, TaskState::Queued | TaskState::Running) {
                        if cancelling.contains(&t.id) {
                            ui.button("取消中...").outline().small().disabled(true);
                        } else if !cancel_busy
                            && ui.button("取消").outline().small().clicked()
                        {
                            cancel_req = Some(t.id.clone());
                        }
                    }
                });
            });
        });

    if let Some(i) = table.activated() {
        inspect_req = Some((tasks[i].id.clone(), true));
    }
    if selected_row != selected_before {
        if let Some(i) = selected_row {
            if inspect_req.is_none() {
                inspect_req = Some((tasks[i].id.clone(), false));
            }
        }
    }

    if let Some((tid, force_expand)) = inspect_req {
        let is_new_task = page.selected_task_id.as_deref() != Some(tid.as_str());
        page.selected_task_id = Some(tid.clone());
        if is_new_task || force_expand {
            page.task_output_collapsed = false;
        }
        if is_new_task {
            page.loaded_page = None;
        }
        page.current_page_idx = 0;
        page.pending_task_page = Some(backend.get_task_page(tid, 0));
    }
    if let Some(tid) = cancel_req {
        page.cancelling_task_ids.insert(tid.clone());
        page.pending_cancel_task_id = Some(tid.clone());
        page.pending_cancel_task = Some(backend.cancel_task(tid));
    }

    if tasks.is_empty() {
        let empty_hint = if has_task_filter {
            "暂无匹配的异步任务，可点击「重置」清除筛选。"
        } else {
            "当前没有后台异步任务。"
        };
        ui.text(empty_hint).text_sm().muted();
    }

    if let Some(sel_task) = selected_task {
        render_selected_task_detail(ui, palette, state, page, &sel_task, &backend);
    }
}

fn render_selected_task_detail(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
    sel_task: &TaskStatus,
    backend: &BackendHandle,
) {
    let (target_disp, target_tip) =
        resolve_shell_display(&state.shells, sel_task.shell_id.as_deref());
    let has_loaded_for_sel = page
        .loaded_page
        .as_ref()
        .is_some_and(|tp| tp.id == sel_task.id);

    ui.column().h(4).w_fill();

    // Bottom detail bar: identity + meta, expand/collapse on the right.
    ui.column()
        .w_fill()
        .bg(palette.bg_surface)
        .bordered()
        .px(12)
        .py(4)
        .children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                ui.text(sel_task.id.as_str())
                    .text_sm()
                    .font_semibold()
                    .truncate();
                ui.text(format!("· {}", sel_task.kind))
                    .text_sm()
                    .muted()
                    .truncate();
                components::status_badge(
                    ui,
                    task_state_label(sel_task.state),
                    task_state_tone(sel_task.state),
                );
                if sel_task.shell_id.is_some() {
                    ui.text(format!("· 目标 {target_disp}"))
                        .text_sm()
                        .muted()
                        .truncate()
                        .when_some(target_tip.clone(), |el, tip| el.tooltip(tip));
                }
                ui.text(format!("· 创建 {}", format_ts_datetime(sel_task.created_at_ms)))
                    .mono()
                    .text_sm()
                    .muted();
                if let Some(fin_ms) = sel_task.finished_at_ms {
                    ui.text(format!("· 结束 {}", format_ts_datetime(fin_ms)))
                        .mono()
                        .text_sm()
                        .muted();
                }
                ui.text(format!(
                    "· {} 页 / {} 字符",
                    sel_task.pages, sel_task.total_chars
                ))
                .text_sm()
                .muted();
                ui.spacer();
                let toggle_lbl = if page.task_output_collapsed {
                    "展开输出"
                } else {
                    "收起"
                };
                if ui.button(toggle_lbl).ghost().small().clicked() {
                    page.task_output_collapsed = !page.task_output_collapsed;
                    if !page.task_output_collapsed
                        && !has_loaded_for_sel
                        && page.pending_task_page.is_none()
                    {
                        page.pending_task_page = Some(backend.get_task_page(
                            sel_task.id.clone(),
                            page.current_page_idx,
                        ));
                    }
                }
            });

            if let Some(err) = sel_task.error.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.column().h(2).w_fill();
                if inline_error_strip(ui, palette, "任务错误", None, err) {
                    state.emit_event(UiEvent::CopyText(err.to_string()));
                }
            } else if !sel_task.message.trim().is_empty() {
                ui.column().h(2).w_fill();
                ui.text(format!("消息: {}", sel_task.message))
                    .text_sm()
                    .muted()
                    .truncate();
            }
        });

    if !page.task_output_collapsed {
        ui.column().h(4).w_fill();
        let loaded = page
            .loaded_page
            .as_ref()
            .filter(|tp| tp.id == sel_task.id)
            .cloned();
        if let Some(tp) = loaded {
            let title = format!(
                "任务输出: {} （第 {} / {} 页）",
                tp.id,
                tp.page + 1,
                tp.pages.max(1)
            );
            let mut do_refresh = false;
            let mut do_next = false;
            let mut do_prev = false;
            let mut do_copy = false;

            ui.row()
                .fill()
                .items_center()
                .gap(6)
                .children(|ui| {
                    ui.text(title).text_sm().font_semibold().truncate();
                    ui.spacer();
                    if ui.button("刷新本页").outline().small().clicked() {
                        do_refresh = true;
                    }
                    let prev_btn = ui.button("上一页").outline().small();
                    if prev_btn.disabled(tp.page == 0).clicked() {
                        do_prev = true;
                    }
                    let next_btn = ui.button("下一页").outline().small();
                    if next_btn.disabled(tp.page + 1 >= tp.pages).clicked() {
                        do_next = true;
                    }
                    if ui.button("复制").outline().small().clicked() {
                        do_copy = true;
                    }
                });
            components::hline(ui, palette);
            ui.column().h(TASK_OUTPUT_H).children(|ui| {
                code_block(ui, palette, tp.content.as_str());
            });

            if do_refresh {
                page.pending_task_page =
                    Some(backend.get_task_page(tp.id.clone(), tp.page));
            }
            if do_next && tp.page + 1 < tp.pages {
                page.pending_task_page =
                    Some(backend.get_task_page(tp.id.clone(), tp.page + 1));
            }
            if do_prev && tp.page > 0 {
                page.pending_task_page =
                    Some(backend.get_task_page(tp.id.clone(), tp.page - 1));
            }
            if do_copy {
                state.emit_event(UiEvent::CopyText(tp.content.clone()));
            }
        } else if page.pending_task_page.is_some() {
            ui.row().gap(6).items_center().children(|ui| {
                ui.spinner();
                ui.text("正在加载任务分页输出...").text_sm().muted();
            });
        } else if sel_task.pages == 0 {
            ui.text("该任务暂无分页输出。").text_sm().muted();
        }
    }
}

// ---------------------------------------------------------------------------
// Transfers tab
// ---------------------------------------------------------------------------

fn render_transfers_tab(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut AuditTasksPageState,
) {
    let backend = state.backend.clone();
    let shells: Vec<PublicShellProfile> = state.shells.clone();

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
                let (target_disp, _) = resolve_shell_display(&shells, Some(&tr.shell_id));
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

    let dir_opts: Vec<(String, String)> = vec![
        (String::new(), "全部方向".into()),
        ("upload".into(), "上传".into()),
        ("download".into(), "下载".into()),
    ];
    let status_opts: Vec<(String, String)> = vec![
        (String::new(), "全部状态".into()),
        ("running".into(), "进行中".into()),
        ("done".into(), "已完成".into()),
        ("failed".into(), "失败/取消".into()),
    ];

    // Filter bar: search + direction/status filters + reset, counts right.
    components::toolbar_strip(ui, palette, |ui| {
        ui.row().fill().items_center().px(12).gap(6).children(|ui| {
            ui.text_input(&mut page.transfer_search)
                .w(236.0)
                .placeholder("搜索目标 / 远端路径 / 错误");
            ui.combobox(&mut page.transfer_dir_filter, &dir_opts).w(88.0);
            ui.combobox(&mut page.transfer_status_filter, &status_opts)
                .w(98.0);
            if has_tr_filter {
                if ui.button("重置").ghost().small().clicked() {
                    page.transfer_search.clear();
                    page.transfer_dir_filter.clear();
                    page.transfer_status_filter.clear();
                }
            }
            ui.spacer();
            if active_cnt > 0 {
                ui.text(format!("进行中 {active_cnt}"))
                    .text_sm()
                    .text_color(palette.accent_text);
                ui.text("·").text_sm().muted();
            }
            if failed_cnt > 0 {
                ui.text(format!("失败 {failed_cnt}"))
                    .text_sm()
                    .text_color(palette.danger);
                ui.text("·").text_sm().muted();
            }
            let cnt_lbl = if filtered.len() == total_cnt {
                format!("共 {total_cnt} 条")
            } else {
                format!("显示 {} / {total_cnt}", filtered.len())
            };
            ui.text(cnt_lbl).text_sm().muted();
        });
    });

    ui.column().h(6).w_fill();

    let selected_tr = page
        .selected_transfer_id
        .as_deref()
        .and_then(|id| filtered.iter().find(|tr| tr.id == id))
        .or_else(|| filtered.first())
        .cloned();

    let cancel_busy = page.pending_cancel_transfer.is_some();
    let cancelling: HashSet<String> = page.cancelling_transfer_ids.clone();

    let columns = [
        TableColumn::new("方向").w(64.0),
        TableColumn::new("目标").w(136.0),
        TableColumn::new("远端路径").w_fill(),
        TableColumn::new("状态").w(78.0),
        TableColumn::new("进度").w(114.0),
        TableColumn::new("传输量").w(135.0),
        TableColumn::new("更新时间").w(145.0),
        TableColumn::new("操作").w(76.0),
    ];

    let mut selected_row: Option<usize> = filtered
        .iter()
        .position(|tr| Some(tr.id.as_str()) == page.selected_transfer_id.as_deref());
    let selected_before = selected_row;
    let mut cancel_tr: Option<String> = None;

    let table = ui
        .table(&columns, filtered.len())
        .row_height(metrics::TABLE_ROW_H)
        .h(TRANSFERS_TABLE_H)
        .selected(&mut selected_row)
        .show(|row, i| {
            let tr = &filtered[i];
            let st_lower = tr.status.to_ascii_lowercase();

            let dir_lower = tr.direction.to_ascii_lowercase();
            let dir_cn = match dir_lower.as_str() {
                "upload" => "上传",
                "download" => "下载",
                other => other,
            };
            row.cell(|ui| {
                components::status_badge(ui, dir_cn, BadgeTone::Accent);
            });

            let (target_disp, target_tip) = resolve_shell_display(&shells, Some(&tr.shell_id));
            row.text(target_disp.as_str()).text_sm().truncate();
            if let Some(tip) = target_tip {
                row.tooltip(tip);
            }

            row.text(tr.remote_path.as_str())
                .mono()
                .text_sm()
                .muted()
                .truncate();
            row.tooltip(tr.remote_path.as_str());

            let (st_cn, tone) = match st_lower.as_str() {
                "done" | "completed" => ("已完成", BadgeTone::Success),
                "running" => ("运行中", BadgeTone::Accent),
                "queued" => ("排队中", BadgeTone::Warning),
                "failed" => ("失败", BadgeTone::Danger),
                "cancelled" => ("已取消", BadgeTone::Warning),
                _ => (tr.status.as_str(), BadgeTone::Neutral),
            };
            row.cell(|ui| {
                components::status_badge(ui, st_cn, tone);
            });

            if tr.bytes_total > 0 {
                let frac =
                    (tr.bytes_done as f32 / tr.bytes_total as f32).clamp(0.0, 1.0);
                row.cell(|ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.progress(frac as f64).w(56.0);
                    });
                });
            } else if matches!(st_lower.as_str(), "running" | "queued") {
                let bytes_txt = format_bytes(tr.bytes_done);
                row.cell(|ui| {
                    ui.row().gap(4).items_center().children(|ui| {
                        ui.spinner();
                        ui.text(bytes_txt).text_sm().muted();
                    });
                });
            } else {
                row.text("-").text_sm().muted();
            }

            row.text(format!(
                "{} / {}",
                format_bytes(tr.bytes_done),
                format_bytes(tr.bytes_total)
            ))
            .mono()
            .text_sm()
            .muted()
            .truncate();

            row.text(format_ts_datetime(tr.updated_at_ms))
                .mono()
                .text_sm()
                .muted()
                .truncate();

            row.cell(|ui| {
                if matches!(st_lower.as_str(), "running" | "queued") {
                    if cancelling.contains(&tr.id) {
                        ui.button("取消中...").outline().small().disabled(true);
                    } else if !cancel_busy && ui.button("取消").outline().small().clicked() {
                        cancel_tr = Some(tr.id.clone());
                    }
                }
            });
        });

    if let Some(i) = table.activated() {
        page.selected_transfer_id = Some(filtered[i].id.clone());
    }
    if selected_row != selected_before {
        if let Some(i) = selected_row {
            page.selected_transfer_id = Some(filtered[i].id.clone());
        }
    }

    if let Some(tid) = cancel_tr {
        page.cancelling_transfer_ids.insert(tid.clone());
        page.pending_cancel_transfer_id = Some(tid.clone());
        page.pending_cancel_transfer = Some(backend.cancel_transfer(tid));
    }

    if filtered.is_empty() {
        let empty_hint = if has_tr_filter {
            "暂无匹配的文件传输记录，可点击「重置」清除筛选。"
        } else {
            "当前无文件分块传输任务。"
        };
        ui.text(empty_hint).text_sm().muted();
    }

    if let Some(tr) = selected_tr {
        if let Some(err) = tr.error.as_deref().filter(|s| !s.trim().is_empty()) {
            ui.column().h(6).w_fill();
            let (target_disp, _) = resolve_shell_display(&state.shells, Some(&tr.shell_id));
            let dir_lower = tr.direction.to_ascii_lowercase();
            let dir_cn = match dir_lower.as_str() {
                "upload" => "上传",
                "download" => "下载",
                other => other,
            };
            let ctx = format!("{dir_cn} · {target_disp} · {}", tr.remote_path);
            if inline_error_strip(ui, palette, "传输失败详情", Some(&ctx), err) {
                state.emit_event(UiEvent::CopyText(err.to_string()));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// Resolve a target `shell_id` into `(display_label, hover_tooltip)` showing
/// `remark` or truncated `url`.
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

/// Danger-toned inline strip with label, optional context, copy button and a
/// small scrollable error body. Returns whether the copy button was clicked.
fn inline_error_strip(
    ui: &mut Ui<'_>,
    palette: &Palette,
    label: &str,
    context: Option<&str>,
    error_text: &str,
) -> bool {
    let mut do_copy = false;
    ui.column()
        .w_fill()
        .bg(palette.danger_soft)
        .border(1.0, palette.border_strong)
        .rounded(4.0)
        .px(10)
        .py(4)
        .children(|ui| {
            ui.row().fill().items_center().gap(6).children(|ui| {
                ui.text(label)
                    .text_sm()
                    .font_semibold()
                    .text_color(palette.danger);
                if let Some(ctx_text) = context {
                    ui.text("·").text_sm().muted();
                    ui.text(ctx_text)
                        .mono()
                        .text_sm()
                        .muted()
                        .truncate()
                        .w_fill();
                }
                ui.spacer();
                if ui.button("复制错误").outline().small().clicked() {
                    do_copy = true;
                }
            });
            ui.column().h(2).w_fill();
            ui.column().h(42.0).children(|ui| {
                ui.scroll().fill().children(|ui| {
                    ui.text(error_text)
                        .mono()
                        .text_sm()
                        .text_color(palette.danger);
                });
            });
        });
    do_copy
}

/// Read-only code block: terminal surface, mono lines.
fn code_block(ui: &mut Ui<'_>, palette: &Palette, code: &str) {
    ui.column()
        .fill()
        .bg(palette.terminal_bg)
        .border(1.0, palette.border)
        .rounded(4.0)
        .p(8)
        .children(|ui| {
            ui.scroll().fill().children(|ui| {
                ui.column().fill().gap(0).children(|ui| {
                    for line in code.lines() {
                        ui.text(line)
                            .mono()
                            .text_sm()
                            .text_color(palette.text_primary);
                    }
                });
            });
        });
}

fn format_audit_ts(ts: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts.trim()) {
        dt.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    } else {
        ts.trim().to_string()
    }
}

fn format_ts_datetime(ts_ms: u64) -> String {
    let secs = (ts_ms / 1000) as i64;
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "-".to_string())
}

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

fn task_progress_fraction(task: &TaskStatus) -> Option<f32> {
    match task.progress_total {
        Some(total) if total > 0 => {
            Some((task.progress_done as f32 / total as f32).clamp(0.0, 1.0))
        }
        _ => match task.state {
            TaskState::Done => Some(1.0),
            _ => None,
        },
    }
}

fn task_state_label(st: TaskState) -> &'static str {
    match st {
        TaskState::Queued => "排队中",
        TaskState::Running => "运行中",
        TaskState::Done => "已完成",
        TaskState::Failed => "失败",
        TaskState::Cancelled => "已取消",
    }
}

fn task_state_tone(st: TaskState) -> BadgeTone {
    match st {
        TaskState::Queued => BadgeTone::Neutral,
        TaskState::Running => BadgeTone::Accent,
        TaskState::Done => BadgeTone::Success,
        TaskState::Failed => BadgeTone::Danger,
        TaskState::Cancelled => BadgeTone::Warning,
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

fn audit_sort_col_for(index: usize) -> Option<AuditSortCol> {
    match index {
        0 => Some(AuditSortCol::Id),
        1 => Some(AuditSortCol::Time),
        2 => Some(AuditSortCol::Actor),
        3 => Some(AuditSortCol::Action),
        5 => Some(AuditSortCol::Status),
        _ => None,
    }
}

fn audit_sort_index(col: AuditSortCol) -> usize {
    match col {
        AuditSortCol::Id => 0,
        AuditSortCol::Time => 1,
        AuditSortCol::Actor => 2,
        AuditSortCol::Action => 3,
        AuditSortCol::Status => 5,
    }
}

fn take_page_state(state: &mut DesktopAppState) -> AuditTasksPageState {
    std::mem::take(
        state
            .pages_store
            .get_or_default::<AuditTasksPageState>(STATE_KEY),
    )
}

fn save_page_state(state: &mut DesktopAppState, page: AuditTasksPageState) {
    *state
        .pages_store
        .get_or_default::<AuditTasksPageState>(STATE_KEY) = page;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i64, ts: &str, actor: &str, action: &str, status: &str) -> AuditEntry {
        AuditEntry {
            id,
            ts: ts.into(),
            actor: actor.into(),
            shell_id: None,
            action: action.into(),
            params_digest: None,
            result_status: status.into(),
            detail: None,
        }
    }

    #[test]
    fn sort_audit_rows_orders_by_column_and_direction() {
        let mut rows = vec![
            entry(2, "2026-01-02T00:00:00Z", "bob", "shell.cmd", "ok"),
            entry(1, "2026-01-03T00:00:00Z", "alice", "shell.list", "error"),
            entry(3, "2026-01-01T00:00:00Z", "carol", "shell.cmd", "ok"),
        ];

        sort_audit_rows(&mut rows, AuditSortCol::Id, true);
        assert_eq!(
            rows.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );

        sort_audit_rows(&mut rows, AuditSortCol::Id, false);
        assert_eq!(
            rows.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![3, 2, 1]
        );

        sort_audit_rows(&mut rows, AuditSortCol::Time, true);
        assert_eq!(
            rows.iter().map(|r| r.ts.as_str()).collect::<Vec<_>>(),
            vec![
                "2026-01-01T00:00:00Z",
                "2026-01-02T00:00:00Z",
                "2026-01-03T00:00:00Z"
            ]
        );

        sort_audit_rows(&mut rows, AuditSortCol::Actor, true);
        assert_eq!(
            rows.iter().map(|r| r.actor.as_str()).collect::<Vec<_>>(),
            vec!["alice", "bob", "carol"]
        );
    }

    #[test]
    fn format_audit_detail_json_parses_json_detail() {
        let mut e = entry(7, "2026-01-01T00:00:00Z", "admin", "shell.cmd", "ok");
        e.detail = Some(r#"{"cmd":"whoami"}"#.into());
        let json = format_audit_detail_json(&e);
        assert!(json.contains("\"id\": 7"));
        assert!(json.contains("\"cmd\": \"whoami\""));

        // Non-JSON detail falls back to a JSON string value.
        e.detail = Some("plain text".into());
        let json = format_audit_detail_json(&e);
        assert!(json.contains("\"detail\": \"plain text\""));
    }

    #[test]
    fn audit_sort_mapping_is_bidirectional() {
        for col in [
            AuditSortCol::Id,
            AuditSortCol::Time,
            AuditSortCol::Actor,
            AuditSortCol::Action,
            AuditSortCol::Status,
        ] {
            let idx = audit_sort_index(col);
            assert_eq!(audit_sort_col_for(idx), Some(col));
        }
        assert_eq!(audit_sort_col_for(4), None);
        assert_eq!(audit_sort_col_for(6), None);
    }

    #[test]
    fn truncate_display_keeps_short_and_trims_long() {
        assert_eq!(truncate_display("abc", 5), "abc");
        let long = "a".repeat(40);
        let cut = truncate_display(&long, 10);
        assert_eq!(cut.chars().count(), 10);
        assert!(cut.ends_with('…'));
    }
}
