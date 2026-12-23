//! Payload / WebShell / Memshell Generator page backed by `ws_generator::GeneratorService`.

use std::collections::BTreeMap;

use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};

use crate::backend::{
    GeneratePayloadRequest, GeneratePayloadResponse, GeneratorCatalog, PendingResult,
    RegisterTemplateResult,
};
use crate::ui::components::{
    error_banner, format_bytes, primary_button, secondary_button, status_badge, BadgeTone,
};
use crate::ui::pages::{
    compact_toolbar, copy_with_toast, ctrl_f_pressed, desktop_tab_button, detect_code_lang,
    numbered_code_area, save_page_state, search_input_focusable, take_page_state, CodeAreaSpec,
    CodeLang,
};
use crate::ui::state::DesktopAppState;
use crate::ui::theme::Palette;

const STATE_KEY: &str = "page:generator";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TemplateCategory {
    #[default]
    Shell,
    Memshell,
    Decode,
    All,
}

impl TemplateCategory {
    fn label(self) -> &'static str {
        match self {
            TemplateCategory::All => "全部",
            TemplateCategory::Shell => "WebShell",
            TemplateCategory::Memshell => "内存马",
            TemplateCategory::Decode => "解码器",
        }
    }

    fn matches(self, tpl: &str) -> bool {
        let is_decode = tpl.contains("/decode/") || tpl.ends_with(".template");
        match self {
            TemplateCategory::All => true,
            TemplateCategory::Shell => !is_decode && !tpl.contains("memshell"),
            TemplateCategory::Memshell => tpl.contains("memshell"),
            TemplateCategory::Decode => is_decode,
        }
    }
}

fn template_sort_key(tpl: &str) -> (String, u8, String) {
    let group = tpl.split('/').next().unwrap_or("other").to_string();
    let is_decode = tpl.contains("/decode/") || tpl.ends_with(".template");
    let is_memshell = tpl.contains("memshell");
    let rank = if is_decode {
        2u8
    } else if is_memshell {
        1u8
    } else {
        0u8
    };
    (group, rank, tpl.to_string())
}

pub(crate) const SELF_DEVELOPED_TEMPLATE: &str = "wsnext/java/payload.tpl";

/// Self-developed JSP obfuscation modes exposed in the generator.
pub(crate) const JSP_OBFUSCATION_OPTIONS: &[(&str, &str)] = &[
    ("关闭", "none"),
    ("JSP/JSPX Unicode (JSPUnicode)", "jsp_unicode"),
    ("JSP转义 - Unicode", "jsp_escapes_unicode"),
    ("JSP转义 - 十进制实体", "jsp_escapes_decimal"),
    ("JSP转义 - 十六进制实体", "jsp_escapes_hex"),
    ("JSP转义 - XML标签", "jsp_escapes_xml_label"),
    ("JSP转义 - 随机混合", "jsp_escapes_random"),
    ("JSP转义 - 随机+双重混淆", "jsp_escapes_random_double"),
];

fn obfuscation_label(id: &str) -> &'static str {
    JSP_OBFUSCATION_OPTIONS
        .iter()
        .find(|(_, v)| *v == id)
        .map(|(label, _)| *label)
        .unwrap_or("关闭")
}

fn first_template_for_category(
    catalog: &GeneratorCatalog,
    cat: TemplateCategory,
) -> Option<String> {
    if matches!(cat, TemplateCategory::Shell | TemplateCategory::All)
        && catalog
            .templates
            .iter()
            .any(|t| t == SELF_DEVELOPED_TEMPLATE)
    {
        return Some(SELF_DEVELOPED_TEMPLATE.to_string());
    }
    let mut matching: Vec<&String> = catalog
        .templates
        .iter()
        .filter(|tpl| cat.matches(tpl))
        .collect();
    matching.sort_by_key(|tpl| template_sort_key(tpl));
    matching.into_iter().next().cloned()
}

fn sync_selected_to_category(state: &mut DesktopAppState, page: &mut GeneratorPageState) {
    let Some(ref cat_data) = page.catalog else {
        return;
    };
    let still_matches =
        !page.selected_template.is_empty() && page.category.matches(&page.selected_template);
    if still_matches {
        return;
    }
    if let Some(next_tpl) = first_template_for_category(cat_data, page.category) {
        select_template(state, page, next_tpl);
    } else {
        page.selected_template.clear();
        page.template_source_text = None;
        page.decode_source_text = None;
    }
}

#[derive(Default)]
struct GeneratorPageState {
    initialized: bool,
    catalog: Option<GeneratorCatalog>,
    catalog_error: Option<String>,
    category: TemplateCategory,
    template_search: String,

