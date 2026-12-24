//! Independent `任务与传输` (`860x580`) OS window contents for async tasks and file transfers.

use std::time::{Duration, Instant};

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::{PendingResult, TaskPage, TaskState, TaskStatus};
use crate::ui::components::{
    copy_to_clipboard, format_bytes, highlight_code_layout_job, paint_table_cell_bg,
    paint_table_header_bg, secondary_button, set_table_hovered_row, status_badge,
    table_hovered_row, toolbar_strip, underline_tab, vline, BadgeTone,
};
use crate::ui::state::{DesktopAppState, TasksDrawerTab};
use crate::ui::theme::{self, metrics, Palette};

const AUTO_REFRESH_INTERVAL: Duration = Duration::from_millis(1500);
const TASKS_TABLE_ID: &str = "tasks_drawer_task_table";
const TRANSFERS_TABLE_ID: &str = "tasks_drawer_transfers_table";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TaskStatusFilter {
    #[default]
    All,
    Active,
    Failed,
}

impl TaskStatusFilter {
    fn matches_state(self, state: &TaskState) -> bool {
        match self {
            Self::All => true,
            Self::Active => is_active_task_state(state),
            Self::Failed => matches!(state, TaskState::Failed),
        }
    }

    fn matches(self, task: &TaskStatus) -> bool {
        self.matches_state(&task.state)
    }
}

#[derive(Default)]
struct TasksDrawerState {
    selected_task_id: Option<String>,
    current_page: usize,
    loaded_page: Option<TaskPage>,
    pending_page: Option<PendingResult<TaskPage>>,
    pending_cancel_task: Option<PendingResult<()>>,
    pending_evict: Option<PendingResult<usize>>,
    pending_cancel_transfer: Option<PendingResult<()>>,
    task_filter: TaskStatusFilter,
    transfers_active_only: bool,
    last_auto_refresh: Option<Instant>,
}

#[derive(Clone, Copy)]
struct TableRowState {
    row_idx: usize,
    selected: bool,
    hovered: bool,
}

fn is_active_task_state(state: &TaskState) -> bool {
    matches!(state, TaskState::Queued | TaskState::Running)
}

fn is_active_transfer_status(status: &str) -> bool {
    matches!(status, "running" | "queued")
}

