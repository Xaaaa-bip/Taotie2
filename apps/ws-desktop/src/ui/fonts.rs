//! Font configuration: Segoe UI + Windows CJK + Semibold family + repository fallback + baseline-aligned monospace.

use std::path::{Path, PathBuf};

use egui::{FontData, FontDefinitions, FontFamily};

const SEMIBOLD_FAMILY_NAME: &str = "semibold";

// Bundled fonts guarantee Chinese glyphs and UI chrome symbols on Windows, macOS and Linux
// without depending on system font directories.
const BUNDLED_CJK_FONT: &[u8] =
    include_bytes!("../../../../assets/fonts/bundled/NotoSansSC-Regular.otf");
const BUNDLED_SYMBOL_FONT: &[u8] =
    include_bytes!("../../../../assets/fonts/bundled/DejaVuSansMono.ttf");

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
            .unwrap_or("egui-default-mono")
    }
}

// Segoe UI baseline sits ~0.01em lower than Microsoft YaHei; shift up slightly for smooth CJK/Latin alignment.
const WINDOWS_LATIN_CANDIDATES: &[(&str, &str, f32)] = &[
    ("latin_segoeui", r"C:\Windows\Fonts\segoeui.ttf", -0.01),
    ("latin_sfns", "/System/Library/Fonts/SFNS.ttf", 0.0),
    (
        "latin_helvetica",
        "/System/Library/Fonts/Helvetica.ttc",
        0.0,
    ),
    (
        "latin_dejavu",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        0.0,
    ),
    (
        "latin_liberation",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        0.0,
    ),
];

const WINDOWS_LATIN_SEMIBOLD_CANDIDATES: &[(&str, &str, f32)] = &[
    ("latin_seguisb", r"C:\Windows\Fonts\seguisb.ttf", -0.01),
    (
        "latin_helveticaneue",
        "/System/Library/Fonts/HelveticaNeue.ttc",
        0.0,
    ),
    (
        "latin_dejavu_bold",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        0.0,
    ),
    (
        "latin_liberation_bold",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        0.0,
    ),
];

const WINDOWS_CJK_CANDIDATES: &[(&str, &str)] = &[
    ("cjk_msyh", r"C:\Windows\Fonts\msyh.ttc"),
    ("cjk_simhei", r"C:\Windows\Fonts\simhei.ttf"),
    ("cjk_simsun", r"C:\Windows\Fonts\simsun.ttc"),
    ("cjk_pingfang", "/System/Library/Fonts/PingFang.ttc"),
    (
        "cjk_hiragino_gb",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
    ),
    (
        "cjk_stheiti_light",
        "/System/Library/Fonts/STHeiti Light.ttc",
    ),
    (
        "cjk_stheiti_medium",
        "/System/Library/Fonts/STHeiti Medium.ttc",
    ),
    (
        "cjk_songti",
        "/System/Library/Fonts/Supplemental/Songti.ttc",
    ),
    ("cjk_arial_unicode", "/Library/Fonts/Arial Unicode.ttf"),
    (
        "cjk_noto",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    ),
    (
        "cjk_noto_truetype",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    ),
    (
        "cjk_noto_cjk",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    ),
    (
        "cjk_wqy_zenhei",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    ),
    (
        "cjk_wqy_microhei",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ),
    (
        "cjk_droid",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    ),
];

const WINDOWS_CJK_BOLD_CANDIDATES: &[(&str, &str, f32)] = &[
    ("cjk_msyhbd", r"C:\Windows\Fonts\msyhbd.ttc", 0.0),
    (
        "cjk_noto_bold",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        0.0,
    ),
    (
        "cjk_noto_bold_truetype",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Bold.ttc",
        0.0,
    ),
];

const WINDOWS_SYMBOL_CANDIDATES: &[(&str, &str, f32)] = &[
    ("sym_seguisym", r"C:\Windows\Fonts\seguisym.ttf", 0.0),
    ("sym_apple", "/System/Library/Fonts/Apple Symbols.ttf", 0.0),
    (
        "sym_dejavu",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        0.0,
    ),
];

