//! Collapsible dark `#111317` `运行日志` panel + `24px` bottom status strip.

use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Vec2};

use crate::ui::components::{copy_to_clipboard, format_ts_datetime, truncate_middle, vline};
use crate::ui::state::{DesktopAppState, LogLevel, TasksDrawerTab, UiEvent};

pub fn render(ctx: &egui::Context, state: &mut DesktopAppState) {
    let palette = state.palette();
    let status_muted = Color32::from_rgb(0x94, 0xa3, 0xb8);

    egui::TopBottomPanel::bottom("bottom_status_bar")
        .frame(
            Frame::NONE
                .fill(palette.status_bg)
                .inner_margin(Margin::same(0)),
        )
        .show(ctx, |ui| {
            let panel_rect = ui.max_rect();
            ui.painter().line_segment(
                [panel_rect.left_top(), panel_rect.right_top()],
                Stroke::new(1.0_f32, palette.border_strong),
            );

            if state.log_panel_open {
                render_log_drawer(ui, state, &palette);
                let div_y = ui.cursor().top();
                ui.painter().line_segment(
                    [
                        egui::pos2(panel_rect.left(), div_y),
                        egui::pos2(panel_rect.right(), div_y),
                    ],
                    Stroke::new(1.0_f32, palette.border),
                );
            }

            // 24px bottom status strip
            Frame::NONE
                .fill(palette.status_bg)
                .inner_margin(Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 18.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;

                            let arrow = if state.log_panel_open { "▼" } else { "▲" };
                            let toggle_label = format!("{arrow} 日志 ({})", state.logs.len());
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(toggle_label)
                                            .size(11.5)
                                            .color(palette.status_fg),
                                    )
                                    .fill(if state.log_panel_open {
                                        Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 24)
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(3)),
                                )
                                .on_hover_text("展开/收起运行日志面板 (Ctrl+L)")
                                .clicked()
                            {
                                state.log_panel_open = !state.log_panel_open;
                            }

                            vline(ui, &palette);

                            let total_shells = state
                                .health
                                .as_ref()
                                .map(|h| h.shells_count)
                                .unwrap_or(state.shells.len());
                            let online = state.online_shell_count();
                            let open_windows = state.open_target_count();

                            let dot_color = if online > 0 {
                                Color32::from_rgb(0x4a, 0xde, 0x80)
                            } else {
                                status_muted
                            };
                            let (dot_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                            ui.painter()
                                .circle_filled(dot_rect.center(), 3.2, dot_color);

                            ui.label(
                                RichText::new(format!(
                                    "目标: {total_shells}  在线: {online}  已开窗: {open_windows}"
                                ))
                                .size(11.5)
                                .color(palette.status_fg),
                            );

                            vline(ui, &palette);

                            let running_tasks = state.running_task_count();
                            let task_color = if running_tasks > 0 {
                                Color32::from_rgb(0x60, 0xa5, 0xfa)
                            } else {
                                palette.status_fg
                            };
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(format!("任务: {running_tasks}"))
                                            .size(11.5)
                                            .color(task_color),
                                    )
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_text("点击打开任务与传输窗口 (Ctrl+Shift+T)")
                                .clicked()
                            {
                                state.emit_event(UiEvent::OpenTasksDrawer {
                                    tab: TasksDrawerTab::Tasks,
                                });
                            }

                            vline(ui, &palette);

                            let db_path = state.backend.db_path().display().to_string();
                            let short_db = truncate_middle(&db_path, 52);
                            ui.label(RichText::new("数据库:").size(11.5).color(status_muted));
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new(&short_db)
                                            .size(11.5)
                                            .monospace()
                                            .color(palette.status_fg),
                                    )
                                    .sense(egui::Sense::click()),
                                )
                                .on_hover_text(format!("{db_path}\n点击复制路径"))
                                .clicked()
                            {
                                copy_to_clipboard(ui.ctx(), &db_path);
                                state.toast_info("已复制数据库路径");
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new("快捷键 (?)")
                                                .size(11.5)
                                                .color(status_muted),
                                        )
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text("查看快捷键说明")
                                    .clicked()
                                {
                                    state.emit_event(UiEvent::OpenShortcutsModal);
                                }

                                vline(ui, &palette);

                                if let (Some(label), Some(ms)) =
                                    (&state.last_op_label, state.last_op_duration_ms)
                                {
                                    ui.label(
                                        RichText::new(format!("耗时: {label} {ms} ms"))
                                            .size(11.5)
                                            .color(status_muted),
                                    );
                                } else {
                                    ui.label(RichText::new("就绪").size(11.5).color(status_muted));
                                }
                            });
                        },
                    );
                });
        });
}

