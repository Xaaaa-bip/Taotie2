//! RuntimeTools: JavaToolsTab, JvmChildProcessTab, and CSharpToolsTab with desktop density.

use std::path::{Path, PathBuf};
use std::time::Instant;

use base64::Engine;
use egui::{
    Align, CornerRadius, FontId, Frame, Id, Key, Layout, Margin, Modifiers, RichText, Sense,
    Stroke, Ui, Vec2,
};
use serde_json::{json, Value};

use crate::backend::{PendingResult, PluginExecuteResponse};
use crate::ui::components::{
    error_banner, format_bytes, ghost_button, hline, paint_icon, primary_button, secondary_button,
    status_badge, truncate_middle, underline_tab, BadgeTone, CodeLang, IconKind,
};
use crate::ui::state::{DesktopAppState, LogLevel, WorkbenchTab};
use crate::ui::theme::{metrics, semibold_font_for, Palette};
use crate::ui::workbench::common::{
    build_module_params, extract_task_id, numbered_workbench_code_area_with_lang,
    parse_json_object, pretty_json, render_result_area_with_meta, split_two_panes_resizable,
    take_tab_refresh, workbench_toolbar, ResultAreaSpec, SplitPaneSpec,
};
use crate::ui::workbench::post_ex::{
    form_input, form_label, format_console_result, plugin_form_strip, render_code_editor_panel,
    render_console_pane, render_title_bar,
};

fn format_json_in_place(raw: &mut String, err_slot: &mut Option<String>) {
    match parse_json_object(raw) {
        Ok(val) => {
            *raw = pretty_json(&val);
            *err_slot = None;
        }
        Err(e) => {
            *err_slot = Some(e);
        }
    }
}

/// L1 lightweight `×` clear button: `text_muted` at rest, `palette.danger` on hover, no fill.
fn compact_clear_x_button(ui: &mut Ui, palette: &Palette, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let fg = if resp.hovered() {
            palette.danger
        } else {
            palette.text_muted
        };
        let galley = ui.fonts(|f| {
            f.layout_no_wrap("×".to_string(), FontId::proportional(metrics::FONT_LG), fg)
        });
        let pos = egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(pos, galley, fg);
    }
    resp.on_hover_text(tip)
}

/// Compact truncated file chip (filename truncated + hover full path + formatted byte size + `×`).
fn render_compact_file_chip(
    ui: &mut Ui,
    palette: &Palette,
    path: &mut String,
    file_size: &mut Option<u64>,
) {
    if path.is_empty() {
        return;
    }
    if file_size.is_none() {
        *file_size = std::fs::metadata(&*path).ok().map(|m| m.len());
    }
    let full_path = path.clone();
    let file_name = Path::new(&full_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(full_path.as_str());
    let max_chars = ((ui.available_width() - 108.0) / 7.5).clamp(10.0, 34.0) as usize;
    let short_name = truncate_middle(file_name, max_chars);

    let mut clear_clicked = false;
    Frame::NONE
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_CTRL))
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                paint_icon(ui, IconKind::File, 13.0, palette.accent);
                ui.label(
                    RichText::new(short_name)
                        .size(metrics::FONT_SM)
                        .color(palette.text_primary),
                )
                .on_hover_text(&full_path);
                if let Some(sz) = *file_size {
                    ui.label(
                        RichText::new(format_bytes(sz))
                            .monospace()
                            .size(metrics::FONT_SM)
                            .color(palette.text_muted),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if compact_clear_x_button(ui, palette, "清除文件").clicked() {
                        clear_clicked = true;
                    }
                });
            });
        });

    if clear_clicked {
        path.clear();
        *file_size = None;
    }
}

fn render_left_config_pane(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: (&str, &str),
    avail_h: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            let inner_h = (avail_h - 16.0).max(1.0);
            ui.set_min_height(inner_h);
            egui::ScrollArea::vertical()
                .id_salt(id_salt)
                .max_height(inner_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                    add_contents(ui);
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn render_right_output_pane(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    id_salt: &str,
    title: &str,
    loading: bool,
    task_id: Option<&str>,
    elapsed_ms: Option<u64>,
    extra_meta: Option<&str>,
    avail_h: f32,
    output: &mut String,
    error: &mut Option<String>,
) {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let w = ui.available_width();
            if w.is_finite() && w > 0.0 {
                ui.set_min_width(w);
            }
            ui.set_min_height(avail_h.max(1.0));
            let reserve = if error.is_some() { 68.0 } else { 30.0 };
            render_result_area_with_meta(
                ui,
                state,
                ResultAreaSpec {
                    id_salt,
                    title,
                    loading,
                    task_id,
                    max_height: (avail_h - reserve).max(120.0),
                },
                elapsed_ms,
                extra_meta,
                output,
                error,
            );
        });
}

// ---------------------------------------------------------------------------
// JavaToolsTab: Godzilla-style Java plugin workbench (Modules / Screen / ClassLoader)
// ---------------------------------------------------------------------------

pub mod csharp;
pub mod java;
pub mod jvm_process;

pub use csharp::render_csharp;
pub(crate) use java::class_name_from_class_bytes;
pub use java::render_java;
pub use jvm_process::render_jvm_process;

#[cfg(test)]
mod tests {
    use super::java::ScreenShot;
    use super::*;

    #[test]
    fn java_tool_modules_align_with_runtime_and_plugin() {
        for module in ["screen", "avscan", "classloader"] {
            assert!(
                ws_plugin::builtin::java::JAVA_MODULES.contains(&module),
                "dedicated Java tool '{module}' missing from ws-plugin JAVA_MODULES"
            );
            assert!(
                ws_runtime::runtime_module(module).is_some(),
                "dedicated Java tool '{module}' missing from ws-runtime"
            );
        }
    }

    #[test]
    fn class_name_parser_and_screenshot_decode_work() {
        use base64::Engine as _;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/runtime/java/classes/zq7kx/modules/ClassLoaderModule.class");
        let bytes = std::fs::read(path).expect("read bundled class");
        assert_eq!(
            class_name_from_class_bytes(&bytes).as_deref(),
            Some("zq7kx.modules.ClassLoaderModule")
        );
        assert!(class_name_from_class_bytes(b"not a class").is_none());

        let img = image::RgbaImage::from_pixel(2, 3, image::Rgba([10, 20, 30, 255]));
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .expect("encode png");
        let b64 = base64::engine::general_purpose::STANDARD.encode(buf.get_ref());
        let shot = ScreenShot::from_png_b64(&b64).expect("decode screenshot");
        assert_eq!((shot.width, shot.height), (2, 3));
        assert_eq!(shot.rgba.len(), 2 * 3 * 4);
        assert!(ScreenShot::from_png_b64("not-base64!").is_none());
    }
}
