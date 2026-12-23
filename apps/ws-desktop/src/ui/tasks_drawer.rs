//! Independent `任务与传输` (`860x580`) OS window contents for async tasks and file transfers.

use egui::{Align, Frame, Layout, Margin, RichText, Stroke, Ui};
use egui_extras::{Column, TableBuilder};

use crate::backend::{PendingResult, TaskPage, TaskState, TaskStatus};
use crate::ui::components::{
    code_block, format_bytes, paint_table_header_bg, secondary_button, status_badge, underline_tab,
    BadgeTone,
};
use crate::ui::state::{DesktopAppState, TasksDrawerTab, ToolWindowKind, UiEvent};

#[derive(Default)]
struct TasksDrawerState {
    selected_task_id: Option<String>,
    current_page: usize,
    loaded_page: Option<TaskPage>,
    pending_page: Option<PendingResult<TaskPage>>,
    pending_cancel_task: Option<PendingResult<()>>,
    pending_evict: Option<PendingResult<usize>>,
    pending_cancel_transfer: Option<PendingResult<()>>,
}

pub fn render_window_contents(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut drawer_state = std::mem::take(
        state
            .pages_store
            .get_or_default::<TasksDrawerState>("_tasks_drawer"),
    );

    poll_drawer_pending(state, &mut drawer_state);

    let palette = state.palette();

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 28.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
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
                if underline_tab(ui, &palette, &label, state.tasks_drawer_tab == tab).clicked() {
                    state.tasks_drawer_tab = tab;
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if secondary_button(ui, &palette, "关闭").clicked() {
                    state.emit_event(UiEvent::CloseToolWindow(ToolWindowKind::Tasks));
                }
                ui.add_enabled_ui(
                    !state.tasks.is_empty() && drawer_state.pending_evict.is_none(),
                    |ui| {
                        if secondary_button(ui, &palette, "清理过期").clicked() {
                            drawer_state.pending_evict = Some(state.backend.evict_tasks());
                        }
                    },
                );
                if secondary_button(ui, &palette, "刷新").clicked() {
                    state.pending_tasks = Some(state.backend.list_tasks());
                    state.pending_transfers = Some(state.backend.list_transfers());
                }
            });
        },
    );

    ui.separator();

    match state.tasks_drawer_tab {
        TasksDrawerTab::Tasks => render_tasks_tab(ui, state, &mut drawer_state),
        TasksDrawerTab::Transfers => render_transfers_tab(ui, state, &mut drawer_state),
    }

    *state
        .pages_store
        .get_or_default::<TasksDrawerState>("_tasks_drawer") = drawer_state;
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

fn render_tasks_tab(ui: &mut Ui, state: &mut DesktopAppState, ds: &mut TasksDrawerState) {
    let palette = state.palette();
    let tasks_snapshot = state.tasks.clone();

    let list_max_h = if ds.loaded_page.is_some() {
        (ui.available_height() * 0.48).max(160.0)
    } else {
        (ui.available_height() - 4.0).max(180.0)
    };

    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.push_id("tasks_drawer_table_wrap", |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                TableBuilder::new(ui)
                    .id_salt("tasks_drawer_task_table")
                    .striped(true)
                    .resizable(true)
                    .min_scrolled_height(if tasks_snapshot.is_empty() {
                        34.0
                    } else {
                        list_max_h
                    })
                    .max_scroll_height(list_max_h)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .column(Column::initial(130.0).at_least(96.0))
                    .column(Column::exact(76.0))
                    .column(Column::initial(150.0).at_least(110.0))
                    .column(Column::remainder().at_least(140.0))
                    .column(Column::exact(126.0))
                    .header(30.0, |mut header| {
                        for label in ["任务类型", "状态", "进度", "摘要 / 详情", "操作"]
                        {
                            header.col(|ui| {
                                paint_table_header_bg(ui, &palette);
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(label)
                                        .size(12.0)
                                        .strong()
                                        .color(palette.text_primary),
                                );
                            });
                        }
                    })
                    .body(|mut body| {
                        for task in &tasks_snapshot {
                            let selected = ds.selected_task_id.as_deref() == Some(&task.id);
                            body.row(28.0, |mut row| {
                                row.set_selected(selected);
                                row.col(|ui| {
                                    ui.add_space(4.0);
                                    if ui
                                        .selectable_label(
                                            selected,
                                            RichText::new(&task.kind).strong(),
                                        )
                                        .clicked()
                                    {
                                        ds.selected_task_id = Some(task.id.clone());
                                        ds.current_page = 0;
                                        ds.pending_page =
                                            Some(state.backend.get_task_page(&task.id, 0));
                                    }
                                });
                                row.col(|ui| {
                                    let (st_label, st_tone) = task_badge(task);
                                    status_badge(ui, &palette, st_label, st_tone);
                                });
                                row.col(|ui| {
                                    if let Some(total) = task.progress_total {
                                        if total > 0 {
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
                                                    .desired_height(14.0),
                                            );
                                        }
                                    } else if matches!(task.state, TaskState::Running) {
                                        ui.add(
                                            egui::ProgressBar::new(0.5)
                                                .animate(true)
                                                .text(format!("{} 运行中", task.progress_done))
                                                .desired_height(14.0),
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new("-").size(12.0).color(palette.text_muted),
                                        );
                                    }
                                });
                                row.col(|ui| {
                                    if let Some(err) = &task.error {
                                        ui.label(
                                            RichText::new(err)
                                                .size(11.5)
                                                .color(BadgeTone::Danger.colors(&palette).1),
                                        )
                                        .on_hover_text(err);
                                    } else if !task.message.is_empty() {
                                        ui.label(
                                            RichText::new(&task.message)
                                                .size(12.0)
                                                .color(palette.text_muted),
                                        )
                                        .on_hover_text(&task.message);
                                    } else {
                                        ui.label(
                                            RichText::new(&task.id)
                                                .size(11.5)
                                                .monospace()
                                                .color(palette.text_muted),
                                        );
                                    }
                                });
                                row.col(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if ui.small_button("查看输出").clicked() {
                                            ds.selected_task_id = Some(task.id.clone());
                                            ds.current_page = 0;
                                            ds.pending_page =
                                                Some(state.backend.get_task_page(&task.id, 0));
                                        }
                                        if matches!(
                                            task.state,
                                            TaskState::Running | TaskState::Queued
                                        ) && ui.small_button("取消").clicked()
                                            && ds.pending_cancel_task.is_none()
                                        {
                                            ds.pending_cancel_task =
                                                Some(state.backend.cancel_task(&task.id));
                                        }
                                    });
                                });
                            });
                        }
                    });
            });
            if tasks_snapshot.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("暂无异步任务，后台插件或长任务进度将在此展示。")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                });
                ui.add_space(6.0);
            }
        });

    if let Some(page) = ds.loaded_page.clone() {
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 24.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                let total_pages = page.pages.max(1);
                ui.label(
                    RichText::new(format!("分页输出 {}/{}", page.page + 1, total_pages))
                        .size(12.5)
                        .strong(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("关闭").clicked() {
                        ds.loaded_page = None;
                        ds.selected_task_id = None;
                        return;
                    }
                    if ui
                        .add_enabled(
                            page.page + 1 < total_pages && ds.pending_page.is_none(),
                            egui::Button::new("下一页").small(),
                        )
                        .clicked()
                    {
                        ds.pending_page =
                            Some(state.backend.get_task_page(&page.id, page.page + 1));
                    }
                    if ui
                        .add_enabled(
                            page.page > 0 && ds.pending_page.is_none(),
                            egui::Button::new("上一页").small(),
                        )
                        .clicked()
                    {
                        ds.pending_page =
                            Some(state.backend.get_task_page(&page.id, page.page - 1));
                    }
                });
            },
        );
        let content = if page.content.is_empty() {
            "(无输出)"
        } else {
            page.content.as_str()
        };
        code_block(
            ui,
            &palette,
            "drawer_task_page_output",
            Some(&format!("任务 {}", &page.id[..page.id.len().min(8)])),
            content,
            (ui.available_height() - 10.0).max(140.0),
        );
    }
}

