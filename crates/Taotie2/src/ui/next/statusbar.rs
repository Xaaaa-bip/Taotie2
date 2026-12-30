//! Bottom status strip (24px) + collapsible run-log drawer.

use cpui::Ui;

use crate::ui::next::state::{DesktopAppState, LogLevel, TasksDrawerTab, UiEvent, UiLogLine};
use crate::ui::next::theme::{metrics, Palette};

const STATUS_ROW_H: f32 = 24.0;

/// Renders the status column: optional log drawer, then the 24px status strip.
pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    if state.log_panel_open {
        render_log_drawer(ui, state, &palette);
    }
    render_status_strip(ui, state, &palette);
}

fn render_status_strip(ui: &mut Ui<'_>, state: &mut DesktopAppState, palette: &Palette) {
    ui.column()
        .w_fill()
        .h(STATUS_ROW_H)
        .bg(palette.status_bg)
        .px(10)
        .children(|ui| {
            ui.row().w_fill().h_fill().gap(8).children(|ui| {
                // Log toggle with unread error counter.
                let unread = state.unread_error_logs;
                let label = if state.log_panel_open {
                    "日志 ▾"
                } else {
                    "日志 ▸"
                };
                let mut toggle = ui.button(label).ghost().small();
                if unread > 0 && !state.log_panel_open {
                    toggle = toggle.danger();
                }
                if toggle.clicked() {
                    if !state.log_panel_open && unread > 0 {
                        state.unread_error_logs = 0;
                    }
                    state.log_panel_open = !state.log_panel_open;
                }

                ui.vertical_separator();

                let total_shells = state
                    .health
                    .as_ref()
                    .map(|h| h.shells_count)
                    .unwrap_or(state.shells.len());
                let online = state.online_shell_count();
                let conn_label = if online > 0 { "●" } else { "○" };
                ui.text(format_args!(
                    "{conn_label} 目标: {total_shells}  在线: {online}"
                ))
                .text_sm()
                .muted();

                ui.vertical_separator();

                if ui.button("窗口").ghost().small().clicked() {
                    // Focus cycling is handled through the topbar window menu in
                    // this phase; the button keeps its place in the strip.
                    state.emit_event(UiEvent::FocusMainWindow);
                }

                ui.vertical_separator();

                let running_tasks = state.running_task_count();
                let mut tasks = ui
                    .button(format_args!("任务: {running_tasks}"))
                    .ghost()
                    .small();
                if running_tasks > 0 {
                    tasks = tasks.primary();
                }
                if tasks.clicked() {
                    state.emit_event(UiEvent::OpenTasksDrawer {
                        tab: TasksDrawerTab::Tasks,
                    });
                }

                ui.vertical_separator();

                let db_name = {
                    let p = state.backend.db_path();
                    let full = p.display().to_string();
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .filter(|n| !n.is_empty())
                        .map(|n| crate::ui::next::state::truncate_middle(n, 28))
                        .unwrap_or_else(|| crate::ui::next::state::truncate_middle(&full, 28))
                };
                if ui
                    .button(format_args!("DB: {db_name}"))
                    .ghost()
                    .small()
                    .clicked()
                {
                    let path = state.backend.db_path().display().to_string();
                    ui.copy_text(path);
                    state.toast_info("已复制数据库路径");
                }

                ui.row().justify_end().gap(8).children(|ui| {
                    if ui.button("快捷键 (?)").ghost().small().clicked() {
                        state.emit_event(UiEvent::OpenShortcutsModal);
                    }
                    match (&state.last_op_label, state.last_op_duration_ms) {
                        (Some(label), Some(ms)) => {
                            ui.text(format_args!("耗时: {label} {ms} ms"))
                                .text_sm()
                                .mono()
                                .muted();
                        }
                        _ => {
                            ui.text("就绪").text_sm().mono().muted();
                        }
                    }
                });
            });
        });
}

