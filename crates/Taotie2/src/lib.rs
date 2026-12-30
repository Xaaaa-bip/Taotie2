//! 桌面控制台库入口 (`Genshin Impact`).

pub mod backend;
pub mod ui;

use crate::backend::BackendHandle;
use crate::ui::DesktopApp;

const WINDOW_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// Launch the native desktop window; blocks until the window is closed.
///
/// Failures are returned as a display-ready message so the GUI launcher can
/// surface them (message box on the windowed subsystem, where stderr is gone).
pub fn run() -> Result<(), String> {
    let backend =
        BackendHandle::new_default().map_err(|err| format!("初始化后台服务失败: {err}"))?;

    let app = DesktopApp::new(backend);

    let mut options = cpui::Options::new("Genshin Impact")
        .size(1280.0, 780.0)
        .min_size(960.0, 600.0);
    options = crate::ui::next::fonts::apply_font_specs(options);
    if let Ok(icon) = cpui::Bitmap::from_png(WINDOW_ICON_PNG) {
        options = options.icon(icon);
    }

    cpui::run(options, app).map_err(|err| err.to_string())
}
