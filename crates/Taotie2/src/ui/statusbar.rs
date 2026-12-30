//! Collapsible resizable/searchable `运行日志` drawer + `24px` bottom status strip.

use egui::{
    text::LayoutJob, AboveOrBelow, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout,
    Margin, PopupCloseBehavior, Rect, RichText, Stroke, TextFormat, Vec2,
};

use crate::ui::components::{
    copy_to_clipboard, format_ts_datetime, hline, icon_button, truncate_middle, IconKind,
};
use crate::ui::state::{
    DesktopAppState, LogLevel, TargetConnState, TasksDrawerTab, ToolWindowKind, UiEvent, UiLogLine,
    LOG_PANEL_DEFAULT_HEIGHT,
};
use crate::ui::theme::{self, metrics, Palette};

const LOG_RESIZE_HANDLE_H: f32 = 4.0;
const STATUS_ROW_H: f32 = 18.0;

#[derive(Debug, Clone, Copy)]
pub(crate) struct StatusBarTokens {
    pub bg: egui::Color32,
    pub fg: egui::Color32,
    pub muted: egui::Color32,
    pub divider: egui::Color32,
    pub hover_bg: egui::Color32,
    pub ok: egui::Color32,
    pub warn: egui::Color32,
    pub err: egui::Color32,
    pub accent: egui::Color32,
}

pub(crate) fn status_tokens(palette: &Palette) -> StatusBarTokens {
    StatusBarTokens {
        bg: palette.status_bg,
        fg: palette.status_fg,
        muted: palette.text_muted,
        divider: if palette.mode.is_dark() {
            palette.border
        } else {
            palette.border_strong
        },
        hover_bg: palette.bg_hover,
        ok: palette.success,
        warn: palette.warning,
        err: palette.danger,
        accent: palette.accent_text,
    }
}

pub(crate) fn status_vline(ui: &mut egui::Ui, color: egui::Color32) {
    let h = (ui.available_height() - 4.0).clamp(10.0, 14.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, h), egui::Sense::hover());
    ui.painter().line_segment(
        [
            egui::pos2(rect.center().x, rect.top()),
            egui::pos2(rect.center().x, rect.bottom()),
        ],
        Stroke::new(metrics::STROKE_UI, color),
    );
}