fn render_log_drawer(ui: &mut Ui<'_>, state: &mut DesktopAppState, palette: &Palette) {
    let height = DesktopAppState::clamp_log_panel_height(state.log_panel_height);
    ui.column()
        .w_fill()
        .h(height)
        .bg(palette.terminal_bg)
        .children(|ui| {
            // Drawer toolbar: level filter, search, clear, close.
            ui.row()
                .w_fill()
                .h(metrics::TOOLBAR_H)
                .px(8)
                .gap(8)
                .bg(palette.bg_surface)
                .children(|ui| {
                    ui.text("运行日志").text_sm().font_bold();
                    let mut filter = LogFilter::from(state.log_level_filter);
                    ui.combobox(&mut filter, &LOG_FILTER_OPTIONS);
                    state.log_level_filter = filter.to_level();
                    ui.text_input(&mut state.log_search)
                        .placeholder("搜索日志...")
                        .w(180);
                    if ui.button("清空").ghost().small().clicked() {
                        state.logs.clear();
                        state.unread_error_logs = 0;
                    }
                    ui.row().justify_end().children(|ui| {
                        if ui.button("收起").ghost().small().clicked() {
                            state.log_panel_open = false;
                        }
                    });
                });

            // Log body: monospace lines, newest last, filtered by level + search.
            let filter_level = state.log_level_filter;
            let query = state.log_search.trim().to_ascii_lowercase();
            let lines: Vec<UiLogLine> = state
                .logs
                .iter()
                .filter(|line| {
                    if let Some(level) = filter_level {
                        if line.level != level {
                            return false;
                        }
                    }
                    if query.is_empty() {
                        return true;
                    }
                    line.message.to_ascii_lowercase().contains(&query)
                        || line.level.as_str().to_ascii_lowercase().contains(&query)
                })
                .cloned()
                .collect();

            ui.scroll()
                .fill()
                .p(6)
                .when(state.log_auto_scroll, |scroll| scroll.stick_to_end())
                .children(|ui| {
                    ui.column().w_fill().gap(2).children(|ui| {
                        if lines.is_empty() {
                            ui.text("暂无日志").text_sm().mono().muted();
                        }
                        for line in lines.iter().rev().take(500) {
                            let (level_tag, tone_is_error) = match line.level {
                                LogLevel::Info => ("INFO", false),
                                LogLevel::Warn => ("WARN", false),
                                LogLevel::Error => ("ERROR", true),
                            };
                            let ts = format_time(line.ts_ms);
                            let text_color = if tone_is_error {
                                palette.danger
                            } else if line.level == LogLevel::Warn {
                                palette.warning
                            } else {
                                palette.text_muted
                            };
                            ui.text(format_args!("{ts} [{level_tag}] {}", line.message))
                                .text_sm()
                                .mono()
                                .text_color(text_color);
                        }
                    });
                });
        });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogFilter {
    All,
    Info,
    Warn,
    Error,
}

const LOG_FILTER_OPTIONS: [(LogFilter, &str); 4] = [
    (LogFilter::All, "全部级别"),
    (LogFilter::Info, "INFO"),
    (LogFilter::Warn, "WARN"),
    (LogFilter::Error, "ERROR"),
];

impl LogFilter {
    fn from(level: Option<LogLevel>) -> Self {
        match level {
            None => LogFilter::All,
            Some(LogLevel::Info) => LogFilter::Info,
            Some(LogLevel::Warn) => LogFilter::Warn,
            Some(LogLevel::Error) => LogFilter::Error,
        }
    }

    fn to_level(self) -> Option<LogLevel> {
        match self {
            LogFilter::All => None,
            LogFilter::Info => Some(LogLevel::Info),
            LogFilter::Warn => Some(LogLevel::Warn),
            LogFilter::Error => Some(LogLevel::Error),
        }
    }
}

fn format_time(ts_ms: u64) -> String {
    let secs = ts_ms / 1000;
    let millis = ts_ms % 1000;
    let (h, m, s) = (secs / 3600 % 24, secs / 60 % 60, secs % 60);
    format!("{h:02}:{m:02}:{s:02}.{millis:03}")
}