pub fn render_window_contents(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut drawer_state = std::mem::take(
        state
            .pages_store
            .get_or_default::<TasksDrawerState>("_tasks_drawer"),
    );

    poll_drawer_pending(state, &mut drawer_state);
    maybe_auto_refresh(ui.ctx(), state, &mut drawer_state);

    let palette = state.palette();

    ui.spacing_mut().item_spacing.y = 0.0;

    toolbar_strip(ui, &palette, metrics::TOOLBAR_H, |ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), metrics::TAB_H_SUB),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (tab, label) in [
                    (
                        TasksDrawerTab::Tasks,
                        format!("异步任务 ({})", state.tasks.len()),
                    ),
                    (
                        TasksDrawerTab::Transfers,
                        format!("文件传输 ({})", state.transfers.len()),
                    ),
                ] {
                    if underline_tab(ui, &palette, &label, state.tasks_drawer_tab == tab).clicked()
                    {
                        state.tasks_drawer_tab = tab;
                    }
                }

                vline(ui, &palette);

                match state.tasks_drawer_tab {
                    TasksDrawerTab::Tasks => {
                        let active_count = state
                            .tasks
                            .iter()
                            .filter(|t| is_active_task_state(&t.state))
                            .count();
                        let failed_count = state
                            .tasks
                            .iter()
                            .filter(|t| matches!(t.state, TaskState::Failed))
                            .count();
                        let active_label = if active_count > 0 {
                            format!("进行中 ({active_count})")
                        } else {
                            "进行中".to_string()
                        };
                        let failed_label = if failed_count > 0 {
                            format!("失败 ({failed_count})")
                        } else {
                            "失败".to_string()
                        };
                        for (filter, label) in [
                            (TaskStatusFilter::All, "全部"),
                            (TaskStatusFilter::Active, active_label.as_str()),
                            (TaskStatusFilter::Failed, failed_label.as_str()),
                        ] {
                            if filter_pill(ui, &palette, label, drawer_state.task_filter == filter)
                                .clicked()
                            {
                                drawer_state.task_filter = filter;
                            }
                        }
                    }
                    TasksDrawerTab::Transfers => {
                        let active_count = state
                            .transfers
                            .iter()
                            .filter(|r| is_active_transfer_status(r.status.as_str()))
                            .count();
                        let label = if active_count > 0 {
                            format!("仅进行中 ({active_count})")
                        } else {
                            "仅进行中".to_string()
                        };
                        if filter_pill(ui, &palette, &label, drawer_state.transfers_active_only)
                            .on_hover_text("仅显示排队中或传输中的记录")
                            .clicked()
                        {
                            drawer_state.transfers_active_only =
                                !drawer_state.transfers_active_only;
                        }
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if secondary_button(ui, &palette, "刷新").clicked() {
                        state.pending_tasks = Some(state.backend.list_tasks());
                        state.pending_transfers = Some(state.backend.list_transfers());
                        drawer_state.last_auto_refresh = Some(Instant::now());
                    }
                    if state.tasks_drawer_tab == TasksDrawerTab::Tasks {
                        ui.add_enabled_ui(
                            !state.tasks.is_empty() && drawer_state.pending_evict.is_none(),
                            |ui| {
                                if secondary_button(ui, &palette, "清理过期").clicked() {
                                    drawer_state.pending_evict = Some(state.backend.evict_tasks());
                                }
                            },
                        );
                    }
                });
            },
        );
    });

    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::same(0))
        .show(ui, |ui| match state.tasks_drawer_tab {
            TasksDrawerTab::Tasks => render_tasks_tab(ui, state, &mut drawer_state),
            TasksDrawerTab::Transfers => render_transfers_tab(ui, state, &mut drawer_state),
        });

    *state
        .pages_store
        .get_or_default::<TasksDrawerState>("_tasks_drawer") = drawer_state;
}

fn maybe_auto_refresh(ctx: &egui::Context, state: &mut DesktopAppState, ds: &mut TasksDrawerState) {
    let active_tasks = state.tasks.iter().any(|t| is_active_task_state(&t.state));
    let active_transfers = state
        .transfers
        .iter()
        .any(|r| is_active_transfer_status(r.status.as_str()));

    if !active_tasks && !active_transfers {
        ds.last_auto_refresh = None;
        return;
    }

    let now = Instant::now();
    match ds.last_auto_refresh {
        None => {
            ds.last_auto_refresh = Some(now);
            ctx.request_repaint_after(AUTO_REFRESH_INTERVAL);
        }
        Some(last) => {
            let elapsed = now.saturating_duration_since(last);
            if elapsed >= AUTO_REFRESH_INTERVAL {
                ds.last_auto_refresh = Some(now);
                if active_tasks && state.pending_tasks.is_none() {
                    state.pending_tasks = Some(state.backend.list_tasks());
                }
                if active_transfers && state.pending_transfers.is_none() {
                    state.pending_transfers = Some(state.backend.list_transfers());
                }
                ctx.request_repaint_after(AUTO_REFRESH_INTERVAL);
            } else {
                ctx.request_repaint_after(AUTO_REFRESH_INTERVAL.saturating_sub(elapsed));
            }
        }
    }
}