fn render_transfers_tab(ui: &mut Ui, state: &mut DesktopAppState, ds: &mut TasksDrawerState) {
    let palette = state.palette();
    let transfers = state.transfers.clone();

    let table_h = (ui.available_height() - 4.0).max(180.0);
    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.push_id("tasks_drawer_transfers_wrap", |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                TableBuilder::new(ui)
                    .id_salt("tasks_drawer_transfers_table")
                    .striped(true)
                    .resizable(true)
                    .min_scrolled_height(if transfers.is_empty() { 34.0 } else { table_h })
                    .max_scroll_height(table_h)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .column(Column::exact(64.0))
                    .column(Column::initial(150.0).at_least(100.0))
                    .column(Column::remainder().at_least(140.0))
                    .column(Column::exact(76.0))
                    .column(Column::initial(170.0).at_least(120.0))
                    .column(Column::exact(64.0))
                    .header(30.0, |mut header| {
                        for label in ["方向", "文件名", "远端路径", "状态", "进度", "操作"]
                        {
                            header.col(|ui| {
                                paint_table_header_bg(ui, &palette);
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(label)
                                        .size(12.0)
                                        .strong()
                                        .color(palette.text_primary),
                                );
                            });
                        }
                    })
                    .body(|mut body| {
                        for rec in &transfers {
                            body.row(28.0, |mut row| {
                                row.col(|ui| {
                                    ui.add_space(4.0);
                                    let (dir_label, dir_tone) = if rec.direction == "upload" {
                                        ("上传", BadgeTone::Info)
                                    } else {
                                        ("下载", BadgeTone::Success)
                                    };
                                    status_badge(ui, &palette, dir_label, dir_tone);
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(&rec.local_name)
                                            .strong()
                                            .color(palette.text_primary),
                                    )
                                    .on_hover_text(&rec.local_name);
                                });
                                row.col(|ui| {
                                    ui.label(
                                        RichText::new(&rec.remote_path)
                                            .size(11.5)
                                            .monospace()
                                            .color(palette.text_muted),
                                    )
                                    .on_hover_text(&rec.remote_path);
                                });
                                row.col(|ui| {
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
                                    let pb = ui.add(
                                        egui::ProgressBar::new(frac)
                                            .text(progress_text)
                                            .desired_height(14.0),
                                    );
                                    if let Some(err) = &rec.error {
                                        pb.on_hover_text(err);
                                    }
                                });
                                row.col(|ui| {
                                    if matches!(rec.status.as_str(), "running" | "queued")
                                        && ui.small_button("停止").clicked()
                                        && ds.pending_cancel_transfer.is_none()
                                    {
                                        ds.pending_cancel_transfer =
                                            Some(state.backend.cancel_transfer(&rec.id));
                                    }
                                });
                            });
                        }
                    });
            });
            if transfers.is_empty() {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("暂无文件传输记录。")
                            .size(12.0)
                            .color(palette.text_muted),
                    );
                });
                ui.add_space(6.0);
            }
        });
}