pub fn render(ctx: &egui::Context, state: &mut DesktopAppState) {
    let palette = state.palette();
    let tokens = status_tokens(&palette);

    egui::TopBottomPanel::bottom("bottom_status_bar")
        .frame(Frame::NONE.fill(tokens.bg).inner_margin(Margin::same(0)))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            if state.log_panel_open {
                render_log_drawer(ui, state, &palette);
            }

            // 24px bottom status strip (3px top + 18px row + 3px bottom)
            let strip_resp = Frame::NONE
                .fill(tokens.bg)
                .inner_margin(Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), STATUS_ROW_H),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;

                            render_log_toggle_button(ui, state, &tokens, &palette);

                            status_vline(ui, tokens.divider);

                            let total_shells = state
                                .health
                                .as_ref()
                                .map(|h| h.shells_count)
                                .unwrap_or(state.shells.len());
                            let online = state.online_shell_count();

                            let dot_color = if online > 0 { tokens.ok } else { tokens.muted };
                            let (dot_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                            ui.painter()
                                .circle_filled(dot_rect.center(), 3.2, dot_color);

                            ui.label(
                                RichText::new(format!("目标: {total_shells}  在线: {online}"))
                                    .size(metrics::FONT_SM)
                                    .color(tokens.fg),
                            );

                            render_open_windows_menu(ui, state, &tokens, &palette);

                            status_vline(ui, tokens.divider);

                            let running_tasks = state.running_task_count();
                            let task_color = if running_tasks > 0 {
                                tokens.accent
                            } else {
                                tokens.fg
                            };
                            if status_item_button(
                                ui,
                                format!("任务: {running_tasks}"),
                                FontId::proportional(metrics::FONT_SM),
                                task_color,
                                false,
                                &tokens,
                                &palette,
                            )
                            .on_hover_text("点击打开任务与传输窗口 (Ctrl+Shift+T)")
                            .clicked()
                            {
                                state.emit_event(UiEvent::OpenTasksDrawer {
                                    tab: TasksDrawerTab::Tasks,
                                });
                            }

                            status_vline(ui, tokens.divider);

                            let (db_path, db_name) = {
                                let p = state.backend.db_path();
                                let full = p.display().to_string();
                                let name = p
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .filter(|n| !n.is_empty())
                                    .map(|n| truncate_middle(n, 28))
                                    .unwrap_or_else(|| truncate_middle(&full, 28));
                                (full, name)
                            };
                            if status_item_button(
                                ui,
                                format!("DB: {db_name}"),
                                FontId::monospace(metrics::FONT_SM),
                                tokens.fg,
                                false,
                                &tokens,
                                &palette,
                            )
                            .on_hover_text(format!("{db_path}\n点击复制路径"))
                            .clicked()
                            {
                                copy_to_clipboard(ui.ctx(), &db_path);
                                state.toast_info("已复制数据库路径");
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if status_item_button(
                                    ui,
                                    "快捷键 (?)",
                                    FontId::proportional(metrics::FONT_SM),
                                    tokens.muted,
                                    false,
                                    &tokens,
                                    &palette,
                                )
                                .on_hover_text("查看快捷键说明 (F1 / ?)")
                                .clicked()
                                {
                                    state.emit_event(UiEvent::OpenShortcutsModal);
                                }

                                status_vline(ui, tokens.divider);

                                if let (Some(label), Some(ms)) =
                                    (&state.last_op_label, state.last_op_duration_ms)
                                {
                                    ui.label(
                                        RichText::new(format!("耗时: {label} {ms} ms"))
                                            .font(FontId::monospace(metrics::FONT_SM))
                                            .color(tokens.muted),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("就绪")
                                            .font(FontId::monospace(metrics::FONT_SM))
                                            .color(tokens.muted),
                                    );
                                }
                            });
                        },
                    );
                });

            let strip_rect = strip_resp.response.rect;
            let top_border_color = if state.log_panel_open {
                palette.border
            } else {
                palette.border_strong
            };
            ui.painter().line_segment(
                [strip_rect.left_top(), strip_rect.right_top()],
                Stroke::new(metrics::STROKE_UI, top_border_color),
            );
        });
}

fn status_item_button(
    ui: &mut egui::Ui,
    text: impl Into<String>,
    font: FontId,
    fg: Color32,
    active: bool,
    tokens: &StatusBarTokens,
    palette: &Palette,
) -> egui::Response {
    let text = text.into();
    let galley = ui.fonts(|f| f.layout_no_wrap(text, font, fg));
    let pad_x = 5.0;
    let size = Vec2::new(galley.size().x + pad_x * 2.0, STATUS_ROW_H);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if active {
            palette.bg_selected
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(metrics::RADIUS_CTRL), bg);
        }
        let text_pos = egui::pos2(rect.left() + pad_x, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn render_log_toggle_button(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    tokens: &StatusBarTokens,
    palette: &Palette,
) {
    let arrow = if state.log_panel_open { "▼" } else { "▲" };
    let main_text = format!("{arrow} 日志 ({})", state.logs.len());
    let unread = state.unread_error_logs;
    let show_unread = !state.log_panel_open && unread > 0;

    let main_galley = ui
        .fonts(|f| f.layout_no_wrap(main_text, FontId::proportional(metrics::FONT_SM), tokens.fg));
    let unread_galley = if show_unread {
        let unread_font = theme::semibold_font_for(ui, metrics::FONT_SM);
        Some(ui.fonts(|f| f.layout_no_wrap(format!("({unread})"), unread_font, tokens.err)))
    } else {
        None
    };

    let pad_x = 5.0;
    let dot_diameter = 6.0;
    let extra_w = match &unread_galley {
        Some(g) => 5.0 + dot_diameter + 3.0 + g.size().x,
        None => 0.0,
    };
    let size = Vec2::new(pad_x + main_galley.size().x + extra_w + pad_x, STATUS_ROW_H);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if state.log_panel_open {
            palette.bg_selected
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(metrics::RADIUS_CTRL), bg);
        }
        let main_w = main_galley.size().x;
        let main_pos = egui::pos2(
            rect.left() + pad_x,
            rect.center().y - main_galley.size().y * 0.5,
        );
        ui.painter().galley(main_pos, main_galley, tokens.fg);

        if let Some(ug) = unread_galley {
            let dot_r = dot_diameter * 0.5;
            let dot_cx = rect.left() + pad_x + main_w + 5.0 + dot_r;
            ui.painter()
                .circle_filled(egui::pos2(dot_cx, rect.center().y), dot_r, tokens.err);
            let ug_pos = egui::pos2(dot_cx + dot_r + 3.0, rect.center().y - ug.size().y * 0.5);
            ui.painter().galley(ug_pos, ug, tokens.err);
        }
    }

    let tooltip = if show_unread {
        format!("展开运行日志面板 (Ctrl+L) — {unread} 条未读错误")
    } else {
        "展开/收起运行日志面板 (Ctrl+L)".to_string()
    };
    if resp
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
        .clicked()
    {
        state.toggle_log_panel();
    }
}