    selected_template: String,
    selected_codec: String,
    selected_c2_profile: String,
    seen_c2_profiles: Vec<String>,
    selected_processor: String,
    output_filename: String,
    file_type: String,

    var_key: String,
    var_pass: String,

    template_source_text: Option<String>,
    decode_source_text: Option<String>,
    show_source: bool,
    wrap_lines: bool,

    last_output: Option<GeneratePayloadResponse>,
    preview_text: String,
    preview_edited: bool,
    preview_view_truncated: bool,
    gen_error: Option<String>,

    pending_catalog: Option<PendingResult<GeneratorCatalog>>,
    pending_tpl_source: Option<PendingResult<Vec<u8>>>,
    pending_decode_source: Option<PendingResult<Vec<u8>>>,
    pending_processors: Option<PendingResult<Vec<String>>>,
    pending_generate: Option<PendingResult<GeneratePayloadResponse>>,
    pending_save_file: Option<PendingResult<usize>>,
    pending_register_tpl: Option<PendingResult<RegisterTemplateResult>>,

    filtered_processors: Vec<String>,
}

impl GeneratorPageState {
    fn ensure_defaults(&mut self) {
        if self.var_key.is_empty() {
            self.var_key = "0123456789abcdef".to_string();
        }
        if self.var_pass.is_empty() {
            self.var_pass = "pass123456".to_string();
        }
        if self.selected_processor.is_empty() {
            self.selected_processor = "none".to_string();
        }
        if self.file_type.is_empty() {
            self.file_type = "jsp".to_string();
        }
    }
}

pub fn render(ui: &mut Ui, state: &mut DesktopAppState) {
    let mut page = take_page_state::<GeneratorPageState>(state, STATE_KEY);
    page.ensure_defaults();

    if !page.initialized {
        page.initialized = true;
        page.wrap_lines = true;
        page.pending_catalog = Some(state.backend.generator_catalog());
    }

    poll_pending(state, &mut page);

    // 流量配置页保存/删除后全局 c2_profiles 会刷新；生成器目录随之自动刷新，
    // 这样新建的流量模板无需手动点「刷新」即可出现在下拉框里。
    if page.seen_c2_profiles != state.c2_profiles {
        page.seen_c2_profiles = state.c2_profiles.clone();
        if page.pending_catalog.is_none() {
            page.pending_catalog = Some(state.backend.generator_catalog());
        }
    }

    let palette = state.palette();

    if let Some(err) = page.catalog_error.clone() {
        if error_banner(ui, &palette, &err) {
            page.catalog_error = None;
        }
        ui.add_space(4.0);
    }

    if let Some(err) = page.gen_error.clone() {
        if error_banner(ui, &palette, &err) {
            page.gen_error = None;
        }
        ui.add_space(4.0);
    }

    render_generator_top_bar(ui, &palette, state, &mut page);
    ui.add_space(6.0);
    render_generator_params(ui, &palette, state, &mut page);
    ui.add_space(6.0);
    render_generator_preview(ui, &palette, state, &mut page);

    save_page_state(state, STATE_KEY, page);
}