fn poll_drawer_pending(state: &mut DesktopAppState, ds: &mut TasksDrawerState) {
    if let Some(res) = PendingResult::poll_slot(&mut ds.pending_page) {
        match res {
            Ok(page) => {
                ds.current_page = page.page;
                ds.loaded_page = Some(page);
            }
            Err(e) => state.toast_error(format!("读取任务分页失败: {e}")),
        }
    }
    if let Some(res) = PendingResult::poll_slot(&mut ds.pending_cancel_task) {
        match res {
            Ok(()) => {
                state.toast_info("已请求取消任务");
                state.pending_tasks = Some(state.backend.list_tasks());
            }
            Err(e) => state.toast_error(format!("取消任务失败: {e}")),
        }
    }
    if let Some(res) = PendingResult::poll_slot(&mut ds.pending_evict) {
        match res {
            Ok(count) => {
                state.toast_info(format!("已清理 {count} 个过期任务"));
                state.pending_tasks = Some(state.backend.list_tasks());
            }
            Err(e) => state.toast_error(format!("清理任务失败: {e}")),
        }
    }
    if let Some(res) = PendingResult::poll_slot(&mut ds.pending_cancel_transfer) {
        match res {
            Ok(()) => {
                state.toast_info("已请求停止传输");
                state.pending_transfers = Some(state.backend.list_transfers());
            }
            Err(e) => state.toast_error(format!("停止传输失败: {e}")),
        }
    }
}

fn task_badge(task: &TaskStatus) -> (&'static str, BadgeTone) {
    match task.state {
        TaskState::Queued => ("排队", BadgeTone::Neutral),
        TaskState::Running => ("运行中", BadgeTone::Info),
        TaskState::Done => ("完成", BadgeTone::Success),
        TaskState::Failed => ("失败", BadgeTone::Danger),
        TaskState::Cancelled => ("已取消", BadgeTone::Warning),
    }
}

fn filter_pill(ui: &mut Ui, palette: &Palette, text: &str, active: bool) -> egui::Response {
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

        let rt = if active {
            RichText::new(text)
                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                .color(palette.text_primary)
        } else {
            RichText::new(text)
                .size(metrics::FONT_SM)
                .color(palette.text_muted)
        };
        let btn = egui::Button::new(rt)
            .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
            .min_size(egui::vec2(0.0, metrics::CONTROL_H));
        ui.add(btn)
    })
    .inner
}

fn compact_bar_button(ui: &mut Ui, palette: &Palette, text: &str) -> egui::Response {
    let enabled = ui.is_enabled();
    let fg = if enabled {
        palette.text_primary
    } else {
        palette.disabled_fg_for_faded_ui()
    };
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = palette.bg_elevated;
        w.inactive.bg_fill = palette.bg_elevated;
        w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
        w.hovered.weak_bg_fill = palette.bg_hover;
        w.hovered.bg_fill = palette.bg_hover;
        w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border_strong);
        w.active.weak_bg_fill = palette.bg_selected;
        w.active.bg_fill = palette.bg_selected;
        w.active.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
        let btn = egui::Button::new(RichText::new(text).size(metrics::FONT_SM).color(fg))
            .corner_radius(CornerRadius::same(metrics::RADIUS_INSET))
            .min_size(egui::vec2(0.0, 20.0));
        ui.add(btn)
    })
    .inner
}

fn begin_table_cell(
    ui: &mut Ui,
    palette: &Palette,
    id: egui::Id,
    row: TableRowState,
    col_range: (usize, usize),
    clickable: bool,
) -> (egui::Response, bool) {
    let (col_idx, col_count) = col_range;
    paint_table_cell_bg(
        ui,
        palette,
        row.row_idx,
        row.selected,
        row.hovered,
        col_idx == 0,
        col_idx + 1 == col_count,
    );
    let cell_rect = ui.max_rect();
    let sense = if clickable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(cell_rect, id, sense);
    let pointer_in_cell = resp.hovered() || ui.rect_contains_pointer(cell_rect);
    (resp, pointer_in_cell)
}

fn render_empty_hint(ui: &mut Ui, palette: &Palette, text: &str, pane_w: f32, height: f32) {
    let avail_w = pane_w.max(200.0);
    let box_h = height.max(96.0);
    ui.allocate_ui_with_layout(
        egui::vec2(avail_w, box_h),
        Layout::top_down(Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(avail_w, box_h));
            ui.set_max_width(avail_w);
            let top_pad = ((box_h - 22.0) * 0.46).max(16.0);
            ui.add_space(top_pad);
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                )
                .wrap(),
            );
        },
    );
}