fn render_open_windows_menu(
    ui: &mut egui::Ui,
    state: &mut DesktopAppState,
    tokens: &StatusBarTokens,
    palette: &Palette,
) {
    let open_total = state.open_window_total();
    let popup_id = ui.make_persistent_id("status_open_windows_popup");
    let popup_open = ui.memory(|m| m.is_popup_open(popup_id));
    let fg = if open_total > 0 {
        tokens.accent
    } else {
        tokens.fg
    };
    let btn_resp = status_item_button(
        ui,
        format!("已开窗: {open_total}"),
        FontId::proportional(metrics::FONT_SM),
        fg,
        popup_open,
        tokens,
        palette,
    )
    .on_hover_text("查看与管理已打开的目标窗口和工具窗口");

    if btn_resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }

    egui::popup_above_or_below_widget(
        ui,
        popup_id,
        &btn_resp,
        AboveOrBelow::Above,
        PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(280.0);
            ui.set_max_width(340.0);
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);

            let target_ids = state.ordered_open_target_ids();
            let mut tool_windows: Vec<(usize, ToolWindowKind)> = state
                .open_tool_windows
                .iter()
                .map(|(&kind, win)| (win.cascade_index, kind))
                .collect();
            tool_windows.sort_unstable_by_key(|&(idx, kind)| (idx, kind));

            if target_ids.is_empty() && tool_windows.is_empty() {
                ui.label(
                    RichText::new("当前没有已打开的目标窗口或工具窗口")
                        .size(metrics::FONT_SM)
                        .color(palette.text_muted),
                );
                return;
            }

            let mut emit_events: Vec<UiEvent> = Vec::new();
            let mut close_popup = false;

            egui::ScrollArea::vertical()
                .id_salt("status_open_windows_scroll")
                .max_height(220.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if !target_ids.is_empty() {
                        ui.label(
                            RichText::new(format!("目标窗口 ({})", target_ids.len()))
                                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_muted),
                        );

                        for shell_id in &target_ids {
                            let display_name = state
                                .find_shell(shell_id)
                                .map(|s| {
                                    let remark = s.remark.trim();
                                    if !remark.is_empty() {
                                        remark.to_string()
                                    } else {
                                        s.url.clone()
                                    }
                                })
                                .unwrap_or_else(|| truncate_middle(shell_id, 14));
                            let tab_label = state
                                .open_target_windows
                                .get(shell_id)
                                .map(|w| w.active_tab.label())
                                .unwrap_or("");
                            let conn_state = state
                                .shell_states
                                .get(shell_id)
                                .cloned()
                                .unwrap_or_default();

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let row_w = (ui.available_width() - 24.0).max(160.0);
                                let (row_rect, row_resp) = ui.allocate_exact_size(
                                    Vec2::new(row_w, 22.0),
                                    egui::Sense::click(),
                                );
                                if ui.is_rect_visible(row_rect) {
                                    if row_resp.hovered() {
                                        ui.painter().rect_filled(
                                            row_rect,
                                            CornerRadius::same(metrics::RADIUS_CTRL),
                                            palette.bg_hover,
                                        );
                                    }
                                    let clip = row_rect.shrink2(Vec2::new(4.0, 0.0));
                                    let p = ui.painter().with_clip_rect(clip);
                                    let dot_center =
                                        egui::pos2(clip.left() + 5.0, row_rect.center().y);
                                    paint_conn_dot(&p, dot_center, 3.0, &conn_state, palette);

                                    let name_galley = ui.fonts(|f| {
                                        f.layout_no_wrap(
                                            truncate_middle(&display_name, 22),
                                            FontId::proportional(metrics::FONT_SM),
                                            palette.text_primary,
                                        )
                                    });
                                    let name_x = dot_center.x + 8.0;
                                    let name_w = name_galley.size().x;
                                    p.galley(
                                        egui::pos2(
                                            name_x,
                                            row_rect.center().y - name_galley.size().y * 0.5,
                                        ),
                                        name_galley,
                                        palette.text_primary,
                                    );

                                    if !tab_label.is_empty() {
                                        let tab_galley = ui.fonts(|f| {
                                            f.layout_no_wrap(
                                                format!("· {tab_label}"),
                                                FontId::proportional(metrics::FONT_SM),
                                                palette.text_muted,
                                            )
                                        });
                                        p.galley(
                                            egui::pos2(
                                                name_x + name_w + 5.0,
                                                row_rect.center().y - tab_galley.size().y * 0.5,
                                            ),
                                            tab_galley,
                                            palette.text_muted,
                                        );
                                    }
                                }
                                if row_resp
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(format!("聚焦目标窗口: {display_name}"))
                                    .clicked()
                                {
                                    emit_events.push(UiEvent::FocusTargetWindow(shell_id.clone()));
                                    close_popup = true;
                                }

                                if popup_close_icon_button(ui, palette, "关闭此目标窗口").clicked()
                                {
                                    emit_events.push(UiEvent::CloseTargetWindow(shell_id.clone()));
                                    if open_total <= 1 {
                                        close_popup = true;
                                    }
                                }
                            });
                        }
                    }

                    if !tool_windows.is_empty() {
                        if !target_ids.is_empty() {
                            hline(ui, palette);
                        }
                        ui.label(
                            RichText::new(format!("工具窗口 ({})", tool_windows.len()))
                                .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                .color(palette.text_muted),
                        );

                        for (_, kind) in &tool_windows {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let row_w = (ui.available_width() - 24.0).max(160.0);
                                let (row_rect, row_resp) = ui.allocate_exact_size(
                                    Vec2::new(row_w, 22.0),
                                    egui::Sense::click(),
                                );
                                if ui.is_rect_visible(row_rect) {
                                    if row_resp.hovered() {
                                        ui.painter().rect_filled(
                                            row_rect,
                                            CornerRadius::same(metrics::RADIUS_CTRL),
                                            palette.bg_hover,
                                        );
                                    }
                                    let clip = row_rect.shrink2(Vec2::new(6.0, 0.0));
                                    let p = ui.painter().with_clip_rect(clip);
                                    let title_galley = ui.fonts(|f| {
                                        f.layout_no_wrap(
                                            kind.title().to_string(),
                                            FontId::proportional(metrics::FONT_SM),
                                            palette.text_primary,
                                        )
                                    });
                                    p.galley(
                                        egui::pos2(
                                            clip.left(),
                                            row_rect.center().y - title_galley.size().y * 0.5,
                                        ),
                                        title_galley,
                                        palette.text_primary,
                                    );
                                }
                                if row_resp
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(format!("聚焦工具窗口: {}", kind.title()))
                                    .clicked()
                                {
                                    emit_events.push(UiEvent::OpenTool(*kind));
                                    close_popup = true;
                                }

                                if popup_close_icon_button(ui, palette, "关闭此工具窗口").clicked()
                                {
                                    emit_events.push(UiEvent::CloseToolWindow(*kind));
                                    if open_total <= 1 {
                                        close_popup = true;
                                    }
                                }
                            });
                        }
                    }
                });

            hline(ui, palette);

            if !target_ids.is_empty()
                && popup_action_row(ui, palette, "关闭全部目标窗口", palette.danger).clicked()
            {
                emit_events.push(UiEvent::CloseAllTargetWindows);
                close_popup = true;
            }
            if !tool_windows.is_empty()
                && popup_action_row(ui, palette, "关闭全部工具窗口", palette.danger).clicked()
            {
                emit_events.push(UiEvent::CloseAllToolWindows);
                close_popup = true;
            }

            for ev in emit_events {
                state.emit_event(ev);
            }
            if close_popup {
                ui.memory_mut(|m| m.close_popup());
            }
        },
    );
}