const WINDOWS_MONO_CANDIDATES: &[(&str, &str, f32)] = &[
    ("mono_cascadia", r"C:\Windows\Fonts\CascadiaMono.ttf", 0.03),
    (
        "mono_cascadia_code",
        r"C:\Windows\Fonts\CascadiaCode.ttf",
        0.03,
    ),
    ("mono_consola", r"C:\Windows\Fonts\consola.ttf", 0.06),
    ("mono_cour", r"C:\Windows\Fonts\cour.ttf", 0.04),
    ("mono_menlo", "/System/Library/Fonts/Menlo.ttc", 0.0),
    (
        "mono_dejavu",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        0.0,
    ),
    (
        "mono_liberation",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        0.0,
    ),
];

fn fallback_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    dirs.push(PathBuf::from("assets/fonts/source-han-sans-sc"));
    dirs.push(PathBuf::from(
        "apps/ws-desktop/assets/fonts/source-han-sans-sc",
    ));
    dirs.push(PathBuf::from("../../assets/fonts/source-han-sans-sc"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("assets/fonts/source-han-sans-sc"));
            dirs.push(parent.join("../../assets/fonts/source-han-sans-sc"));
            dirs.push(parent.join("../../../assets/fonts/source-han-sans-sc"));
        }
    }
    dirs
}

fn discover_asset_cjk_fonts() -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    for dir in fallback_font_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
                    .unwrap_or(false)
            })
            .collect();
        files.sort();
        for (idx, path) in files.into_iter().enumerate() {
            let name = format!(
                "cjk_asset_{}_{}",
                idx,
                path.file_stem().and_then(|s| s.to_str()).unwrap_or("font")
            );
            found.push((name, path));
        }
        if !found.is_empty() {
            break;
        }
    }
    found
}

fn try_read_font(path: &Path, y_offset_factor: f32) -> Option<FontData> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let mut data = FontData::from_owned(bytes);
    data.tweak.y_offset_factor = y_offset_factor;
    Some(data)
}

fn static_font(bytes: &'static [u8], y_offset_factor: f32) -> FontData {
    let mut data = FontData::from_static(bytes);
    data.tweak.y_offset_factor = y_offset_factor;
    data
}

fn load_first_font(defs: &mut FontDefinitions, candidates: &[(&str, &str, f32)]) -> Option<String> {
    for &(id, raw_path, y_offset_factor) in candidates {
        let path = Path::new(raw_path);
        if let Some(data) = try_read_font(path, y_offset_factor) {
            defs.font_data.insert(id.to_string(), data.into());
            return Some(id.to_string());
        }
    }
    None
}

