//! Independent `任务与传输` tool window contents (cpui port, phase-1 scope).
//!
//! Toolbar: two underline-style tabs with live counts + a refresh button.
//! Body: a simple table of async tasks or file transfers. The full egui
//! feature set (filter pills, output paging, cancel/evict actions, auto
//! refresh) lands in a follow-up batch.

use cpui::{TableColumn, Ui};

use crate::backend::{TaskState, TaskStatus};
use crate::ui::next::components::{vline, BadgeTone};
use crate::ui::next::state::{DesktopAppState, TasksDrawerTab};
use crate::ui::next::theme::{metrics, Palette};

/// Renders the whole Tasks tool window (toolbar + table body).
pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();

    // 1. 30px toolbar: tab switch + counts, right-aligned refresh.
    ui.column()
        .w_fill()
        .h(metrics::TOOLBAR_H)
        .bg(palette.bg_surface)
        .px(8)
        .children(|ui| {
            ui.row().w_fill().h_fill().gap(6).children(|ui| {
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
                    let active = state.tasks_drawer_tab == tab;
                    let mut btn = ui.button(label).small();
                    btn = if active { btn.primary() } else { btn.ghost() };
                    if btn.clicked() {
                        state.tasks_drawer_tab = tab;
                    }
                }

                vline(ui);

                match state.tasks_drawer_tab {
                    TasksDrawerTab::Tasks => {
                        let running = state
                            .tasks
                            .iter()
                            .filter(|t| is_active_task_state(&t.state))
                            .count();
                        if running > 0 {
                            ui.text(format_args!("进行中: {running}"))
                                .text_sm()
                                .text_color(palette.accent_text);
                        }
                    }
                    TasksDrawerTab::Transfers => {
                        let active = state
                            .transfers
                            .iter()
                            .filter(|r| is_active_transfer_status(r.status.as_str()))
                            .count();
                        if active > 0 {
                            ui.text(format_args!("传输中: {active}"))
                                .text_sm()
                                .text_color(palette.accent_text);
                        }
                    }
                }

                ui.row().justify_end().children(|ui| {
                    if ui.button("刷新").outline().small().clicked() {
                        state.request_refresh_all();
                    }
                });
            });
        });
    ui.column().w_fill().h(1.0).bg(palette.divider);

    // 2. Body table.
    ui.column()
        .fill()
        .bg(palette.bg_surface)
        .children(|ui| match state.tasks_drawer_tab {
            TasksDrawerTab::Tasks => render_tasks_tab(ui, &palette, state),
            TasksDrawerTab::Transfers => render_transfers_tab(ui, &palette, state),
        });
}

fn is_active_task_state(state: &TaskState) -> bool {
    matches!(state, TaskState::Queued | TaskState::Running)
}

fn is_active_transfer_status(status: &str) -> bool {
    matches!(status, "running" | "queued")
}

// ---------------------------------------------------------------------------
// Tasks tab
// ---------------------------------------------------------------------------

fn render_tasks_tab(ui: &mut Ui<'_>, palette: &Palette, state: &mut DesktopAppState) {
    let tasks: Vec<TaskStatus> = state.tasks.clone();

    if tasks.is_empty() {
        render_empty_hint(
            ui,
            palette,
            "暂无异步任务 — 执行耗时命令、扫描或插件任务时将自动显示在此",
        );
        return;
    }

    let columns = [
        TableColumn::new("任务类型").w(136.0),
        TableColumn::new("状态").w(96.0),
        TableColumn::new("进度").w(150.0),
        TableColumn::new("摘要 / 详情").w_fill(),
    ];

    ui.table(&columns, tasks.len())
        .row_height(metrics::TABLE_ROW_H)
        .h_fill()
        .show(|row, i| {
            let task = &tasks[i];

            // 任务类型
            row.text(task.kind.as_str())
                .font_semibold()
                .text_color(palette.text_primary)
                .truncate();

            // 状态
            let (st_label, st_tone) = task_badge(task);
            row.cell(|ui| {
                render_badge(ui, st_label, st_tone);
            });

            // 进度
            if let Some(total) = task.progress_total.filter(|&t| t > 0) {
                let frac = (task.progress_done as f32 / total as f32).clamp(0.0, 1.0);
                row.cell(|ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.progress(frac as f64).w(70);
                        ui.text(format_args!("{}/{}", task.progress_done, total))
                            .text_sm()
                            .mono()
                            .muted();
                    });
                });
            } else if matches!(task.state, TaskState::Running) {
                row.text(format_args!("{} 运行中", task.progress_done))
                    .text_sm()
                    .muted();
            } else {
                row.text("-").text_sm().muted();
            }

            // 摘要 / 详情
            let summary = if let Some(err) = &task.error {
                err.clone()
            } else if !task.message.is_empty() {
                task.message.clone()
            } else {
                task.id.clone()
            };
            let is_err = task.error.is_some();
            let is_id = task.error.is_none() && task.message.is_empty();
            let color = if is_err {
                palette.danger
            } else {
                palette.text_muted
            };
            row.cell(move |ui| {
                if is_id {
                    ui.text(summary)
                        .text_sm()
                        .mono()
                        .text_color(palette.text_muted)
                        .truncate();
                } else {
                    ui.text(summary).text_sm().text_color(color).truncate();
                }
            });
            row.tooltip(task.error.clone().unwrap_or_else(|| task.message.clone()));
        });
}