fn render_tasks_tab(ui: &mut Ui, state: &mut DesktopAppState, ds: &mut TasksDrawerState) {
    let palette = state.palette();
    let filtered_tasks: Vec<TaskStatus> = state
        .tasks
        .iter()
        .filter(|t| ds.task_filter.matches(t))
        .cloned()
        .collect();

    let pane_w = ui.available_width().max(320.0);
    let width_bucket = (pane_w / 8.0).round() as i32;
    let summary_w = (pane_w - 136.0 - 76.0 - 150.0 - 126.0).max(140.0);

    let list_max_h = if ds.loaded_page.is_some() {
        (ui.available_height() * 0.44 - metrics::TABLE_HEADER_H).max(110.0)
    } else {
        (ui.available_height() - metrics::TABLE_HEADER_H).max(140.0)
    };

    let prev_hovered = table_hovered_row(ui, TASKS_TABLE_ID);
    let mut next_hovered: Option<usize> = None;
    let mut clicked_task_id: Option<String> = None;

    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.set_max_width(pane_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.push_id("tasks_drawer_table_wrap", |ui| {
                ui.set_max_width(pane_w);
                ui.set_min_width(pane_w);
                ui.spacing_mut().item_spacing.x = 0.0;
                let header_rect = egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::vec2(pane_w, metrics::TABLE_HEADER_H),
                );
                ui.painter()
                    .rect_filled(header_rect, CornerRadius::ZERO, palette.bg_elevated);
                ui.painter().line_segment(
                    [
                        egui::pos2(header_rect.left(), header_rect.bottom() - 0.5),
                        egui::pos2(header_rect.right(), header_rect.bottom() - 0.5),
                    ],
                    Stroke::new(metrics::STROKE_UI, palette.border_strong),
                );
                TableBuilder::new(ui)
                    .id_salt((TASKS_TABLE_ID, width_bucket))
                    .striped(false)
                    .resizable(true)
                    .min_scrolled_height(if filtered_tasks.is_empty() {
                        0.0
                    } else {
                        list_max_h
                    })
                    .max_scroll_height(list_max_h)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .column(Column::initial(136.0).at_least(96.0).clip(true))
                    .column(Column::initial(76.0).at_least(64.0).clip(true))
                    .column(Column::initial(150.0).at_least(110.0).clip(true))
                    .column(Column::initial(summary_w).at_least(120.0).clip(true))
                    .column(Column::remainder().at_least(120.0).clip(true))
                    .header(metrics::TABLE_HEADER_H, |mut header| {
                        for label in ["任务类型", "状态", "进度", "摘要 / 详情", "操作"]
                        {
                            header.col(|ui| {
                                paint_table_header_bg(ui, &palette);
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(label)
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.text_primary),
                                );
                            });
                        }
                    })
                    .body(|mut body| {
                        for (row_idx, task) in filtered_tasks.iter().enumerate() {
                            let selected = ds.selected_task_id.as_deref() == Some(task.id.as_str());
                            let row_state = TableRowState {
                                row_idx,
                                selected,
                                hovered: prev_hovered == Some(row_idx),
                            };
                            let mut row_clicked = false;
                            body.row(metrics::TABLE_ROW_H, |mut row| {
                                row.col(|ui| {
                                    let (cell_resp, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("task_cell", task.id.as_str(), 0u8)),
                                        row_state,
                                        (0, 5),
                                        true,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    if cell_resp.clicked() {
                                        row_clicked = true;
                                    }
                                    ui.add_space(6.0);
                                    let kind_rt = RichText::new(&task.kind)
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.text_primary);
                                    ui.add(egui::Label::new(kind_rt).selectable(false).truncate());
                                });
                                row.col(|ui| {
                                    let (cell_resp, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("task_cell", task.id.as_str(), 1u8)),
                                        row_state,
                                        (1, 5),
                                        true,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    if cell_resp.clicked() {
                                        row_clicked = true;
                                    }
                                    ui.add_space(4.0);
                                    let (st_label, st_tone) = task_badge(task);
                                    status_badge(ui, &palette, st_label, st_tone);
                                });
                                row.col(|ui| {
                                    let (cell_resp, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("task_cell", task.id.as_str(), 2u8)),
                                        row_state,
                                        (2, 5),
                                        true,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    if cell_resp.clicked() {
                                        row_clicked = true;
                                    }
                                    ui.add_space(4.0);
                                    let pb_w = (ui.available_width() - 6.0).max(40.0);
                                    if let Some(total) = task.progress_total.filter(|&t| t > 0) {
                                        let frac = (task.progress_done as f32 / total as f32)
                                            .clamp(0.0, 1.0);
                                        ui.add(
                                            egui::ProgressBar::new(frac)
                                                .text(format!(
                                                    "{}/{} ({:.0}%)",
                                                    task.progress_done,
                                                    total,
                                                    frac * 100.0
                                                ))
                                                .desired_width(pb_w)
                                                .desired_height(14.0),
                                        );
                                    } else if matches!(task.state, TaskState::Running) {
                                        ui.add(
                                            egui::ProgressBar::new(0.5)
                                                .animate(true)
                                                .text(format!("{} 运行中", task.progress_done))
                                                .desired_width(pb_w)
                                                .desired_height(14.0),
                                        );
                                    } else {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new("-")
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_muted),
                                            )
                                            .selectable(false),
                                        );
                                    }
                                });
                                row.col(|ui| {
                                    let (cell_resp, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("task_cell", task.id.as_str(), 3u8)),
                                        row_state,
                                        (3, 5),
                                        true,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    if cell_resp.clicked() {
                                        row_clicked = true;
                                    }
                                    ui.add_space(6.0);
                                    if let Some(err) = &task.error {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(err)
                                                    .size(metrics::FONT_SM)
                                                    .color(BadgeTone::Danger.colors(&palette).1),
                                            )
                                            .selectable(false)
                                            .truncate(),
                                        )
                                        .on_hover_text(err);
                                    } else if !task.message.is_empty() {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&task.message)
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_muted),
                                            )
                                            .selectable(false)
                                            .truncate(),
                                        )
                                        .on_hover_text(&task.message);
                                    } else {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&task.id)
                                                    .size(metrics::FONT_XS)
                                                    .monospace()
                                                    .color(palette.text_muted),
                                            )
                                            .selectable(false)
                                            .truncate(),
                                        )
                                        .on_hover_text(&task.id);
                                    }
                                });
                                row.col(|ui| {
                                    let (cell_resp, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("task_cell", task.id.as_str(), 4u8)),
                                        row_state,
                                        (4, 5),
                                        true,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    let mut action_clicked = false;
                                    ui.horizontal(|ui| {
                                        ui.add_space(4.0);
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if compact_bar_button(ui, &palette, "查看输出").clicked()
                                        {
                                            clicked_task_id = Some(task.id.clone());
                                            action_clicked = true;
                                        }
                                        if is_active_task_state(&task.state)
                                            && ui
                                                .add_enabled_ui(
                                                    ds.pending_cancel_task.is_none(),
                                                    |ui| compact_bar_button(ui, &palette, "取消"),
                                                )
                                                .inner
                                                .clicked()
                                        {
                                            ds.pending_cancel_task =
                                                Some(state.backend.cancel_task(&task.id));
                                            action_clicked = true;
                                        }
                                    });
                                    if !action_clicked && cell_resp.clicked() {
                                        row_clicked = true;
                                    }
                                });
                            });
                            if row_clicked {
                                clicked_task_id = Some(task.id.clone());
                            }
                        }
                    });
            });
            set_table_hovered_row(ui, TASKS_TABLE_ID, next_hovered);

            if filtered_tasks.is_empty() {
                let hint = if state.tasks.is_empty() {
                    "暂无异步任务 — 执行耗时命令、扫描或插件任务时将自动显示在此"
                } else {
                    "当前筛选条件下无匹配任务"
                };
                render_empty_hint(ui, &palette, hint, pane_w, list_max_h);
            }
        });

    if let Some(task_id) = clicked_task_id {
        ds.selected_task_id = Some(task_id.clone());
        ds.current_page = 0;
        ds.pending_page = Some(state.backend.get_task_page(&task_id, 0));
    }

    if let Some(page) = ds.loaded_page.clone() {
        ui.add_space(6.0);
        let short_id: String = page.id.chars().take(8).collect();
        let total_pages = page.pages.max(1);
        let content = if page.content.is_empty() {
            "(无输出)"
        } else {
            page.content.as_str()
        };

        Frame::NONE
            .fill(palette.code_bg)
            .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
            .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                toolbar_strip(ui, &palette, metrics::SUB_BAR_H, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), metrics::CONTROL_H),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                RichText::new(format!("任务 {short_id}"))
                                    .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                    .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new(format!("第 {}/{} 页", page.page + 1, total_pages))
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if compact_bar_button(ui, &palette, "收起").clicked() {
                                    ds.loaded_page = None;
                                    ds.selected_task_id = None;
                                    return;
                                }
                                if ui
                                    .add_enabled_ui(!page.content.is_empty(), |ui| {
                                        compact_bar_button(ui, &palette, "复制")
                                    })
                                    .inner
                                    .clicked()
                                {
                                    copy_to_clipboard(ui.ctx(), page.content.as_str());
                                    state.toast_info("已复制当前页输出");
                                }
                                vline(ui, &palette);
                                if ui
                                    .add_enabled_ui(
                                        page.page + 1 < total_pages && ds.pending_page.is_none(),
                                        |ui| compact_bar_button(ui, &palette, "下一页"),
                                    )
                                    .inner
                                    .clicked()
                                {
                                    ds.pending_page =
                                        Some(state.backend.get_task_page(&page.id, page.page + 1));
                                }
                                if ui
                                    .add_enabled_ui(
                                        page.page > 0 && ds.pending_page.is_none(),
                                        |ui| compact_bar_button(ui, &palette, "上一页"),
                                    )
                                    .inner
                                    .clicked()
                                {
                                    ds.pending_page =
                                        Some(state.backend.get_task_page(&page.id, page.page - 1));
                                }
                            });
                        },
                    );
                });

                let body_h = (ui.available_height() - 12.0).max(120.0);
                Frame::NONE
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        egui::ScrollArea::both()
                            .id_salt("drawer_task_page_output")
                            .min_scrolled_height(body_h)
                            .max_height(body_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                let pal = palette;
                                let mut layouter = move |ui: &Ui, buf: &str, _wrap_width: f32| {
                                    let job = highlight_code_layout_job(
                                        &pal,
                                        buf,
                                        "plain",
                                        f32::INFINITY,
                                        metrics::FONT_SM,
                                    );
                                    ui.fonts(|f| f.layout_job(job))
                                };
                                let mut buf = content;
                                ui.add(
                                    egui::TextEdit::multiline(&mut buf)
                                        .layouter(&mut layouter)
                                        .frame(false)
                                        .desired_width(f32::INFINITY),
                                );
                            });
                    });
            });
    }
}