/// Build `FontDefinitions` with Segoe UI Latin, CJK regular, Semibold, and baseline-aligned monospace fonts.
pub fn build_font_definitions() -> (FontDefinitions, FontLoadReport) {
    let mut defs = FontDefinitions::default();
    let mut report = FontLoadReport::default();

    let builtin_prop = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let latin_key = load_first_font(&mut defs, WINDOWS_LATIN_CANDIDATES);
    let latin_semibold_key = load_first_font(&mut defs, WINDOWS_LATIN_SEMIBOLD_CANDIDATES);
    let cjk_bold_key = load_first_font(&mut defs, WINDOWS_CJK_BOLD_CANDIDATES);
    let system_symbol_key = load_first_font(&mut defs, WINDOWS_SYMBOL_CANDIDATES);
    defs.font_data.insert(
        "sym_bundled".to_string(),
        static_font(BUNDLED_SYMBOL_FONT, 0.0).into(),
    );
    let mut symbol_keys = Vec::new();
    if let Some(key) = system_symbol_key {
        symbol_keys.push(key);
    }
    symbol_keys.push("sym_bundled".to_string());
    report.symbol_loaded = true;

    // Stop after loading 1 primary CJK regular font to avoid loading duplicate regular YaHei faces.
    let mut cjk_keys = Vec::new();
    for &(id, raw_path) in WINDOWS_CJK_CANDIDATES {
        let path = Path::new(raw_path);
        if let Some(data) = try_read_font(path, 0.0) {
            defs.font_data.insert(id.to_string(), data.into());
            cjk_keys.push(id.to_string());
            report.cjk_loaded.push(raw_path.to_string());
            break;
        }
    }

    if cjk_keys.is_empty() {
        for (id, path) in discover_asset_cjk_fonts() {
            if let Some(data) = try_read_font(&path, 0.0) {
                defs.font_data.insert(id.clone(), data.into());
                cjk_keys.push(id);
                report.cjk_loaded.push(path.display().to_string());
            }
        }
    }

    // Always append the bundled CJK font as a fallback so every platform has Chinese glyphs
    // even when no system CJK font is installed.
    defs.font_data.insert(
        "cjk_bundled".to_string(),
        static_font(BUNDLED_CJK_FONT, 0.0).into(),
    );
    cjk_keys.push("cjk_bundled".to_string());
    report
        .cjk_loaded
        .push("内置: NotoSansSC-Regular.otf".to_string());

    if cjk_keys.is_empty() {
        report
            .warnings
            .push("未检测到系统或内置中文字体，部分中文字符可能回退渲染".to_string());
    }

    // Align Windows monospace baseline with YaHei CJK baseline using per-font `y_offset_factor`.
    let mut mono_keys = Vec::new();
    for &(id, raw_path, y_offset_factor) in WINDOWS_MONO_CANDIDATES {
        let path = Path::new(raw_path);
        if let Some(data) = try_read_font(path, y_offset_factor) {
            defs.font_data.insert(id.to_string(), data.into());
            mono_keys.push(id.to_string());
            report.mono_loaded.push(raw_path.to_string());
            break;
        }
    }
    if mono_keys.is_empty() {
        report
            .mono_loaded
            .push("内置: DejaVuSansMono.ttf".to_string());
    }

    // Proportional chain: [latin_segoeui?, primary_cjk..., symbol..., builtin...]
    let mut prop_chain =
        Vec::with_capacity(2 + cjk_keys.len() + symbol_keys.len() + builtin_prop.len());
    if let Some(ref key) = latin_key {
        prop_chain.push(key.clone());
    }
    prop_chain.extend(cjk_keys.iter().cloned());
    prop_chain.extend(symbol_keys.iter().cloned());
    prop_chain.extend(builtin_prop.iter().cloned());
    defs.families.insert(FontFamily::Proportional, prop_chain);

    // Unconditionally register `semibold` with full Latin + CJK + symbol + builtin fallback chain
    // so Linux/macOS/Windows environments never render tofu:
    // [latin_seguisb?, cjk_msyhbd?, latin_segoeui?, primary_cjk..., symbol..., builtin...]
    let mut semibold_chain =
        Vec::with_capacity(4 + cjk_keys.len() + symbol_keys.len() + builtin_prop.len());
    if let Some(key) = latin_semibold_key {
        semibold_chain.push(key);
    }
    if let Some(key) = cjk_bold_key {
        semibold_chain.push(key);
    }
    if let Some(key) = latin_key {
        semibold_chain.push(key);
    }
    semibold_chain.extend(cjk_keys.iter().cloned());
    semibold_chain.extend(symbol_keys.iter().cloned());
    semibold_chain.extend(builtin_prop);
    defs.families.insert(
        FontFamily::Name(SEMIBOLD_FAMILY_NAME.into()),
        semibold_chain,
    );

    if let Some(mono) = defs.families.get_mut(&FontFamily::Monospace) {
        for (offset, key) in mono_keys.iter().enumerate() {
            mono.insert(offset, key.clone());
        }
        mono.extend(cjk_keys);
        mono.extend(symbol_keys);
    }

    (defs, report)
}