fn task_badge(task: &TaskStatus) -> (&'static str, BadgeTone) {
    match task.state {
        TaskState::Queued => ("排队", BadgeTone::Neutral),
        TaskState::Running => ("运行中", BadgeTone::Accent),
        TaskState::Done => ("完成", BadgeTone::Success),
        TaskState::Failed => ("失败", BadgeTone::Danger),
        TaskState::Cancelled => ("已取消", BadgeTone::Warning),
    }
}

// ---------------------------------------------------------------------------
// Transfers tab
// ---------------------------------------------------------------------------

fn render_transfers_tab(ui: &mut Ui<'_>, palette: &Palette, state: &mut DesktopAppState) {
    let transfers: Vec<crate::backend::FileTransferRecord> = state.transfers.clone();

    if transfers.is_empty() {
        render_empty_hint(ui, palette, "暂无文件传输记录");
        return;
    }

    let columns = [
        TableColumn::new("方向").w(72.0),
        TableColumn::new("文件名").w(170.0),
        TableColumn::new("远端路径").w_fill(),
        TableColumn::new("状态").w(96.0),
        TableColumn::new("进度").w(150.0),
    ];

    ui.table(&columns, transfers.len())
        .row_height(metrics::TABLE_ROW_H)
        .h_fill()
        .show(|row, i| {
            let rec = &transfers[i];

            // 方向
            let (dir_label, dir_tone) = if rec.direction == "upload" {
                ("上传", BadgeTone::Accent)
            } else {
                ("下载", BadgeTone::Success)
            };
            row.cell(|ui| {
                render_badge(ui, dir_label, dir_tone);
            });

            // 文件名
            row.text(rec.local_name.as_str())
                .font_semibold()
                .text_color(palette.text_primary)
                .truncate();
            row.tooltip(rec.local_name.as_str());

            // 远端路径
            row.text(rec.remote_path.as_str())
                .text_sm()
                .mono()
                .muted()
                .truncate();
            row.tooltip(rec.remote_path.as_str());

            // 状态
            let (st_label, st_tone) = match rec.status.as_str() {
                "done" => ("完成", BadgeTone::Success),
                "running" => ("传输中", BadgeTone::Accent),
                "queued" => ("排队", BadgeTone::Neutral),
                "failed" => ("失败", BadgeTone::Danger),
                "cancelled" => ("已取消", BadgeTone::Warning),
                other => (other, BadgeTone::Neutral),
            };
            {
                let status_txt = rec.status.clone();
                row.cell(move |ui| {
                    if st_label.is_empty() {
                        ui.text(status_txt).text_sm().muted();
                    } else {
                        render_badge(ui, st_label, st_tone);
                    }
                });
            }

            // 进度
            let frac = if rec.bytes_total > 0 {
                (rec.bytes_done as f32 / rec.bytes_total as f32).clamp(0.0, 1.0)
            } else if rec.status == "done" {
                1.0
            } else {
                0.0
            };
            row.cell(|ui| {
                ui.row().gap(6).items_center().children(|ui| {
                    ui.progress(frac as f64).w(70);
                    ui.text(format_args!(
                        "{} / {}",
                        format_bytes(rec.bytes_done),
                        format_bytes(rec.bytes_total)
                    ))
                    .text_sm()
                    .mono()
                    .muted();
                });
            });
        });
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn render_badge(ui: &mut Ui<'_>, label: &str, tone: BadgeTone) {
    match tone {
        BadgeTone::Neutral => {
            ui.badge(label);
        }
        BadgeTone::Success => {
            ui.badge(label).success();
        }
        BadgeTone::Warning => {
            ui.badge(label).warning();
        }
        BadgeTone::Danger => {
            ui.badge(label).danger();
        }
        BadgeTone::Accent => {
            ui.badge(label).primary();
        }
    }
}

fn render_empty_hint(ui: &mut Ui<'_>, palette: &Palette, text: &str) {
    ui.column().fill().children(|ui| {
        ui.row().fill().children(|ui| {
            ui.column()
                .fill()
                .items_center()
                .justify_center()
                .children(|ui| {
                    ui.text(text).text_sm().text_color(palette.text_muted);
                });
        });
    });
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
