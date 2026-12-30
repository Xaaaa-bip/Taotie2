//! 桌面控制台库入口 (`Genshin Impact`).

pub mod backend;
pub mod ui;

use crate::backend::BackendHandle;
use crate::ui::DesktopApp;

const WINDOW_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// Launch the native desktop window; blocks until the window is closed.
///
/// Exposed as a library entry so the unified `Taotie2` launcher (default
/// mode) can start the desktop client without a dedicated binary.
pub fn run() -> Result<(), cpui::Error> {
    let backend = match BackendHandle::new_default() {
        Ok(b) => b,
        Err(err) => {
            eprintln!("初始化后台服务失败: {err}");
            std::process::exit(1);
        }
    };

    let app = DesktopApp::new(backend);

    let mut options = cpui::Options::new("Genshin Impact")
        .size(1280.0, 780.0)
        .min_size(960.0, 600.0);
    options = crate::ui::next::fonts::apply_font_specs(options);
    if let Ok(icon) = cpui::Bitmap::from_png(WINDOW_ICON_PNG) {
        options = options.icon(icon);
    }

    cpui::run(options, app)
}