pub fn configure_fonts(ctx: &egui::Context) -> FontLoadReport {
    let (defs, report) = build_font_definitions();
    ctx.set_fonts(defs);
    crate::ui::theme::mark_semibold_font_ready(ctx);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_cjk_and_renders_chinese_glyphs_without_tofu() {
        let ctx = egui::Context::default();
        let report = configure_fonts(&ctx);
        if report.cjk_loaded.is_empty() {
            eprintln!(
                "skipping CJK glyph test: no system or asset CJK font available: {:?}",
                report.warnings
            );
            return;
        }
        let prop_id = egui::FontId::new(14.0, FontFamily::Proportional);
        let mono_id = egui::FontId::new(13.0, FontFamily::Monospace);

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                let missing_prop = fonts.layout_no_wrap(
                    "\u{E001}".to_string(),
                    prop_id.clone(),
                    egui::Color32::WHITE,
                );
                let missing_uv_prop = missing_prop.rows[0].glyphs[0].uv_rect;

                let missing_mono = fonts.layout_no_wrap(
                    "\u{E001}".to_string(),
                    mono_id.clone(),
                    egui::Color32::WHITE,
                );
                let missing_uv_mono = missing_mono.rows[0].glyphs[0].uv_rect;

                for ch in ['目', '标', '终', '端', '设', '置'] {
                    let prop_galley =
                        fonts.layout_no_wrap(ch.to_string(), prop_id.clone(), egui::Color32::WHITE);
                    assert!(
                        !prop_galley.rows.is_empty() && prop_galley.size().x > 0.0,
                        "proportional font failed to shape CJK char {ch}"
                    );
                    assert_ne!(
                        prop_galley.rows[0].glyphs[0].uv_rect, missing_uv_prop,
                        "proportional font rendered tofu fallback for CJK char {ch}"
                    );

                    let mono_galley =
                        fonts.layout_no_wrap(ch.to_string(), mono_id.clone(), egui::Color32::WHITE);
                    assert!(
                        !mono_galley.rows.is_empty() && mono_galley.size().x > 0.0,
                        "monospace font failed to shape CJK char {ch}"
                    );
                    assert_ne!(
                        mono_galley.rows[0].glyphs[0].uv_rect, missing_uv_mono,
                        "monospace font rendered tofu fallback for CJK char {ch}"
                    );
                }
            });
        });
    }

    #[test]
    fn semibold_family_renders_cjk_without_tofu_and_no_msyhl() {
        assert!(
            WINDOWS_CJK_CANDIDATES.iter().all(|(id, path)| {
                !id.to_ascii_lowercase().contains("msyhl")
                    && !path.to_ascii_lowercase().contains("msyhl.ttc")
            }),
            "WINDOWS_CJK_CANDIDATES must not contain msyhl.ttc"
        );

        let (defs, build_report) = build_font_definitions();
        let semibold_family = FontFamily::Name(SEMIBOLD_FAMILY_NAME.into());
        let semibold_chain = defs
            .families
            .get(&semibold_family)
            .expect("semibold font family must be unconditionally registered");
        assert!(
            !semibold_chain.is_empty(),
            "semibold font family chain must not be empty"
        );
        assert!(
            build_report
                .cjk_loaded
                .iter()
                .all(|path| !path.to_ascii_lowercase().contains("msyhl.ttc")),
            "msyhl.ttc must not be loaded: {:?}",
            build_report.cjk_loaded
        );
        if Path::new(r"C:\Windows\Fonts\msyh.ttc").exists() {
            assert!(
                build_report
                    .cjk_loaded
                    .first()
                    .is_some_and(|p| p.to_ascii_lowercase().contains("msyh.ttc")),
                "msyh.ttc should be the primary Windows CJK font: {:?}",
                build_report.cjk_loaded
            );
        }
        assert!(
            build_report
                .cjk_loaded
                .iter()
                .any(|p| p.contains("NotoSansSC-Regular.otf")),
            "bundled CJK font must always be registered: {:?}",
            build_report.cjk_loaded
        );

        let ctx = egui::Context::default();
        let report = configure_fonts(&ctx);
        if report.cjk_loaded.is_empty() {
            eprintln!(
                "skipping semibold CJK test: no system or asset CJK font available: {:?}",
                report.warnings
            );
            return;
        }

        let semibold_id = egui::FontId::new(13.0, semibold_family);

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                let missing = fonts.layout_no_wrap(
                    "\u{E001}".to_string(),
                    semibold_id.clone(),
                    egui::Color32::WHITE,
                );
                let missing_uv = missing.rows[0].glyphs[0].uv_rect;

                for sample in ["Target 123", "目标列表测试"] {
                    let galley = fonts.layout_no_wrap(
                        sample.to_string(),
                        semibold_id.clone(),
                        egui::Color32::WHITE,
                    );
                    assert!(
                        !galley.rows.is_empty() && galley.size().x > 0.0,
                        "semibold font failed to shape sample {sample:?}"
                    );
                    let glyphs = &galley.rows[0].glyphs;
                    assert_eq!(
                        glyphs.len(),
                        sample.chars().count(),
                        "unexpected glyph count for sample {sample:?}"
                    );
                    for (ch, glyph) in sample.chars().zip(glyphs.iter()) {
                        assert_ne!(
                            glyph.uv_rect, missing_uv,
                            "semibold font rendered tofu fallback for char {ch:?} in {sample:?}"
                        );
                        if !ch.is_whitespace() {
                            assert!(
                                glyph.uv_rect.size.x > 0.0 && glyph.uv_rect.size.y > 0.0,
                                "semibold font produced empty glyph rect for char {ch:?} in {sample:?}"
                            );
                        }
                    }
                }
            });
        });
    }

    #[test]
    fn ui_chrome_symbols_render_without_tofu() {
        let ctx = egui::Context::default();
        let report = configure_fonts(&ctx);
        if !report.symbol_loaded {
            eprintln!("skipping UI chrome symbol test: no symbol-capable font available");
            return;
        }
        let prop_id = egui::FontId::new(13.0, FontFamily::Proportional);
        let semibold_id = egui::FontId::new(13.0, FontFamily::Name(SEMIBOLD_FAMILY_NAME.into()));
        let mono_id = egui::FontId::new(13.0, FontFamily::Monospace);

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.fonts(|fonts| {
                let missing_prop = fonts.layout_no_wrap(
                    "\u{E001}".to_string(),
                    prop_id.clone(),
                    egui::Color32::WHITE,
                );
                let missing_uv_prop = missing_prop.rows[0].glyphs[0].uv_rect;

                let missing_sb = fonts.layout_no_wrap(
                    "\u{E001}".to_string(),
                    semibold_id.clone(),
                    egui::Color32::WHITE,
                );
                let missing_uv_sb = missing_sb.rows[0].glyphs[0].uv_rect;

                let missing_mono = fonts.layout_no_wrap(
                    "\u{E001}".to_string(),
                    mono_id.clone(),
                    egui::Color32::WHITE,
                );
                let missing_uv_mono = missing_mono.rows[0].glyphs[0].uv_rect;

                for ch in ['×', '▼', '▲', '◀', '▶', '→', '·', '…'] {
                    let prop_galley =
                        fonts.layout_no_wrap(ch.to_string(), prop_id.clone(), egui::Color32::WHITE);
                    assert!(
                        !prop_galley.rows.is_empty() && prop_galley.size().x > 0.0,
                        "proportional font failed to shape UI chrome symbol {ch:?}"
                    );
                    let prop_uv = prop_galley.rows[0].glyphs[0].uv_rect;
                    assert_ne!(
                        prop_uv, missing_uv_prop,
                        "proportional font rendered tofu fallback for UI chrome symbol {ch:?}"
                    );
                    assert!(
                        prop_uv.size.x > 0.0 && prop_uv.size.y > 0.0,
                        "proportional font produced empty glyph rect for UI chrome symbol {ch:?}"
                    );

                    let sb_galley = fonts.layout_no_wrap(
                        ch.to_string(),
                        semibold_id.clone(),
                        egui::Color32::WHITE,
                    );
                    assert!(
                        !sb_galley.rows.is_empty() && sb_galley.size().x > 0.0,
                        "semibold font failed to shape UI chrome symbol {ch:?}"
                    );
                    let sb_uv = sb_galley.rows[0].glyphs[0].uv_rect;
                    assert_ne!(
                        sb_uv, missing_uv_sb,
                        "semibold font rendered tofu fallback for UI chrome symbol {ch:?}"
                    );

                    let mono_galley =
                        fonts.layout_no_wrap(ch.to_string(), mono_id.clone(), egui::Color32::WHITE);
                    assert!(
                        !mono_galley.rows.is_empty() && mono_galley.size().x > 0.0,
                        "monospace font failed to shape UI chrome symbol {ch:?}"
                    );
                    let mono_uv = mono_galley.rows[0].glyphs[0].uv_rect;
                    assert_ne!(
                        mono_uv, missing_uv_mono,
                        "monospace font rendered tofu fallback for UI chrome symbol {ch:?}"
                    );
                }
            });
        });
    }
}
