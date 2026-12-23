//! About console metadata and storage paths (520x310 standalone window).

use egui::{Align, Layout, RichText, Ui};

use crate::ui::components::{framed_container, secondary_button, status_badge, BadgeTone};
use crate::ui::pages::{compact_toolbar, copy_with_toast, middle_truncate_path};
use crate::ui::state::{DesktopAppState, ToolWindowKind, UiEvent};
use crate::ui::theme::Palette;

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
        .map(|h| format!("{} s", h.uptime_secs))
        .unwrap_or_else(|| "-".to_string());
    let shells_cnt = state.shells.len();
    let online_cnt = state.online_shell_count();
    let open_wins = state.open_target_count();

    compact_toolbar(ui, &palette, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("ws-next 控制台")
                    .size(14.0)
                    .strong()
                    .color(palette.text_primary),
            );
            status_badge(ui, &palette, &format!("v{ver}"), BadgeTone::Info);
            if state.health.is_some() {
                status_badge(
                    ui,
                    &palette,
                    if schema_ready { "存储就绪" } else { "未就绪" },
                    if schema_ready {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if secondary_button(ui, &palette, "关闭").clicked() {
                    state.emit_event(UiEvent::CloseToolWindow(ToolWindowKind::About));
                }
                if secondary_button(ui, &palette, "刷新").clicked() {
                    state.emit_event(UiEvent::RefreshHealth);
                }
                if secondary_button(ui, &palette, "复制诊断").clicked() {
                    let summary = format!(
                        "ws-next v{ver}\n数据目录: {data_dir}\n数据库: {db_path}\n数据库结构: {schema_ver}\n目标统计: {shells_cnt} (在线 {online_cnt}, 已开窗 {open_wins})"
                    );
                    copy_with_toast(state, summary);
                }
            });
        });
    });

    ui.add_space(8.0);

    let panel_w = (ui.available_width() - 4.0).max(280.0);
    let val_w = (panel_w - 196.0).max(160.0);
    let max_chars = ((val_w / 7.3) as usize).max(46);
    let data_dir_short = middle_truncate_path(&data_dir, max_chars);
    let db_path_short = middle_truncate_path(&db_path, max_chars);

    framed_container(&palette).show(ui, |ui| {
        ui.set_width((panel_w - 18.0).max(240.0));
        egui::Grid::new("about_env_grid")
            .num_columns(3)
            .striped(false)
            .spacing([10.0, 8.0])
            .show(ui, |ui| {
                about_row_label(ui, &palette, "数据目录");
                about_trunc_value(ui, &palette, val_w, &data_dir_short, Some(&data_dir), true);
                if secondary_button(ui, &palette, "复制").clicked() {
                    copy_with_toast(state, data_dir.clone());
                }
                ui.end_row();

                about_row_label(ui, &palette, "数据库路径");
                about_trunc_value(ui, &palette, val_w, &db_path_short, Some(&db_path), true);
                if secondary_button(ui, &palette, "复制").clicked() {
                    copy_with_toast(state, db_path.clone());
                }
                ui.end_row();

                about_row_label(ui, &palette, "数据库与目标");
                about_trunc_value(
                    ui,
                    &palette,
                    val_w,
                    &format!(
                        "{schema_ver} · 目标 {shells_cnt} (在线 {online_cnt}) · 已开窗 {open_wins}"
                    ),
                    None,
                    false,
                );
                ui.label("");
                ui.end_row();

                about_row_label(ui, &palette, "运行时长");
                about_trunc_value(ui, &palette, val_w, &uptime, None, true);
                ui.label("");
                ui.end_row();
            });
    });
}

fn about_row_label(ui: &mut Ui, palette: &Palette, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(92.0, 20.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(
                RichText::new(format!("{text}:"))
                    .size(12.0)
                    .color(palette.text_muted),
            );
        },
    );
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
            let mut rt = RichText::new(value).size(12.0).color(palette.text_primary);
            if mono {
                rt = rt.monospace();
            }
            let resp = ui.add(egui::Label::new(rt).truncate());
            if let Some(tip) = tooltip {
                resp.on_hover_text(tip);
            }
        },
    );
}
