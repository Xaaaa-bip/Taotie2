//! About console metadata, runtime diagnostics, and storage paths.

use std::path::Path;

use egui::text::LayoutJob;
use egui::{Align, FontId, Frame, Layout, Margin, RichText, TextFormat, Ui};

use crate::ui::components::{hline, secondary_button, status_badge, BadgeTone};
use crate::ui::fonts::FontLoadReport;
use crate::ui::pages::{compact_toolbar, copy_with_toast, middle_truncate_path};
use crate::ui::state::{DesktopAppState, UiEvent};
use crate::ui::theme::{self, metrics, Palette};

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
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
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

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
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

    compact_toolbar(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            let mut title_job = LayoutJob::default();
            title_job.append(
                "Genshin Impact",
                0.0,
                TextFormat {
                    font_id: theme::semibold_font_for(ui, metrics::FONT_LG),
                    color: palette.text_primary,
                    valign: Align::Center,
                    ..Default::default()
                },
            );
            title_job.append(
                &format!("v{ver}"),
                8.0,
                TextFormat {
                    font_id: FontId::monospace(metrics::FONT_SM),
                    color: palette.text_muted,
                    valign: Align::Center,
                    ..Default::default()
                },
            );
            ui.label(title_job);
            if state.health.is_some() {
                status_badge(
                    ui,
                    &palette,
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
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, &palette, "刷新").clicked() {
                    state.emit_event(UiEvent::RefreshHealth);
                }
                if secondary_button(ui, &palette, "复制诊断").clicked() {
                    let summary = format!(
                        "Genshin Impact v{ver} ({os_name}/{arch_name}, {build_profile})\n\
                         渲染配置: {render_line}\n\
                         运行状态: {runtime_line}\n\
                         数据库结构: {schema_ver}\n\
                         工作目录: {data_dir}\n\
                         数据库路径: {db_path}"
                    );
                    copy_with_toast(state, summary);
                }
            });
        });
    });

    Frame::NONE
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            let panel_w = ui.available_width().max(280.0);
            let label_w = 76.0;
            let action_w = 52.0;
            let val_w = (panel_w - label_w - action_w - 20.0).max(160.0);
            let max_chars = ((val_w / 7.3) as usize).max(36);
            let data_dir_short = middle_truncate_path(&data_dir, max_chars);
            let db_path_short = middle_truncate_path(&db_path, max_chars);

            egui::Grid::new("about_diag_grid")
                .num_columns(3)
                .striped(false)
                .spacing([10.0, 7.0])
                .show(ui, |ui| {
                    about_row_label(ui, &palette, label_w, "运行环境");
                    about_trunc_value(ui, &palette, val_w, &env_line, None, true);
                    about_empty_slot(ui, action_w);
                    ui.end_row();

                    about_row_label(ui, &palette, label_w, "渲染字体");
                    about_trunc_value(ui, &palette, val_w, &render_line, Some(&font_tip), false);
                    about_empty_slot(ui, action_w);
                    ui.end_row();

                    about_row_label(ui, &palette, label_w, "运行状态");
                    about_trunc_value(
                        ui,
                        &palette,
                        val_w,
                        &runtime_line,
                        Some(&runtime_line),
                        false,
                    );
                    about_empty_slot(ui, action_w);
                    ui.end_row();

                    about_row_label(ui, &palette, label_w, "工作目录");
                    about_trunc_value(ui, &palette, val_w, &data_dir_short, Some(&data_dir), true);
                    if secondary_button(ui, &palette, "复制").clicked() {
                        copy_with_toast(state, data_dir.clone());
                    }
                    ui.end_row();

                    about_row_label(ui, &palette, label_w, "数据库路径");
                    about_trunc_value(ui, &palette, val_w, &db_path_short, Some(&db_path), true);
                    if secondary_button(ui, &palette, "复制").clicked() {
                        copy_with_toast(state, db_path.clone());
                    }
                    ui.end_row();
                });

            ui.add_space(6.0);
            hline(ui, &palette);
            ui.add_space(5.0);

            ui.allocate_ui_with_layout(
                egui::vec2(panel_w, metrics::CONTROL_H),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(format!("数据库结构: {schema_ver}"))
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if secondary_button(ui, &palette, "快捷键 (?)").clicked() {
                            state.emit_event(UiEvent::OpenShortcutsModal);
                        }
                    });
                },
            );
        });
}

fn about_row_label(ui: &mut Ui, palette: &Palette, width: f32, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 20.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, 20.0));
            ui.label(
                RichText::new(format!("{text}:"))
                    .size(metrics::FONT_SM)
                    .color(palette.text_muted),
            );
        },
    );
}

fn about_empty_slot(ui: &mut Ui, width: f32) {
    ui.allocate_exact_size(egui::vec2(width, 20.0), egui::Sense::hover());
}

fn about_trunc_value(
    ui: &mut Ui,
    palette: &Palette,
    width: f32,
    value: &str,
    tooltip: Option<&str>,
    mono: bool,
) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 20.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, 20.0));
            ui.set_max_width(width);
            let rt = if mono {
                RichText::new(value)
                    .font(FontId::monospace(metrics::FONT_SM))
                    .color(palette.text_primary)
            } else {
                RichText::new(value)
                    .size(metrics::FONT_SM)
                    .color(palette.text_primary)
            };
            let resp = ui.add(egui::Label::new(rt).truncate());
            if let Some(tip) = tooltip {
                resp.on_hover_text(tip);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{format_font_summary, format_uptime};
    use crate::ui::fonts::FontLoadReport;

    #[test]
    fn formats_uptime_human_readable() {
        assert_eq!(format_uptime(0), "0s");
        assert_eq!(format_uptime(45), "45s");
        assert_eq!(format_uptime(65), "1m 05s");
        assert_eq!(format_uptime(3_725), "1h 02m 05s");
        assert_eq!(format_uptime(90_061), "1d 01h 01m");
    }

    #[test]
    fn formats_font_summary_uses_filenames_and_preserves_full_paths_in_tooltip() {
        let report = FontLoadReport {
            cjk_loaded: vec![r"C:\Windows\Fonts\msyh.ttc".to_string()],
            mono_loaded: vec![r"C:\Windows\Fonts\CascadiaMono.ttf".to_string()],
            ..Default::default()
        };
        let (summary, tip) = format_font_summary(&report);
        assert_eq!(summary, "CJK: msyh.ttc · Mono: CascadiaMono.ttf");
        assert!(tip.contains(r"C:\Windows\Fonts\msyh.ttc"));
        assert!(tip.contains(r"C:\Windows\Fonts\CascadiaMono.ttf"));
    }
}