fn poll_pending(state: &mut DesktopAppState, page: &mut GeneratorPageState) {
    if let Some(res) = PendingResult::poll_slot(&mut page.pending_catalog) {
        match res {
            Ok(cat) => {
                page.catalog_error = None;
                let default_tpl = cat
                    .templates
                    .iter()
                    .find(|t| *t == SELF_DEVELOPED_TEMPLATE)
                    .or_else(|| cat.templates.iter().find(|t| !t.ends_with(".template")))
                    .cloned()
                    .unwrap_or_default();
                let need_select = page.selected_template.is_empty()
                    || !cat.templates.contains(&page.selected_template);
                if !cat.c2_profiles.is_empty()
                    && (page.selected_c2_profile.is_empty()
                        || !cat.c2_profiles.contains(&page.selected_c2_profile))
                {
                    page.selected_c2_profile = cat.c2_profiles[0].clone();
                }
                page.filtered_processors = cat.processors.clone();
                page.catalog = Some(cat);
                if need_select && !default_tpl.is_empty() {
                    select_template(state, page, default_tpl);
                }
            }
            Err(e) => {
                page.catalog_error = Some(e.to_string());
            }
        }
    }

    if let Some(Ok(bytes)) = PendingResult::poll_slot(&mut page.pending_tpl_source) {
        page.template_source_text = Some(match std::str::from_utf8(&bytes) {
            Ok(s) => s.to_string(),
            Err(_) => format!(
                "[二进制模板: {}]\n{}",
                format_bytes(bytes.len() as u64),
                hex_preview(&bytes, 256)
            ),
        });
    }

    if let Some(Ok(bytes)) = PendingResult::poll_slot(&mut page.pending_decode_source) {
        page.decode_source_text = std::str::from_utf8(&bytes).ok().map(str::to_string);
    }

    if let Some(Ok(list)) = PendingResult::poll_slot(&mut page.pending_processors) {
        if !list.is_empty() {
            if !list.contains(&page.selected_processor) {
                page.selected_processor = list
                    .iter()
                    .find(|p| *p == "none")
                    .cloned()
                    .unwrap_or_else(|| list[0].clone());
            }
            page.filtered_processors = list;
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_generate) {
        match res {
            Ok(out) => {
                page.gen_error = None;
                let full_preview = out.preview.clone().unwrap_or_else(|| {
                    format!(
                        "[二进制载荷: {}]\n\n{}",
                        format_bytes(out.size as u64),
                        hex_preview(&out.data, 512)
                    )
                });
                const PREVIEW_CHAR_LIMIT: usize = 16_000;
                let total_chars = full_preview.chars().count();
                if total_chars > PREVIEW_CHAR_LIMIT {
                    let head: String = full_preview.chars().take(PREVIEW_CHAR_LIMIT).collect();
                    page.preview_text = format!(
                        "{head}\n\n... [预览已截断：完整载荷 {} / {} 字符，点击「保存到文件」获取完整内容]",
                        format_bytes(out.size as u64),
                        total_chars
                    );
                    page.preview_view_truncated = true;
                } else {
                    page.preview_text = full_preview;
                    page.preview_view_truncated = false;
                }
                page.preview_edited = false;
                page.last_output = Some(out);
            }
            Err(e) => {
                page.gen_error = Some(e.to_string());
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_save_file) {
        match res {
            Ok(bytes) => {
                state.toast_success(format!("已保存文件 ({})", format_bytes(bytes as u64)));
            }
            Err(e) => {
                state.toast_error(format!("保存失败: {e}"));
            }
        }
    }

    if let Some(res) = PendingResult::poll_slot(&mut page.pending_register_tpl) {
        match res {
            Ok(reg) => {
                state.toast_success(format!(
                    "已注册模板 {} ({})",
                    reg.name,
                    format_bytes(reg.size as u64)
                ));
                page.selected_template = reg.name.clone();
                page.pending_catalog = Some(state.backend.generator_catalog());
                select_template(state, page, reg.name);
            }
            Err(e) => {
                state.toast_error(format!("注册模板失败: {e}"));
            }
        }
    }
}

fn select_template(state: &mut DesktopAppState, page: &mut GeneratorPageState, tpl: String) {
    page.selected_template = tpl.clone();
    let is_self_developed = tpl == SELF_DEVELOPED_TEMPLATE || tpl.starts_with("wsnext/");
    if page.file_type.is_empty() {
        page.file_type = "jsp".to_string();
    }
    page.output_filename = if tpl.ends_with(".tpl") {
        format!("server.{}", page.file_type)
    } else {
        tpl.rsplit(['/', '\\'])
            .next()
            .unwrap_or("output.bin")
            .to_string()
    };
    page.gen_error = None;
    page.template_source_text = None;
    page.decode_source_text = None;

    if is_self_developed {
        page.selected_codec.clear();
    } else {
        let available_codecs = template_decode_codecs(page.catalog.as_ref(), &tpl);
        if available_codecs.is_empty() {
            page.selected_codec.clear();
        } else if page.selected_codec.is_empty() || !available_codecs.contains(&page.selected_codec)
        {
            page.selected_codec = available_codecs
                .iter()
                .find(|c| *c == "xor")
                .cloned()
                .unwrap_or_else(|| available_codecs[0].clone());
        }
    }

    let ext = page.output_filename.rsplit('.').next().map(str::to_string);
    page.pending_processors = Some(state.backend.list_processors(ext));
    page.pending_tpl_source = Some(state.backend.get_template_source(&tpl));
    fetch_decode_source(state, page);
}

fn fetch_decode_source(state: &mut DesktopAppState, page: &mut GeneratorPageState) {
    page.decode_source_text = None;
    if page.selected_codec.trim().is_empty() || page.selected_template.trim().is_empty() {
        return;
    }
    if let Some(dir) = page.selected_template.rsplit_once('/').map(|(d, _)| d) {
        let decode_key = format!("{dir}/decode/{}.template", page.selected_codec.trim());
        let exists = page
            .catalog
            .as_ref()
            .map(|c| c.templates.iter().any(|t| t == &decode_key))
            .unwrap_or(false);
        if exists {
            page.pending_decode_source = Some(state.backend.get_template_source(decode_key));
        }
    }
}

fn template_decode_codecs(catalog: Option<&GeneratorCatalog>, tpl: &str) -> Vec<String> {
    let Some(cat) = catalog else {
        return Vec::new();
    };
    let Some((dir, _)) = tpl.rsplit_once('/') else {
        return Vec::new();
    };
    if tpl.contains("/decode/") || tpl.contains("/memshell/") {
        return Vec::new();
    }
    let prefix = format!("{dir}/decode/");
    let mut list: Vec<String> = cat
        .templates
        .iter()
        .filter_map(|t| {
            t.strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix(".template"))
                .map(str::to_string)
        })
        .collect();
    list.sort();
    list
}

fn trigger_generate(state: &mut DesktopAppState, page: &mut GeneratorPageState) {
    if page.selected_template.trim().is_empty() {
        page.gen_error = Some("请先选择模板。".to_string());
        return;
    }
    let mut vars = BTreeMap::new();
    vars.insert("key".to_string(), page.var_key.clone());
    vars.insert("crypto_key".to_string(), page.var_key.clone());
    vars.insert("pass".to_string(), page.var_pass.clone());
    vars.insert("bind_key".to_string(), page.var_pass.clone());

    let codec = if page.selected_codec.trim().is_empty() {
        if page.selected_template.starts_with("wsnext/") {
            Some("xor".to_string())
        } else {
            None
        }
    } else {
        Some(page.selected_codec.trim().to_string())
    };
    let processor = if page.selected_processor.trim().is_empty() {
        None
    } else {
        Some(page.selected_processor.trim().to_string())
    };
    let filename = if page.output_filename.trim().is_empty() {
        None
    } else {
        Some(page.output_filename.trim().to_string())
    };
    page.gen_error = None;
    page.pending_generate = Some(state.backend.generate_payload(GeneratePayloadRequest {
        template: page.selected_template.clone(),
        codec,
        c2_profile: if page.selected_c2_profile.trim().is_empty() {
            None
        } else {
            Some(page.selected_c2_profile.trim().to_string())
        },
        obfuscate: false,
        processor,
        filename,
        vars,
        replacements: Vec::new(),
    }));
}

fn render_generator_top_bar(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut GeneratorPageState,
) {
    compact_toolbar(ui, palette, |ui| {
        let wide = ui.available_width() >= 720.0;
        let render_left =
            |ui: &mut Ui, state: &mut DesktopAppState, page: &mut GeneratorPageState| {
                let has_memshell = page
                    .catalog
                    .as_ref()
                    .map(|c| c.templates.iter().any(|t| t.contains("memshell")))
                    .unwrap_or(false);
                let has_decode = page
                    .catalog
                    .as_ref()
                    .map(|c| c.templates.iter().any(|t| t.contains("/decode/")))
                    .unwrap_or(false);
                let mut cats = vec![TemplateCategory::Shell];
                if has_memshell {
                    cats.push(TemplateCategory::Memshell);
                }
                if has_decode {
                    cats.push(TemplateCategory::Decode);
                }
                cats.push(TemplateCategory::All);
                for cat in cats {
                    if desktop_tab_button(ui, palette, cat.label(), page.category == cat).clicked()
                        && page.category != cat
                    {
                        page.category = cat;
                        sync_selected_to_category(state, page);
                    }
                }
                let focus_search = ctrl_f_pressed(ui);
                search_input_focusable(
                    ui,
                    &mut page.template_search,
                    200.0,
                    "过滤模板路径...",
                    focus_search,
                );
            };
        let render_right = |ui: &mut Ui,
                            state: &mut DesktopAppState,
                            page: &mut GeneratorPageState| {
            if secondary_button(ui, palette, "导入模板...").clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("选择本地模板文件")
                    .pick_file()
                {
                    match std::fs::read(&path) {
                        Ok(bytes) => {
                            let fname = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("custom.tpl");
                            let name = format!("custom/{fname}");
                            page.pending_register_tpl =
                                Some(state.backend.register_template(name, bytes));
                        }
                        Err(e) => state.toast_error(format!("读取失败: {e}")),
                    }
                }
            }
            if secondary_button(ui, palette, "刷新").clicked() && page.pending_catalog.is_none() {
                page.pending_catalog = Some(state.backend.generator_catalog());
            }
            let generating = page.pending_generate.is_some();
            if ui
                .add_enabled_ui(!generating && !page.selected_template.is_empty(), |ui| {
                    primary_button(ui, palette, if generating { "生成中..." } else { "生成" })
                })
                .inner
                .clicked()
            {
                trigger_generate(state, page);
            }
        };

        if wide {
            ui.horizontal(|ui| {
                render_left(ui, state, page);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    render_right(ui, state, page);
                });
            });
        } else {
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| render_left(ui, state, page));
                ui.horizontal_wrapped(|ui| render_right(ui, state, page));
            });
        }
    });
}

