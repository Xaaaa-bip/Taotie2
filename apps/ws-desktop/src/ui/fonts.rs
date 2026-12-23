//! Font configuration: prioritized Windows CJK fonts + repository fallback + baseline-aligned monospace.

use std::path::{Path, PathBuf};

use egui::{FontData, FontDefinitions, FontFamily};

#[derive(Debug, Clone, Default)]
pub struct FontLoadReport {
    pub cjk_loaded: Vec<String>,
    pub mono_loaded: Vec<String>,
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

const WINDOWS_CJK_CANDIDATES: &[(&str, &str)] = &[
    ("cjk_msyh", r"C:\Windows\Fonts\msyh.ttc"),
    ("cjk_msyhl", r"C:\Windows\Fonts\msyhl.ttc"),
    ("cjk_simhei", r"C:\Windows\Fonts\simhei.ttf"),
    ("cjk_simsun", r"C:\Windows\Fonts\simsun.ttc"),
];

const WINDOWS_MONO_CANDIDATES: &[(&str, &str)] = &[
    ("mono_cascadia", r"C:\Windows\Fonts\CascadiaMono.ttf"),
    ("mono_consola", r"C:\Windows\Fonts\consola.ttf"),
    ("mono_cour", r"C:\Windows\Fonts\cour.ttf"),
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

/// Build `FontDefinitions` with CJK + baseline-aligned monospace fonts.
pub fn build_font_definitions() -> (FontDefinitions, FontLoadReport) {
    let mut defs = FontDefinitions::default();
    let mut report = FontLoadReport::default();

    let mut cjk_keys = Vec::new();
    for (id, raw_path) in WINDOWS_CJK_CANDIDATES {
        let path = Path::new(raw_path);
        if let Some(data) = try_read_font(path, 0.0) {
            defs.font_data.insert((*id).to_string(), data.into());
            cjk_keys.push((*id).to_string());
            report.cjk_loaded.push(raw_path.to_string());
            if cjk_keys.len() >= 2 {
                break;
            }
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

    if cjk_keys.is_empty() {
        report
            .warnings
            .push("未检测到系统或内置中文字体，部分中文字符可能回退渲染".to_string());
    }

    // Align Windows monospace baseline (`consola.ttf` / `CascadiaMono.ttf`) with YaHei CJK baseline.
    let mut mono_keys = Vec::new();
    for (id, raw_path) in WINDOWS_MONO_CANDIDATES {
        let path = Path::new(raw_path);
        if let Some(data) = try_read_font(path, 0.08_f32) {
            defs.font_data.insert((*id).to_string(), data.into());
            mono_keys.push((*id).to_string());
            report.mono_loaded.push(raw_path.to_string());
            break;
        }
    }

    if let Some(prop) = defs.families.get_mut(&FontFamily::Proportional) {
        for (offset, key) in cjk_keys.iter().enumerate() {
            prop.insert(offset, key.clone());
        }
    }

    if let Some(mono) = defs.families.get_mut(&FontFamily::Monospace) {
        for (offset, key) in mono_keys.iter().enumerate() {
            mono.insert(offset, key.clone());
        }
        for key in &cjk_keys {
            mono.push(key.clone());
        }
    }

    (defs, report)
}

pub fn configure_fonts(ctx: &egui::Context) -> FontLoadReport {
    let (defs, report) = build_font_definitions();
    ctx.set_fonts(defs);
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_cjk_and_renders_chinese_glyphs_without_tofu() {
        let ctx = egui::Context::default();
        let report = configure_fonts(&ctx);
        assert!(
            !report.cjk_loaded.is_empty(),
            "expected at least one Windows or asset CJK font, warnings: {:?}",
            report.warnings
        );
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
}
