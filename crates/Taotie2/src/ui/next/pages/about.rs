//! About console metadata, runtime diagnostics, and storage paths (cpui port).

use cpui::Ui;

use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::fonts::FontLoadReport;
use crate::ui::next::state::{DesktopAppState, UiEvent};

/// Format uptime seconds into a concise human-readable duration (`45s`, `12m 05s`, `1h 02m 05s`, `2d 03h 04m`).
pub(crate) fn format_uptime(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3_600 {
        let mins = secs / 60;
        let rem_secs = secs % 60;
        format!("{mins}m {rem_secs:02}s")
    } else if secs < 86_400 {
        let hours = secs / 3_600;
        let mins = (secs % 3_600) / 60;
        let rem_secs = secs % 60;
        format!("{hours}h {mins:02}m {rem_secs:02}s")
    } else {
        let days = secs / 86_400;
        let hours = (secs % 86_400) / 3_600;
        let mins = (secs % 3_600) / 60;
        format!("{days}d {hours:02}h {mins:02}m")
    }
}

fn font_file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}

fn format_font_summary(report: &FontLoadReport) -> (String, String) {
    let primary_cjk = report
        .cjk_loaded
        .first()
        .map(|p| font_file_name(p))
        .unwrap_or("默认回退");
    let primary_mono = report
        .mono_loaded
        .first()
        .map(|p| font_file_name(p))
        .unwrap_or("默认等宽");
    let summary = format!("CJK: {primary_cjk} · Mono: {primary_mono}");

    let mut tip = format!(
        "中文字体: {}\n等宽字体: {}",
        if report.cjk_loaded.is_empty() {
            "默认回退".to_string()
        } else {
            report.cjk_loaded.join(", ")
        },
        if report.mono_loaded.is_empty() {
            "默认等宽".to_string()
        } else {
            report.mono_loaded.join(", ")
        },
    );
    if !report.warnings.is_empty() {
        tip.push_str("\n警告: ");
        tip.push_str(&report.warnings.join("; "));
    }
    (summary, tip)
}