fn render_generator_params(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut GeneratorPageState,
) {
    let q = page.template_search.trim().to_ascii_lowercase();
    let mut grouped: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Some(ref cat) = page.catalog {
        for tpl in &cat.templates {
            if !page.category.matches(tpl) {
                continue;
            }
            if !q.is_empty() && !tpl.to_ascii_lowercase().contains(&q) {
                continue;
            }
            let root = tpl.split('/').next().unwrap_or("other").to_string();
            grouped.entry(root).or_default().push(tpl.clone());
        }
        for items in grouped.values_mut() {
            items.sort_by_key(|tpl| template_sort_key(tpl));
        }
    }

    Frame::NONE
        .fill(palette.bg_surface)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let avail_w = ui.available_width().max(480.0);
            let col_w = ((avail_w - 24.0) / 3.0).floor().max(150.0);
            let mut changed = false;
            let mut picked_tpl: Option<String> = None;

            let field_lbl = |ui: &mut Ui, txt: &str| {
                ui.label(RichText::new(txt).size(11.5).color(palette.text_muted));
            };

            // Row 1: 模板 | 编码器 | 处理器
            ui.allocate_ui_with_layout(
                egui::vec2(avail_w, 44.0),
                Layout::left_to_right(Align::TOP),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;

                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 44.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            field_lbl(ui, "当前模板");
                            let tpl_disp = if page.selected_template.is_empty() {
                                if page.pending_catalog.is_some() {
                                    "加载模板目录..."
                                } else {
                                    "选择载荷模板"
                                }
                            } else {
                                &page.selected_template
                            };
                            egui::ComboBox::from_id_salt("gen_tpl_combo")
                                .selected_text(RichText::new(tpl_disp).monospace().size(12.0))
                                .width(col_w)
                                .show_ui(ui, |ui| {
                                    if grouped.is_empty() {
                                        ui.label(
                                            RichText::new("无匹配模板")
                                                .size(12.0)
                                                .color(palette.text_muted),
                                        );
                                    } else {
                                        for (group, items) in &grouped {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{group}/ ({})",
                                                    items.len()
                                                ))
                                                .size(11.0)
                                                .strong()
                                                .color(palette.text_muted),
                                            );
                                            for item in items {
                                                let selected = page.selected_template == *item;
                                                let rel = item
                                                    .strip_prefix(&format!("{group}/"))
                                                    .unwrap_or(item);
                                                if ui
                                                    .selectable_label(
                                                        selected,
                                                        RichText::new(rel).monospace().size(12.0),
                                                    )
                                                    .clicked()
                                                {
                                                    picked_tpl = Some(item.clone());
                                                }
                                            }
                                            ui.separator();
                                        }
                                    }
                                });
                        },
                    );

                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 44.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            field_lbl(ui, "流量模板");
                            let profiles = page
                                .catalog
                                .as_ref()
                                .map(|c| c.c2_profiles.clone())
                                .unwrap_or_default();
                            let prev_profile = page.selected_c2_profile.clone();
                            let sel_label = if page.selected_c2_profile.is_empty() {
                                "选择流量模板".to_string()
                            } else {
                                page.selected_c2_profile.clone()
                            };
                            egui::ComboBox::from_id_salt("gen_c2_profile_combo")
                                .selected_text(RichText::new(sel_label).monospace().size(12.0))
                                .width(col_w)
                                .show_ui(ui, |ui| {
                                    if profiles.is_empty() {
                                        ui.label(
                                            RichText::new(
                                                "暂无 C2Profile，请先在「流量配置」中保存",
                                            )
                                            .size(11.5)
                                            .color(palette.text_muted),
                                        );
                                    }
                                    for name in profiles {
                                        ui.selectable_value(
                                            &mut page.selected_c2_profile,
                                            name.clone(),
                                            name,
                                        );
                                    }
                                });
                            if page.selected_c2_profile != prev_profile {
                                changed = true;
                            }
                        },
                    );

                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 44.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            field_lbl(ui, "文件类型");
                            let prev_type = page.file_type.clone();
                            egui::ComboBox::from_id_salt("gen_file_type_combo")
                                .selected_text(
                                    RichText::new(&page.file_type).monospace().size(12.0),
                                )
                                .width(col_w)
                                .show_ui(ui, |ui| {
                                    for ext in ["jsp", "jspx"] {
                                        ui.selectable_value(
                                            &mut page.file_type,
                                            ext.to_string(),
                                            ext,
                                        );
                                    }
                                });
                            if page.file_type != prev_type {
                                let stem = page
                                    .output_filename
                                    .rsplit_once('.')
                                    .map(|(s, _)| s.to_string())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| "server".to_string());
                                page.output_filename = format!("{stem}.{}", page.file_type);
                                changed = true;
                            }
                        },
                    );
                },
            );

            if let Some(tpl) = picked_tpl {
                select_template(state, page, tpl);
            }

            ui.add_space(4.0);

            // Row 2: 连接密码 | 通信密钥 | 输出文件名
            ui.allocate_ui_with_layout(
                egui::vec2(avail_w, 44.0),
                Layout::left_to_right(Align::TOP),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;

                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 44.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            field_lbl(ui, "连接密码");
                            ui.allocate_ui_with_layout(
                                egui::vec2(col_w, 24.0),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if fixed_rand_button(ui, palette).clicked() {
                                        page.var_pass = rand_alnum(10);
                                        changed = true;
                                    }
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 24.0],
                                            egui::TextEdit::singleline(&mut page.var_pass),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                },
                            );
                        },
                    );

                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 44.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            field_lbl(ui, "通信密钥");
                            ui.allocate_ui_with_layout(
                                egui::vec2(col_w, 24.0),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if fixed_rand_button(ui, palette).clicked() {
                                        page.var_key = rand_hex_16();
                                        changed = true;
                                    }
                                    if ui
                                        .add_sized(
                                            [ui.available_width(), 24.0],
                                            egui::TextEdit::singleline(&mut page.var_key),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                },
                            );
                        },
                    );

                    ui.allocate_ui_with_layout(
                        egui::vec2(col_w, 44.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            field_lbl(ui, "输出文件名");
                            if ui
                                .add_sized(
                                    [col_w, 24.0],
                                    egui::TextEdit::singleline(&mut page.output_filename)
                                        .hint_text("server.jsp"),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        },
                    );
                },
            );

            ui.add_space(4.0);

            // Row 3: 混淆方式与参数校验
            ui.allocate_ui_with_layout(
                egui::vec2(avail_w, 26.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    grid_label(ui, palette, "混淆方式");
                    let prev_proc = page.selected_processor.clone();
                    egui::ComboBox::from_id_salt("gen_proc_combo")
                        .selected_text(obfuscation_label(&page.selected_processor))
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for (label, id) in JSP_OBFUSCATION_OPTIONS {
                                ui.selectable_value(
                                    &mut page.selected_processor,
                                    (*id).to_string(),
                                    *label,
                                );
                            }
                        });
                    if page.selected_processor != prev_proc {
                        changed = true;
                    }

                    let mut param_hints: Vec<&'static str> = Vec::new();
                    if page.output_filename.trim().is_empty() {
                        param_hints.push("请填写输出文件名");
                    }
                    if page.var_pass.trim().is_empty() {
                        param_hints.push("连接密码不能为空");
                    }
                    if page.var_key.trim().is_empty() {
                        param_hints.push("通信密钥不能为空");
                    }
                    if !param_hints.is_empty() {
                        status_badge(ui, palette, &param_hints.join(" · "), BadgeTone::Warning);
                    }
                },
            );
        });
}