fn render_transfers_tab(ui: &mut Ui, state: &mut DesktopAppState, ds: &mut TasksDrawerState) {
    let palette = state.palette();
    let transfers: Vec<_> = state
        .transfers
        .iter()
        .filter(|rec| !ds.transfers_active_only || is_active_transfer_status(rec.status.as_str()))
        .cloned()
        .collect();

    let pane_w = ui.available_width().max(320.0);
    let width_bucket = (pane_w / 8.0).round() as i32;
    let path_w = (pane_w - 64.0 - 150.0 - 76.0 - 170.0 - 64.0).max(120.0);

    let table_h = (ui.available_height() - metrics::TABLE_HEADER_H).max(140.0);
    let prev_hovered = table_hovered_row(ui, TRANSFERS_TABLE_ID);
    let mut next_hovered: Option<usize> = None;

    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.set_max_width(pane_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.push_id("tasks_drawer_transfers_wrap", |ui| {
                ui.set_max_width(pane_w);
                ui.set_min_width(pane_w);
                ui.spacing_mut().item_spacing.x = 0.0;
                let header_rect = egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::vec2(pane_w, metrics::TABLE_HEADER_H),
                );
                ui.painter()
                    .rect_filled(header_rect, CornerRadius::ZERO, palette.bg_elevated);
                ui.painter().line_segment(
                    [
                        egui::pos2(header_rect.left(), header_rect.bottom() - 0.5),
                        egui::pos2(header_rect.right(), header_rect.bottom() - 0.5),
                    ],
                    Stroke::new(metrics::STROKE_UI, palette.border_strong),
                );
                TableBuilder::new(ui)
                    .id_salt((TRANSFERS_TABLE_ID, width_bucket))
                    .striped(false)
                    .resizable(true)
                    .min_scrolled_height(if transfers.is_empty() { 0.0 } else { table_h })
                    .max_scroll_height(table_h)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .column(Column::initial(64.0).at_least(56.0).clip(true))
                    .column(Column::initial(150.0).at_least(100.0).clip(true))
                    .column(Column::initial(path_w).at_least(120.0).clip(true))
                    .column(Column::initial(76.0).at_least(64.0).clip(true))
                    .column(Column::initial(170.0).at_least(120.0).clip(true))
                    .column(Column::remainder().at_least(64.0).clip(true))
                    .header(metrics::TABLE_HEADER_H, |mut header| {
                        for label in ["方向", "文件名", "远端路径", "状态", "进度", "操作"]
                        {
                            header.col(|ui| {
                                paint_table_header_bg(ui, &palette);
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(label)
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.text_primary),
                                );
                            });
                        }
                    })
                    .body(|mut body| {
                        for (row_idx, rec) in transfers.iter().enumerate() {
                            let row_state = TableRowState {
                                row_idx,
                                selected: false,
                                hovered: prev_hovered == Some(row_idx),
                            };
                            body.row(metrics::TABLE_ROW_H, |mut row| {
                                row.col(|ui| {
                                    let (_, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("xfer_cell", rec.id.as_str(), 0u8)),
                                        row_state,
                                        (0, 6),
                                        false,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    ui.add_space(4.0);
                                    let (dir_label, dir_tone) = if rec.direction == "upload" {
                                        ("上传", BadgeTone::Info)
                                    } else {
                                        ("下载", BadgeTone::Success)
                                    };
                                    status_badge(ui, &palette, dir_label, dir_tone);
                                });
                                row.col(|ui| {
                                    let (_, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("xfer_cell", rec.id.as_str(), 1u8)),
                                        row_state,
                                        (1, 6),
                                        false,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&rec.local_name)
                                                .font(theme::semibold_font_for(
                                                    ui,
                                                    metrics::FONT_SM,
                                                ))
                                                .color(palette.text_primary),
                                        )
                                        .selectable(false)
                                        .truncate(),
                                    )
                                    .on_hover_text(&rec.local_name);
                                });
                                row.col(|ui| {
                                    let (_, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("xfer_cell", rec.id.as_str(), 2u8)),
                                        row_state,
                                        (2, 6),
                                        false,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&rec.remote_path)
                                                .size(metrics::FONT_XS)
                                                .monospace()
                                                .color(palette.text_muted),
                                        )
                                        .selectable(false)
                                        .truncate(),
                                    )
                                    .on_hover_text(&rec.remote_path);
                                });
                                row.col(|ui| {
                                    let (_, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("xfer_cell", rec.id.as_str(), 3u8)),
                                        row_state,
                                        (3, 6),
                                        false,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    ui.add_space(4.0);
                                    let (st_label, st_tone) = match rec.status.as_str() {
                                        "done" => ("完成", BadgeTone::Success),
                                        "running" => ("传输中", BadgeTone::Info),
                                        "queued" => ("排队", BadgeTone::Neutral),
                                        "failed" => ("失败", BadgeTone::Danger),
                                        "cancelled" => ("已取消", BadgeTone::Warning),
                                        other => (other, BadgeTone::Neutral),
                                    };
                                    status_badge(ui, &palette, st_label, st_tone);
                                });
                                row.col(|ui| {
                                    let (_, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("xfer_cell", rec.id.as_str(), 4u8)),
                                        row_state,
                                        (4, 6),
                                        false,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    ui.add_space(4.0);
                                    let frac = if rec.bytes_total > 0 {
                                        (rec.bytes_done as f32 / rec.bytes_total as f32)
                                            .clamp(0.0, 1.0)
                                    } else if rec.status == "done" {
                                        1.0
                                    } else {
                                        0.0
                                    };
                                    let progress_text = format!(
                                        "{}/{} ({:.0}%)",
                                        format_bytes(rec.bytes_done),
                                        format_bytes(rec.bytes_total),
                                        frac * 100.0
                                    );
                                    let pb_w = (ui.available_width() - 6.0).max(40.0);
                                    let pb = ui.add(
                                        egui::ProgressBar::new(frac)
                                            .text(progress_text)
                                            .desired_width(pb_w)
                                            .desired_height(14.0),
                                    );
                                    if let Some(err) = &rec.error {
                                        pb.on_hover_text(err);
                                    }
                                });
                                row.col(|ui| {
                                    let (_, hovered) = begin_table_cell(
                                        ui,
                                        &palette,
                                        ui.id().with(("xfer_cell", rec.id.as_str(), 5u8)),
                                        row_state,
                                        (5, 6),
                                        false,
                                    );
                                    if hovered {
                                        next_hovered = Some(row_idx);
                                    }
                                    ui.add_space(4.0);
                                    if is_active_transfer_status(rec.status.as_str())
                                        && ui
                                            .add_enabled_ui(
                                                ds.pending_cancel_transfer.is_none(),
                                                |ui| compact_bar_button(ui, &palette, "停止"),
                                            )
                                            .inner
                                            .clicked()
                                    {
                                        ds.pending_cancel_transfer =
                                            Some(state.backend.cancel_transfer(&rec.id));
                                    }
                                });
                            });
                        }
                    });
            });
            set_table_hovered_row(ui, TRANSFERS_TABLE_ID, next_hovered);

            if transfers.is_empty() {
                let hint = if state.transfers.is_empty() {
                    "暂无文件传输 — 在文件管理中上传或下载文件时将显示传输进度"
                } else {
                    "暂无进行中的传输"
                };
                render_empty_hint(ui, &palette, hint, pane_w, table_h);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_status_filter_matches_expected_states() {
        assert!(TaskStatusFilter::All.matches_state(&TaskState::Queued));
        assert!(TaskStatusFilter::All.matches_state(&TaskState::Running));
        assert!(TaskStatusFilter::All.matches_state(&TaskState::Done));
        assert!(TaskStatusFilter::All.matches_state(&TaskState::Failed));
        assert!(TaskStatusFilter::All.matches_state(&TaskState::Cancelled));

        assert!(TaskStatusFilter::Active.matches_state(&TaskState::Queued));
        assert!(TaskStatusFilter::Active.matches_state(&TaskState::Running));
        assert!(!TaskStatusFilter::Active.matches_state(&TaskState::Done));
        assert!(!TaskStatusFilter::Active.matches_state(&TaskState::Failed));
        assert!(!TaskStatusFilter::Active.matches_state(&TaskState::Cancelled));

        assert!(!TaskStatusFilter::Failed.matches_state(&TaskState::Queued));
        assert!(!TaskStatusFilter::Failed.matches_state(&TaskState::Running));
        assert!(!TaskStatusFilter::Failed.matches_state(&TaskState::Done));
        assert!(TaskStatusFilter::Failed.matches_state(&TaskState::Failed));
        assert!(!TaskStatusFilter::Failed.matches_state(&TaskState::Cancelled));
    }

    #[test]
    fn active_transfer_status_matches_running_and_queued_only() {
        assert!(is_active_transfer_status("running"));
        assert!(is_active_transfer_status("queued"));
        assert!(!is_active_transfer_status("done"));
        assert!(!is_active_transfer_status("failed"));
        assert!(!is_active_transfer_status("cancelled"));
    }

    #[test]
    fn auto_refresh_interval_is_1500ms() {
        assert_eq!(AUTO_REFRESH_INTERVAL, Duration::from_millis(1500));
    }
}