fn render_log_drawer(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    palette: &crate::ui::theme::Palette,
) {
    let warn_count = state
        .logs
        .iter()
        .filter(|l| l.level == LogLevel::Warn)
        .count();
    let err_count = state
        .logs
        .iter()
        .filter(|l| l.level == LogLevel::Error)
        .count();

    Frame::NONE
        .fill(palette.bg_elevated)
        .inner_margin(Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 22.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new("运行日志")
                            .size(12.0)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.label(
                        RichText::new(format!("({})", state.logs.len()))
                            .size(11.5)
                            .color(palette.text_muted),
                    );
                    vline(ui, palette);

                    let filters = [
                        (None, "全部".to_string()),
                        (Some(LogLevel::Info), "信息".to_string()),
                        (
                            Some(LogLevel::Warn),
                            if warn_count > 0 {
                                format!("警告 ({warn_count})")
                            } else {
                                "警告".to_string()
                            },
                        ),
                        (
                            Some(LogLevel::Error),
                            if err_count > 0 {
                                format!("错误 ({err_count})")
                            } else {
                                "错误".to_string()
                            },
                        ),
                    ];

                    for (filter, label) in filters {
                        let active = state.log_level_filter == filter;
                        let fill = if active {
                            palette.bg_selected
                        } else {
                            Color32::TRANSPARENT
                        };
                        let stroke = if active {
                            Stroke::new(1.0_f32, palette.accent)
                        } else {
                            Stroke::NONE
                        };
                        let fg = if active {
                            palette.text_primary
                        } else {
                            palette.text_muted
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(label).size(11.5).color(fg))
                                    .fill(fill)
                                    .stroke(stroke)
                                    .corner_radius(CornerRadius::same(3))
                                    .min_size(Vec2::new(0.0, 19.0)),
                            )
                            .clicked()
                        {
                            state.log_level_filter = filter;
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("收起").size(11.5).color(palette.text_primary),
                                )
                                .min_size(Vec2::new(0.0, 19.0)),
                            )
                            .clicked()
                        {
                            state.log_panel_open = false;
                        }
                        if ui
                            .add_enabled(
                                !state.logs.is_empty(),
                                egui::Button::new(
                                    RichText::new("清空").size(11.5).color(palette.text_primary),
                                )
                                .min_size(Vec2::new(0.0, 19.0)),
                            )
                            .clicked()
                        {
                            state.logs.clear();
                        }
                        if ui
                            .add_enabled(
                                !state.logs.is_empty(),
                                egui::Button::new(
                                    RichText::new("复制").size(11.5).color(palette.text_primary),
                                )
                                .min_size(Vec2::new(0.0, 19.0)),
                            )
                            .clicked()
                        {
                            let text = state
                                .logs
                                .iter()
                                .filter(|l| {
                                    state.log_level_filter.map(|f| l.level == f).unwrap_or(true)
                                })
                                .map(|l| {
                                    format!(
                                        "[{}] [{}] {}",
                                        format_ts_datetime(l.ts_ms),
                                        l.level.as_str(),
                                        l.message
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("\n");
                            copy_to_clipboard(ui.ctx(), &text);
                            state.toast_info("已复制运行日志");
                        }
                    });
                },
            );
        });

    let sep_rect = ui.max_rect();
    let sep_y = ui.cursor().top();
    ui.painter().line_segment(
        [
            egui::pos2(sep_rect.left(), sep_y),
            egui::pos2(sep_rect.right(), sep_y),
        ],
        Stroke::new(1.0_f32, palette.divider),
    );

    // Console palette (#111317 / #E4E4E7)
    let log_bg = Color32::from_rgb(0x11, 0x13, 0x17);
    let log_fg = Color32::from_rgb(0xe4, 0xe4, 0xe7);
    let log_ts = Color32::from_rgb(0x94, 0xa3, 0xb8);

    Frame::NONE
        .fill(log_bg)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            let matching: Vec<_> = state
                .logs
                .iter()
                .filter(|l| state.log_level_filter.map(|f| l.level == f).unwrap_or(true))
                .collect();

            egui::ScrollArea::vertical()
                .id_salt("bottom_log_scroll")
                .min_scrolled_height(132.0)
                .max_height(132.0)
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if matching.is_empty() {
                        ui.label(
                            RichText::new("等待操作事件与服务端任务日志...")
                                .size(12.0)
                                .monospace()
                                .color(log_ts),
                        );
                        return;
                    }
                    for line in matching {
                        let level_color = match line.level {
                            LogLevel::Info => Color32::from_rgb(0x60, 0xa5, 0xfa),
                            LogLevel::Warn => Color32::from_rgb(0xfb, 0xbf, 0x24),
                            LogLevel::Error => Color32::from_rgb(0xf8, 0x71, 0x71),
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("[{}]", format_ts_datetime(line.ts_ms)))
                                    .size(11.5)
                                    .monospace()
                                    .color(log_ts),
                            );
                            ui.label(
                                RichText::new(format!("[{}]", line.level.as_str()))
                                    .size(11.5)
                                    .strong()
                                    .color(level_color),
                            );
                            ui.label(
                                RichText::new(&line.message)
                                    .size(12.0)
                                    .monospace()
                                    .color(log_fg),
                            );
                        });
                    }
                });
        });
}