fn paint_conn_dot(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    conn_state: &TargetConnState,
    palette: &Palette,
) {
    match conn_state {
        TargetConnState::Online { .. } => {
            painter.circle_filled(center, radius, palette.success);
        }
        TargetConnState::Testing => {
            painter.circle_filled(center, radius, palette.warning);
        }
        TargetConnState::Offline { .. } => {
            painter.circle_filled(center, radius, palette.danger);
        }
        TargetConnState::Unknown => {
            let ring_r = (radius - metrics::STROKE_ICON * 0.35).max(1.0);
            painter.circle_stroke(
                center,
                ring_r,
                Stroke::new(metrics::STROKE_ICON, palette.text_muted),
            );
        }
    }
}

fn popup_close_icon_button(ui: &mut egui::Ui, palette: &Palette, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        if hovered {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(metrics::RADIUS_CTRL),
                palette.danger_soft,
            );
        }
        let fg = if hovered {
            palette.danger
        } else {
            palette.text_muted
        };
        let galley = ui.fonts(|f| {
            f.layout_no_wrap("×".to_string(), FontId::proportional(metrics::FONT_SM), fg)
        });
        let pos = egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(pos, galley, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn popup_action_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    label: &str,
    fg: Color32,
) -> egui::Response {
    let w = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 22.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            let bg = if fg == palette.danger {
                palette.danger_soft
            } else {
                palette.bg_hover
            };
            ui.painter()
                .rect_filled(rect, CornerRadius::same(metrics::RADIUS_CTRL), bg);
        }
        let galley = ui.fonts(|f| {
            f.layout_no_wrap(
                label.to_string(),
                FontId::proportional(metrics::FONT_SM),
                fg,
            )
        });
        let pos = egui::pos2(rect.left() + 6.0, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(pos, galley, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn matches_log_filter(line: &UiLogLine, level_filter: Option<LogLevel>, query_lower: &str) -> bool {
    if let Some(level) = level_filter {
        if line.level != level {
            return false;
        }
    }
    if query_lower.is_empty() {
        return true;
    }
    line.message.to_lowercase().contains(query_lower)
        || line.level.as_str().to_lowercase().contains(query_lower)
}

fn format_log_line(line: &UiLogLine) -> String {
    format!(
        "[{}] [{}] {}",
        format_ts_datetime(line.ts_ms),
        line.level.as_str(),
        line.message
    )
}

fn render_log_drawer(ui: &mut egui::Ui, state: &mut DesktopAppState, palette: &Palette) {
    // 1. Top 4px draggable resize handle (double-click resets to LOG_PANEL_DEFAULT_HEIGHT = 156px)
    let (handle_rect, handle_resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), LOG_RESIZE_HANDLE_H),
        egui::Sense::click_and_drag(),
    );
    let hovered = handle_resp.hovered();
    let dragging = handle_resp.dragged();
    if hovered || dragging {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
    }
    if handle_resp.double_clicked() {
        state.set_log_panel_height(LOG_PANEL_DEFAULT_HEIGHT);
        ui.ctx().request_repaint();
    } else if dragging {
        let dy = handle_resp.drag_delta().y;
        if dy.abs() > 0.0 {
            let next_h = DesktopAppState::clamp_log_panel_height(state.log_panel_height - dy);
            state.set_log_panel_height(next_h);
            ui.ctx().request_repaint();
        }
    }
    if ui.is_rect_visible(handle_rect) {
        let p = ui.painter();
        if hovered || dragging {
            p.rect_filled(handle_rect, CornerRadius::ZERO, palette.bg_hover);
            let cy = handle_rect.center().y;
            p.line_segment(
                [
                    egui::pos2(handle_rect.left(), cy),
                    egui::pos2(handle_rect.right(), cy),
                ],
                Stroke::new(2.0_f32, palette.accent),
            );
        } else {
            p.rect_filled(handle_rect, CornerRadius::ZERO, palette.bg_elevated);
            p.line_segment(
                [handle_rect.left_top(), handle_rect.right_top()],
                Stroke::new(metrics::STROKE_UI, palette.border_strong),
            );
        }
    }
    if hovered && !dragging {
        let _ = handle_resp.on_hover_text("拖拽调整运行日志高度，双击恢复默认 (156px)");
    }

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
    let initial_query_lower = state.log_search.trim().to_lowercase();
    let filtered_count = state
        .logs
        .iter()
        .filter(|l| matches_log_filter(l, state.log_level_filter, &initial_query_lower))
        .count();
    let is_filtered = state.log_level_filter.is_some() || !initial_query_lower.is_empty();

    // 2. 26px (SUB_BAR_H) header bar
    Frame::NONE
        .fill(palette.bg_elevated)
        .inner_margin(Margin::symmetric(10, 0))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), metrics::SUB_BAR_H),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new("运行日志")
                            .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                            .color(palette.text_primary),
                    );
                    let count_text = if is_filtered {
                        format!("({filtered_count}/{})", state.logs.len())
                    } else {
                        format!("({})", state.logs.len())
                    };
                    ui.label(
                        RichText::new(count_text)
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    status_vline(ui, palette.divider);

                    let filters = [
                        (None, "全部".to_string(), palette.text_muted),
                        (Some(LogLevel::Info), "信息".to_string(), palette.text_muted),
                        (
                            Some(LogLevel::Warn),
                            if warn_count > 0 {
                                format!("警告 ({warn_count})")
                            } else {
                                "警告".to_string()
                            },
                            if warn_count > 0 {
                                palette.warning
                            } else {
                                palette.text_muted
                            },
                        ),
                        (
                            Some(LogLevel::Error),
                            if err_count > 0 {
                                format!("错误 ({err_count})")
                            } else {
                                "错误".to_string()
                            },
                            if err_count > 0 {
                                palette.danger
                            } else {
                                palette.text_muted
                            },
                        ),
                    ];

                    for (filter, label, inactive_fg) in filters {
                        let active = state.log_level_filter == filter;
                        let fill = if active {
                            palette.bg_selected
                        } else {
                            Color32::TRANSPARENT
                        };
                        let stroke = if active {
                            Stroke::new(metrics::STROKE_UI, palette.accent)
                        } else {
                            Stroke::NONE
                        };
                        let fg = if active {
                            palette.text_primary
                        } else {
                            inactive_fg
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(label).size(metrics::FONT_SM).color(fg),
                                )
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                                .min_size(Vec2::new(0.0, 20.0)),
                            )
                            .clicked()
                        {
                            state.log_level_filter = filter;
                        }
                    }

                    status_vline(ui, palette.divider);

                    let search_resp = ui.add_sized(
                        Vec2::new(136.0, 20.0),
                        egui::TextEdit::singleline(&mut state.log_search)
                            .font(FontId::proportional(metrics::FONT_SM))
                            .margin(Margin::symmetric(6, 2))
                            .hint_text(
                                RichText::new("搜索日志...")
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            ),
                    );
                    if search_resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        state.log_search.clear();
                        search_resp.surrender_focus();
                    }
                    if !state.log_search.is_empty()
                        && ui
                            .add_sized(
                                Vec2::new(20.0, 20.0),
                                egui::Button::new(
                                    RichText::new("×")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_muted),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL)),
                            )
                            .on_hover_text("清空搜索关键字")
                            .clicked()
                    {
                        state.log_search.clear();
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        if icon_button(ui, palette, IconKind::Close, 12.0, "收起运行日志 (Ctrl+L)")
                            .clicked()
                        {
                            state.set_log_panel_open(false);
                        }

                        let can_clear = !state.logs.is_empty();
                        let clear_fg = if can_clear {
                            palette.text_primary
                        } else {
                            palette.disabled_fg_for_faded_ui()
                        };
                        if ui
                            .add_enabled(
                                can_clear,
                                egui::Button::new(
                                    RichText::new("清空").size(metrics::FONT_SM).color(clear_fg),
                                )
                                .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                                .min_size(Vec2::new(0.0, 20.0)),
                            )
                            .clicked()
                        {
                            state.logs.clear();
                            state.unread_error_logs = 0;
                        }

                        let can_copy = filtered_count > 0;
                        let copy_fg = if can_copy {
                            palette.text_primary
                        } else {
                            palette.disabled_fg_for_faded_ui()
                        };
                        if ui
                            .add_enabled(
                                can_copy,
                                egui::Button::new(
                                    RichText::new("复制").size(metrics::FONT_SM).color(copy_fg),
                                )
                                .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                                .min_size(Vec2::new(0.0, 20.0)),
                            )
                            .on_hover_text("复制当前筛选结果中的全部日志")
                            .clicked()
                        {
                            let copy_query = state.log_search.trim().to_lowercase();
                            let text = state
                                .logs
                                .iter()
                                .filter(|l| {
                                    matches_log_filter(l, state.log_level_filter, &copy_query)
                                })
                                .map(format_log_line)
                                .collect::<Vec<_>>()
                                .join("\n");
                            copy_to_clipboard(ui.ctx(), &text);
                            state.toast_info("已复制运行日志");
                        }

                        status_vline(ui, palette.divider);

                        let auto_fill = if state.log_auto_scroll {
                            palette.bg_selected
                        } else {
                            Color32::TRANSPARENT
                        };
                        let auto_stroke = if state.log_auto_scroll {
                            Stroke::new(metrics::STROKE_UI, palette.accent)
                        } else {
                            Stroke::new(metrics::STROKE_UI, palette.border)
                        };
                        let auto_fg = if state.log_auto_scroll {
                            palette.accent_text
                        } else {
                            palette.text_muted
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("自动滚动")
                                        .size(metrics::FONT_SM)
                                        .color(auto_fg),
                                )
                                .fill(auto_fill)
                                .stroke(auto_stroke)
                                .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
                                .min_size(Vec2::new(0.0, 20.0)),
                            )
                            .on_hover_text("开启后新日志到达时自动滚动到底部")
                            .clicked()
                        {
                            state.log_auto_scroll = !state.log_auto_scroll;
                        }
                    });
                },
            );
        });

    // 3. Log body on terminal_bg / terminal_fg with clamped height and right-click line copy
    let drawer_h = DesktopAppState::clamp_log_panel_height(state.log_panel_height);
    let scroll_h = (drawer_h - 8.0).max(60.0);
    let query_lower = state.log_search.trim().to_lowercase();
    let level_filter = state.log_level_filter;
    let auto_scroll = state.log_auto_scroll;
    let total_logs = state.logs.len();
    let mut copied_single_line: Option<String> = None;

    let body_resp = Frame::NONE
        .fill(palette.terminal_bg)
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            let matching: Vec<(usize, &UiLogLine)> = state
                .logs
                .iter()
                .enumerate()
                .filter(|(_, l)| matches_log_filter(l, level_filter, &query_lower))
                .collect();

            egui::ScrollArea::vertical()
                .id_salt("bottom_log_scroll")
                .min_scrolled_height(scroll_h)
                .max_height(scroll_h)
                .stick_to_bottom(auto_scroll)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 2.0;

                    if matching.is_empty() {
                        let empty_msg = if total_logs == 0 {
                            "等待操作事件与服务端任务日志..."
                        } else {
                            "没有匹配当前筛选条件的日志"
                        };
                        ui.label(
                            RichText::new(empty_msg)
                                .font(FontId::monospace(metrics::FONT_SM))
                                .color(palette.text_muted),
                        );
                        return;
                    }

                    let mono_font = FontId::monospace(metrics::FONT_SM);
                    let row_max_x = ui.max_rect().right();

                    for (idx, line) in matching {
                        let level_color = match line.level {
                            LogLevel::Info => palette.accent_text,
                            LogLevel::Warn => palette.warning,
                            LogLevel::Error => palette.danger,
                        };
                        let ts_str = format!("[{}] ", format_ts_datetime(line.ts_ms));
                        let level_str = format!("[{}] ", line.level.as_str());

                        let mut job = LayoutJob::default();
                        job.wrap.max_width = ui.available_width().max(120.0);
                        job.append(
                            &ts_str,
                            0.0,
                            TextFormat::simple(mono_font.clone(), palette.text_muted),
                        );
                        job.append(
                            &level_str,
                            0.0,
                            TextFormat::simple(mono_font.clone(), level_color),
                        );
                        job.append(
                            &line.message,
                            0.0,
                            TextFormat::simple(mono_font.clone(), palette.terminal_fg),
                        );

                        let row_min_x = ui.cursor().left();
                        let label_resp =
                            ui.add(egui::Label::new(job).wrap().sense(egui::Sense::click()));
                        let row_rect = Rect::from_min_max(
                            egui::pos2(row_min_x, label_resp.rect.top()),
                            egui::pos2(
                                row_max_x.max(label_resp.rect.right()),
                                label_resp.rect.bottom(),
                            ),
                        );
                        let row_resp = if row_rect.right() > label_resp.rect.right() + 1.0 {
                            let tail_rect = Rect::from_min_max(
                                egui::pos2(label_resp.rect.right(), label_resp.rect.top()),
                                row_rect.max,
                            );
                            let tail_resp = ui.interact(
                                tail_rect,
                                ui.make_persistent_id(("log_line_tail", idx, line.ts_ms)),
                                egui::Sense::click(),
                            );
                            label_resp.union(tail_resp)
                        } else {
                            label_resp
                        };

                        if row_resp.hovered() {
                            let bar = Rect::from_min_max(
                                egui::pos2(row_rect.left() - 6.0, row_rect.top() + 1.0),
                                egui::pos2(row_rect.left() - 4.0, row_rect.bottom() - 1.0),
                            );
                            ui.painter()
                                .rect_filled(bar, CornerRadius::ZERO, palette.accent);
                        }

                        row_resp.context_menu(|ui| {
                            ui.set_min_width(140.0);
                            if ui
                                .add(egui::Button::new(
                                    RichText::new("复制该行日志")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_primary),
                                ))
                                .clicked()
                            {
                                copied_single_line = Some(format_log_line(line));
                                ui.close_menu();
                            }
                            if ui
                                .add(egui::Button::new(
                                    RichText::new("仅复制消息内容")
                                        .size(metrics::FONT_SM)
                                        .color(palette.text_primary),
                                ))
                                .clicked()
                            {
                                copied_single_line = Some(line.message.clone());
                                ui.close_menu();
                            }
                        });
                    }
                });
        });

    let body_rect = body_resp.response.rect;
    ui.painter().line_segment(
        [body_rect.left_top(), body_rect.right_top()],
        Stroke::new(metrics::STROKE_UI, palette.divider),
    );

    if let Some(text) = copied_single_line {
        copy_to_clipboard(ui.ctx(), &text);
        state.toast_info("已复制日志行");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_log_toggle_with_unread_errors_does_not_deadlock() {
        for configure_real_fonts in [false, true] {
            let ctx = egui::Context::default();
            if configure_real_fonts {
                crate::ui::fonts::configure_fonts(&ctx);
            }
            let backend = crate::backend::BackendHandle::new_in_memory().expect("in-memory");
            let mut state = DesktopAppState::new(backend);
            state.log_panel_open = false;
            state.unread_error_logs = 3;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    Vec2::new(1280.0, 720.0),
                )),
                ..Default::default()
            };
            let output = ctx.run(raw, |ctx| {
                render(ctx, &mut state);
            });
            assert!(
                !output.shapes.is_empty(),
                "status bar with unread error logs must render without re-entrant lock deadlock"
            );
        }
    }
}
