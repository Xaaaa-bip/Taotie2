//! Font configuration: bundled CJK + mono stacks passed to cpui via `Options`.
//!
//! cpui takes font byte sources directly; system fonts are its default, with the
//! bundled Noto Sans SC and DejaVu Sans Mono guaranteeing CJK glyphs and an
//! aligned monospace stack on every platform.

use cpui::FontSpec;

const BUNDLED_CJK_FONT: &[u8] =
    include_bytes!("../../../../../assets/fonts/bundled/NotoSansSC-Regular.otf");
const BUNDLED_SYMBOL_FONT: &[u8] =
    include_bytes!("../../../../../assets/fonts/bundled/DejaVuSansMono.ttf");

#[derive(Debug, Clone, Default)]
pub struct FontLoadReport {
    pub cjk_loaded: Vec<String>,
    pub mono_loaded: Vec<String>,
    pub symbol_loaded: bool,
    pub warnings: Vec<String>,
}

impl FontLoadReport {
    pub fn primary_cjk(&self) -> &str {
        self.cjk_loaded
            .first()
            .map(String::as_str)
            .unwrap_or("builtin-fallback")
    }

    pub fn primary_mono(&self) -> &str {
        self.mono_loaded
            .first()
            .map(String::as_str)
            .unwrap_or("cpui-default-mono")
    }
}

/// Reports the font plan used by the desktop entry (see `lib.rs`).
pub fn font_report() -> FontLoadReport {
    FontLoadReport {
        cjk_loaded: vec!["NotoSansSC-Regular.otf (bundled)".into()],
        mono_loaded: vec![
            "DejaVuSansMono.ttf (bundled)".into(),
            "NotoSansSC-Regular.otf (bundled)".into(),
        ],
        symbol_loaded: true,
        warnings: Vec::new(),
    }
}

/// The proportional stack: system UI font first, bundled CJK as fallback.
pub fn apply_font_specs(options: cpui::Options) -> cpui::Options {
    options
        .font(FontSpec::Bytes(BUNDLED_CJK_FONT))
        .mono_font(FontSpec::Bytes(BUNDLED_SYMBOL_FONT))
        .mono_font(FontSpec::Bytes(BUNDLED_CJK_FONT))
}
