//! Desktop binary entrypoint (`eframe` + `glow`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ws_next_desktop_lib::backend::BackendHandle;
use ws_next_desktop_lib::ui::DesktopApp;

const WINDOW_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

fn main() -> eframe::Result<()> {
    let backend = match BackendHandle::new_default() {
        Ok(b) => b,
        Err(err) => {
            eprintln!("初始化后台服务失败: {err}");
            std::process::exit(1);
        }
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 780.0])
        .with_min_inner_size([960.0, 600.0])
        .with_title("Genshin Impact");

    if let Ok(icon) = eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "Genshin Impact",
        native_options,
        Box::new(move |cc| Ok(Box::new(DesktopApp::new(cc, backend)))),
    )
}