fn render_generator_preview(
    ui: &mut Ui,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut GeneratorPageState,
) {
    compact_toolbar(ui, palette, |ui| {
        let wide = ui.available_width() >= 600.0;
        let render_info = |ui: &mut Ui, page: &GeneratorPageState| {
            if let Some(ref out) = page.last_output {
                let out_lines = page.preview_text.split('\n').count().max(1);
                ui.label(
                    RichText::new(&out.filename)
                        .size(13.0)
                        .monospace()
                        .strong()
                        .color(palette.text_primary),
                );
                ui.label(
                    RichText::new(format!(
                        "· {} · {out_lines} 行",
                        format_bytes(out.size as u64)
                    ))
                    .size(12.0)
                    .color(palette.text_muted),
                );
            } else {
                ui.label(
                    RichText::new("输出预览")
                        .size(13.0)
                        .strong()
                        .color(palette.text_primary),
                );
            }
            if page.preview_edited {
                ui.label(
                    RichText::new("已手动修改")
                        .size(11.5)
                        .color(palette.warning),
                );
            }
        };
        let render_actions =
            |ui: &mut Ui, state: &mut DesktopAppState, page: &mut GeneratorPageState| {
                let can_export = page.last_output.is_some() && page.pending_save_file.is_none();
                if ui
                    .add_enabled_ui(can_export, |ui| {
                        primary_button(ui, palette, "保存到文件...")
                    })
                    .inner
                    .clicked()
                {
                    if let Some(ref out) = page.last_output {
                        let suggested = if page.output_filename.trim().is_empty() {
                            out.filename.clone()
                        } else {
                            page.output_filename.trim().to_string()
                        };
                        if let Some(path) = rfd::FileDialog::new()
                            .set_title("保存生成载荷")
                            .set_file_name(&suggested)
                            .save_file()
                        {
                            let bytes = if page.preview_edited && out.preview.is_some() {
                                page.preview_text.as_bytes().to_vec()
                            } else {
                                out.data.clone()
                            };
                            page.pending_save_file =
                                Some(state.backend.save_generated_file(path, bytes));
                        }
                    }
                }
                if ui
                    .add_enabled_ui(!page.preview_text.is_empty(), |ui| {
                        secondary_button(ui, palette, "复制到剪贴板")
                    })
                    .inner
                    .clicked()
                {
                    copy_with_toast(state, page.preview_text.clone());
                }
                ui.checkbox(&mut page.show_source, "模板源码")
                    .on_hover_text("对比查看原始模板源码");
                ui.checkbox(&mut page.wrap_lines, "自动换行")
                    .on_hover_text("切换代码预览区自动换行");
            };

        if wide {
            ui.horizontal(|ui| {
                render_info(ui, page);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    render_actions(ui, state, page);
                });
            });
        } else {
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| render_info(ui, page));
                ui.horizontal_wrapped(|ui| render_actions(ui, state, page));
            });
        }
    });

    ui.add_space(6.0);

    if let Some(ref out) = page.last_output {
        if !out.warnings.is_empty() {
            ui.label(
                RichText::new(format!("提示: {}", out.warnings.join(" | ")))
                    .size(12.0)
                    .color(palette.warning),
            );
            ui.add_space(4.0);
        }
    }

    let show_src = page.show_source && page.template_source_text.is_some();
    let body_h = (ui.available_height() - 10.0).max(200.0);
    let code_lang = if !page.selected_template.is_empty() {
        detect_code_lang(&page.selected_template)
    } else if !page.output_filename.trim().is_empty() {
        detect_code_lang(&page.output_filename)
    } else {
        CodeLang::Auto
    };

    if show_src {
        if let Some(mut src) = page.template_source_text.clone() {
            numbered_code_area(
                ui,
                palette,
                CodeAreaSpec {
                    id_salt: "gen_raw_source_scroll",
                    title: "原始模板源码",
                    editable: false,
                    show_copy: true,
                    max_height: (body_h * 0.42).max(120.0),
                    lang: code_lang,
                    wrap: page.wrap_lines,
                },
                &mut src,
                |_| {},
            );
            ui.add_space(6.0);
        }
    }

    let preview_h = if show_src {
        (body_h * 0.54).max(160.0)
    } else {
        body_h
    };
    let preview_lang = if page
        .last_output
        .as_ref()
        .is_some_and(|o| o.preview.is_none())
    {
        CodeLang::Plain
    } else {
        code_lang
    };
    if page.preview_text.is_empty() && page.last_output.is_none() {
        Frame::NONE
            .fill(palette.code_bg)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_height(preview_h);
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("请选择载荷模板与流量模板后点击「生成」查看结果。")
                        .size(12.0)
                        .color(palette.text_muted),
                );
            });
    } else {
        let line_cnt = page.preview_text.split('\n').count().max(1);
        let char_cnt = page.preview_text.chars().count();
        let changed = numbered_code_area(
            ui,
            palette,
            CodeAreaSpec {
                id_salt: "gen_preview_scroll",
                title: "生成结果预览",
                editable: !page.preview_view_truncated,
                show_copy: false,
                max_height: preview_h,
                lang: preview_lang,
                wrap: page.wrap_lines,
            },
            &mut page.preview_text,
            |ui| {
                ui.label(
                    RichText::new(format!("{line_cnt} 行 · {char_cnt} 字符"))
                        .size(11.5)
                        .color(palette.text_muted),
                );
            },
        );
        if changed {
            page.preview_edited = true;
        }
    }
}