/// Middle-truncate a long path for display: keeps the head and the tail (`C:\Users\...\db.sqlite`).
pub(crate) fn middle_truncate_path(path: &str, max_chars: usize) -> String {
    let total = path.chars().count();
    if total <= max_chars || max_chars < 12 {
        return path.to_string();
    }
    let keep_head = (max_chars / 3).clamp(6, 22);
    let keep_tail = max_chars.saturating_sub(keep_head + 3);
    let head: String = path.chars().take(keep_head).collect();
    let tail: String = path.chars().skip(total.saturating_sub(keep_tail)).collect();
    format!("{head}...{tail}")
}

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    let ver = state
        .health
        .as_ref()
        .map(|h| h.version.clone())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let data_dir = state.backend.data_dir().display().to_string();
    let db_path = state.backend.db_path().display().to_string();
    let schema_ready = state.health.as_ref().is_some_and(|h| h.schema.ready);
    let schema_ver = state
        .health
        .as_ref()
        .map(|h| {
            format!(
                "v{} ({})",
                h.schema.version,
                if h.schema.ready {
                    "就绪"
                } else {
                    "未就绪"
                }
            )
        })
        .unwrap_or_else(|| "-".to_string());
    let uptime = state
        .health
        .as_ref()
        .map(|h| format_uptime(h.uptime_secs))
        .unwrap_or_else(|| "-".to_string());
    let os_name = std::env::consts::OS;
    let arch_name = std::env::consts::ARCH;
    let build_profile = if cfg!(debug_assertions) {
        "Debug"
    } else {
        "Release"
    };
    let theme_label = state.theme.label();
    let (font_summary, font_tip) = format_font_summary(&state.font_report);
    let shells_cnt = state.shells.len();
    let online_cnt = state.online_shell_count();
    let open_wins = state.open_target_count();
    let active_sessions = state.active_session_count();

    let env_line = format!("v{ver} · {os_name}/{arch_name} · {build_profile}");
    let render_line = format!("{theme_label}主题 · {font_summary}");
    let runtime_line = format!(
        "目标 {shells_cnt} (在线 {online_cnt}) · 开窗 {open_wins} · 会话 {active_sessions} · 运行 {uptime}"
    );

    // Toolbar: app title + version + storage badge | refresh / copy diagnostics.
    components::toolbar_strip(ui, &palette, |ui| {
        ui.row().fill().items_center().px(14).children(|ui| {
            ui.heading("Genshin Impact");
            ui.text(format!("v{ver}")).text_sm().muted().mono();
            if state.health.is_some() {
                components::status_badge(
                    ui,
                    if schema_ready {
                        "存储就绪"
                    } else {
                        "未就绪"
                    },
                    if schema_ready {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
            }
            ui.spacer();
            if ui.button("刷新").outline().small().clicked() {
                state.emit_event(UiEvent::RefreshHealth);
            }
            let summary = format!(
                "Genshin Impact v{ver} ({os_name}/{arch_name}, {build_profile})\n\
                 渲染配置: {render_line}\n\
                 运行状态: {runtime_line}\n\
                 数据库结构: {schema_ver}\n\
                 工作目录: {data_dir}\n\
                 数据库路径: {db_path}"
            );
            if ui.button("复制诊断").outline().small().clicked() {
                state.emit_event(UiEvent::CopyText(summary));
            }
        });
    });

    // Diagnostic rows: label + truncated value (+ copy action for paths).
    ui.column().fill().px(14).py(10).children(|ui| {
        let val_w_max_chars = ((ui.available_width() / 7.3) as usize).max(36);
        let data_dir_short = middle_truncate_path(&data_dir, val_w_max_chars);
        let db_path_short = middle_truncate_path(&db_path, val_w_max_chars);

        ui.form().children(|ui| {
            ui.field("运行环境:")
                .children(|ui| value_cell(ui, &env_line, true));
            ui.field("渲染字体:")
                .children(|ui| value_cell(ui, &render_line, false));
            ui.field("运行状态:")
                .children(|ui| value_cell(ui, &runtime_line, false));

            ui.field("工作目录:").children(|ui| {
                ui.row().fill().gap(6).items_center().children(|ui| {
                    ui.text(data_dir_short.as_str())
                        .text_sm()
                        .mono()
                        .truncate()
                        .w_fill();
                    if ui.button("复制").outline().small().clicked() {
                        state.emit_event(UiEvent::CopyText(data_dir.clone()));
                    }
                });
            });

            ui.field("数据库路径:").children(|ui| {
                ui.row().fill().gap(6).items_center().children(|ui| {
                    ui.text(db_path_short.as_str())
                        .text_sm()
                        .mono()
                        .truncate()
                        .w_fill();
                    if ui.button("复制").outline().small().clicked() {
                        state.emit_event(UiEvent::CopyText(db_path.clone()));
                    }
                });
            });
        });

        // The full font diagnostics text is only in the summary copy; the row above
        // truncates. Keep the tooltip-equivalent info visible via a muted hint line.
        let _ = font_tip;

        components::hline(ui, &palette);
        ui.column().h(5).w_fill();
        ui.row().fill().items_center().children(|ui| {
            ui.text(format!("数据库结构: {schema_ver}"))
                .text_sm()
                .muted();
            ui.spacer();
            if ui.button("快捷键 (?)").outline().small().clicked() {
                state.emit_event(UiEvent::OpenShortcutsModal);
            }
        });
    });
}

/// One value cell of the diagnostics grid: truncated single-line text, mono when
/// `mono` (paths and environment), plain otherwise.
fn value_cell(ui: &mut Ui<'_>, value: &str, mono: bool) {
    if mono {
        ui.text(value).text_sm().mono().truncate().w_fill();
    } else {
        ui.text(value).text_sm().truncate().w_fill();
    }
}