fn grid_label(ui: &mut Ui, palette: &Palette, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(58.0, 24.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.label(RichText::new(text).size(11.5).color(palette.text_muted));
        },
    );
}

fn fixed_rand_button(ui: &mut Ui, palette: &Palette) -> egui::Response {
    ui.add_sized(
        [48.0, 24.0],
        egui::Button::new(RichText::new("随机").size(12.0).color(palette.text_primary))
            .fill(palette.bg_elevated)
            .stroke(egui::Stroke::new(1.0_f32, palette.border))
            .corner_radius(egui::CornerRadius::same(3)),
    )
}

fn rand_hex_16() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..16].to_string()
}

fn rand_alnum(len: usize) -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let raw = uuid::Uuid::new_v4().as_bytes().to_vec();
    (0..len)
        .map(|i| {
            let b = raw[i % raw.len()];
            CHARS[(b as usize) % CHARS.len()] as char
        })
        .collect()
}

fn hex_preview(bytes: &[u8], limit: usize) -> String {
    let slice = &bytes[..bytes.len().min(limit)];
    let mut out = String::new();
    for (idx, chunk) in slice.chunks(16).enumerate() {
        out.push_str(&format!("{:04x}: ", idx * 16));
        for b in chunk {
            out.push_str(&format!("{b:02x} "));
        }
        out.push('\n');
    }
    if bytes.len() > limit {
        out.push_str(&format!("... (+{} B)", bytes.len() - limit));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_developed_template_is_default() {
        let cat = GeneratorCatalog {
            templates: vec![SELF_DEVELOPED_TEMPLATE.to_string()],
            codecs: vec!["xor".to_string(), "json".to_string()],
            java_loader_codecs: Vec::new(),
            processors: vec!["none".to_string()],
            c2_profiles: vec!["default_json".to_string()],
        };
        assert_eq!(
            first_template_for_category(&cat, TemplateCategory::Shell).as_deref(),
            Some(SELF_DEVELOPED_TEMPLATE)
        );
    }

    #[test]
    fn template_decode_codecs_discovers_sibling_decode_templates() {
        let cat = GeneratorCatalog {
            templates: vec![
                "wsnext/java/payload.tpl".to_string(),
                "custom/java/decode/json.template".to_string(),
                "custom/java/decode/xor.template".to_string(),
                "custom/java/server.tpl".to_string(),
            ],
            codecs: vec!["xor".to_string()],
            java_loader_codecs: vec![],
            processors: vec!["none".to_string()],
            c2_profiles: Vec::new(),
        };
        assert_eq!(
            template_decode_codecs(Some(&cat), "custom/java/server.tpl"),
            vec!["json".to_string(), "xor".to_string()]
        );
        assert!(template_decode_codecs(Some(&cat), "wsnext/java/payload.tpl").is_empty());
    }

    #[test]
    fn random_generators_produce_expected_lengths_and_chars() {
        let h = rand_hex_16();
        assert_eq!(h.len(), 16);
        assert!(h.chars().all(|c| c.is_ascii_hexdigit()));

        let a = rand_alnum(12);
        assert_eq!(a.len(), 12);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric()));
    }

    #[test]
    fn category_switch_syncs_selected_template() {
        let backend = crate::backend::BackendHandle::new_in_memory().expect("in_memory");
        let mut state = DesktopAppState::new(backend);
        let mut page = GeneratorPageState {
            category: TemplateCategory::Shell,
            selected_template: "custom/java/server.tpl".to_string(),
            catalog: Some(GeneratorCatalog {
                templates: vec![
                    SELF_DEVELOPED_TEMPLATE.to_string(),
                    "custom/java/server.tpl".to_string(),
                    "custom/java/decode/xor.template".to_string(),
                ],
                codecs: vec!["xor".to_string()],
                java_loader_codecs: vec![],
                processors: vec!["none".to_string()],
                c2_profiles: Vec::new(),
            }),
            ..Default::default()
        };

        page.category = TemplateCategory::Decode;
        sync_selected_to_category(&mut state, &mut page);
        assert_eq!(page.selected_template, "custom/java/decode/xor.template");

        page.category = TemplateCategory::Shell;
        sync_selected_to_category(&mut state, &mut page);
        assert!(
            page.selected_template == "custom/java/server.tpl"
                || page.selected_template == SELF_DEVELOPED_TEMPLATE
        );
    }
}
