//! Payload / WebShell / Memshell Generator page backed by `ws_generator::GeneratorService`
//! (cpui port of the egui page, layout preserved).

use std::collections::BTreeMap;

use cpui::{FileDialog, Key, Shortcut, Ui};

use crate::backend::{
    CSharpObfuscateOptions, CSharpUnicodeCase, GenerateInfoEntry, GeneratePayloadRequest,
    GeneratePayloadResponse, GeneratorCatalog, PendingResult,
};
use crate::ui::next::code_editor;
use crate::ui::next::code_highlight::CodeLang;
use crate::ui::next::components;
use crate::ui::next::state::{DesktopAppState, ToolWindowKind, UiEvent};
use crate::ui::next::theme::Palette;

const STATE_KEY: &str = "page:generator";
const PREVIEW_CHAR_LIMIT: usize = 16_000;
const WIDE_SPLIT_THRESHOLD: f32 = 960.0;
const SAVE_DIALOG_KEY: &str = "desktop_generator_save_payload";
const NARROW_CODE_H: f32 = 380.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TemplateCategory {
    #[default]
    Shell,
    Memshell,
    Decode,
}

impl TemplateCategory {
    fn label(self) -> &'static str {
        match self {
            TemplateCategory::Shell => "WebShell",
            TemplateCategory::Memshell => "内存马",
            TemplateCategory::Decode => "解码器",
        }
    }

    fn matches(self, tpl: &str) -> bool {
        let is_decode = tpl.contains("/decode/") || tpl.ends_with(".template");
        match self {
            TemplateCategory::Shell => !is_decode && !tpl.contains("memshell"),
            TemplateCategory::Memshell => tpl.contains("memshell"),
            TemplateCategory::Decode => is_decode,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TemplateLanguage {
    #[default]
    Java,
    CSharp,
    NetCore,
    NodeJs,
}

impl TemplateLanguage {
    const ALL_OPTIONS: &'static [TemplateLanguage] = &[
        TemplateLanguage::Java,
        TemplateLanguage::CSharp,
        TemplateLanguage::NetCore,
        TemplateLanguage::NodeJs,
    ];

    fn family(self) -> &'static ws_family::FamilySpec {
        ws_family::family(self.family_id())
    }

    fn family_id(self) -> ws_family::FamilyId {
        match self {
            TemplateLanguage::Java => ws_family::FamilyId::Java,
            TemplateLanguage::CSharp => ws_family::FamilyId::CSharp,
            TemplateLanguage::NetCore => ws_family::FamilyId::NetCore,
            TemplateLanguage::NodeJs => ws_family::FamilyId::NodeJs,
        }
    }

    fn from_family_id(id: ws_family::FamilyId) -> Self {
        match id {
            ws_family::FamilyId::Java => TemplateLanguage::Java,
            ws_family::FamilyId::CSharp => TemplateLanguage::CSharp,
            ws_family::FamilyId::NetCore => TemplateLanguage::NetCore,
            ws_family::FamilyId::NodeJs => TemplateLanguage::NodeJs,
        }
    }

    fn label(self) -> &'static str {
        self.family().short_name()
    }

    fn matches(self, tpl: &str) -> bool {
        template_language(tpl) == Some(self)
    }

    fn file_types(self) -> Vec<&'static str> {
        self.family().payload_exts()
    }
}

/// Infers the target language of a template from the family registry, falling back to
/// path/extension hints for user-registered custom templates.
fn template_language(tpl: &str) -> Option<TemplateLanguage> {
    let lower = tpl.trim().to_ascii_lowercase();
    if let Some(fam) = ws_family::family_for_template(&lower) {
        return Some(TemplateLanguage::from_family_id(fam.id));
    }
    for fam in ws_family::builtin_families() {
        let folder = fam.template_prefix.rsplit('/').next().unwrap_or("");
        if lower
            .split(['/', '\\'])
            .any(|seg| seg == fam.id.as_str() || seg == folder)
        {
            return Some(TemplateLanguage::from_family_id(fam.id));
        }
    }
    let ext = lower.rsplit('.').next().unwrap_or("");
    if let Some(fam) = ws_family::family_for_container(ext) {
        return Some(TemplateLanguage::from_family_id(fam.id));
    }
    if lower.ends_with(".cs") {
        Some(TemplateLanguage::CSharp)
    } else if lower.ends_with(".java") {
        Some(TemplateLanguage::Java)
    } else {
        None
    }
}

fn is_memshell_template(tpl: &str) -> bool {
    tpl.contains("/memshell/") || tpl == "memshell"
}

fn memshell_component_label(component: &str) -> &'static str {
    match component {
        "filter" => "Filter",
        "servlet" => "Servlet",
        "listener" => "Listener",
        "valve" => "Valve",
        "controller" => "Controller",
        "interceptor" => "Interceptor",
        other => {
            if other.eq_ignore_ascii_case("filter") {
                "Filter"
            } else if other.eq_ignore_ascii_case("servlet") {
                "Servlet"
            } else if other.eq_ignore_ascii_case("listener") {
                "Listener"
            } else if other.eq_ignore_ascii_case("valve") {
                "Valve"
            } else if other.eq_ignore_ascii_case("controller") {
                "Controller"
            } else if other.eq_ignore_ascii_case("interceptor") {
                "Interceptor"
            } else {
                "Component"
            }
        }
    }
}

fn set_memshell_defaults(page: &mut GeneratorPageState) {
    if page.memshell_container.trim().is_empty() {
        page.memshell_container = "tomcat".to_string();
    }
    let container = page.memshell_container.trim().to_ascii_lowercase();
    let valid = ws_generator::supported_components(&container).unwrap_or(&[]);
    if valid.is_empty() {
        page.memshell_container = "tomcat".to_string();
    }
    let comps = ws_generator::supported_components(&page.memshell_container).unwrap_or(&[]);
    if !comps.contains(&page.memshell_component.as_str()) {
        page.memshell_component = comps
            .first()
            .map(|s| (*s).to_string())
            .unwrap_or_else(|| "filter".to_string());
    }
    if !matches!(page.memshell_output_format.as_str(), "class" | "base64") {
        page.memshell_output_format = "class".to_string();
    }
}

fn sync_memshell_output(page: &mut GeneratorPageState) {
    set_memshell_defaults(page);
    let ext = if page.memshell_output_format == "base64" {
        "txt"
    } else {
        "class"
    };
    page.file_type = ext.to_string();
    page.output_filename = format!(
        "{}_{}.{}",
        page.memshell_container.trim().to_ascii_lowercase(),
        page.memshell_component.trim().to_ascii_lowercase(),
        ext
    );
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
pub(crate) const SELF_DEVELOPED_CSHARP_TEMPLATE: &str = "wsnext/csharp/payload.tpl";
pub(crate) const SELF_DEVELOPED_NETCORE_TEMPLATE: &str = "wsnext/net_core/payload.tpl";
pub(crate) const SELF_DEVELOPED_NODEJS_TEMPLATE: &str = "wsnext/nodejs/payload.tpl";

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

fn obfuscation_label(id: &str) -> &str {
    if let Some((label, _)) = JSP_OBFUSCATION_OPTIONS.iter().find(|(_, v)| *v == id) {
        return label;
    }
    match id {
        "" | "none" => "关闭",
        "jsp_none" => "JSP 原样 (jsp_none)",
        "jsp_escapes" => "JSP 转义 (jsp_escapes)",
        other => other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PreviewTab {
    #[default]
    Output,
    TemplateSource,
    DecodeSource,
}

impl PreviewTab {
    fn label(self) -> &'static str {
        match self {
            PreviewTab::Output => "生成结果",
            PreviewTab::TemplateSource => "模板源码",
            PreviewTab::DecodeSource => "解码器源码",
        }
    }
}

fn filename_extension(filename: &str) -> Option<String> {
    let trimmed = filename.trim();
    let (_, ext) = trimmed.rsplit_once('.')?;
    let ext = ext.trim().to_ascii_lowercase();
    if ext.is_empty() || ext.contains('/') || ext.contains('\\') {
        None
    } else {
        Some(ext)
    }
}

fn format_full_output_text(out: &GeneratePayloadResponse) -> String {
    out.preview.clone().unwrap_or_else(|| {
        format!(
            "[二进制载荷: {}]\n\n{}",
            format_bytes(out.size as u64),
            hex_preview(&out.data, 512)
        )
    })
}

/// Returns the complete payload text to copy for the Output tab.
/// When not manually edited, always returns the full generated payload
/// (`out.preview`) rather than any truncated display slice.
fn payload_text_to_copy(page: &GeneratorPageState) -> Option<String> {
    if page.preview_edited {
        return (!page.preview_text.is_empty()).then(|| page.preview_text.clone());
    }
    if let Some(ref out) = page.last_output {
        return Some(format_full_output_text(out));
    }
    (!page.preview_text.is_empty()).then(|| page.preview_text.clone())
}

/// Preview tabs that actually have content for the selected template:
/// self-developed / memshell templates are generated dynamically and have no real
/// template source or independent decoder source file.
fn preview_tabs_for(page: &GeneratorPageState) -> Vec<PreviewTab> {
    let tpl = page.selected_template.trim();
    let is_memshell = is_memshell_template(tpl);
    let mut tabs = vec![PreviewTab::Output];
    if !is_memshell && !tpl.is_empty() && !tpl.starts_with("wsnext/") {
        tabs.push(PreviewTab::TemplateSource);
    }
    if !is_memshell && !template_decode_codecs(page.catalog.as_ref(), tpl).is_empty() {
        tabs.push(PreviewTab::DecodeSource);
    }
    tabs
}

fn format_credentials_snippet(page: &GeneratorPageState) -> String {
    let mut lines = vec![
        format!("pass: {}", page.var_pass.trim()),
        format!("key: {}", page.var_key.trim()),
    ];
    if !page.selected_c2_profile.trim().is_empty() {
        lines.push(format!("c2_profile: {}", page.selected_c2_profile.trim()));
    }
    if !page.output_filename.trim().is_empty() {
        lines.push(format!("filename: {}", page.output_filename.trim()));
    }
    lines.join("\n")
}

fn available_categories(
    catalog: Option<&GeneratorCatalog>,
    lang: TemplateLanguage,
) -> Vec<TemplateCategory> {
    let mut cats = vec![TemplateCategory::Shell];
    if let Some(cat) = catalog {
        let has_memshell = cat
            .templates
            .iter()
            .any(|t| lang.matches(t) && TemplateCategory::Memshell.matches(t));
        let has_decode = cat
            .templates
            .iter()
            .any(|t| lang.matches(t) && TemplateCategory::Decode.matches(t));
        if has_memshell {
            cats.push(TemplateCategory::Memshell);
        }
        if has_decode {
            cats.push(TemplateCategory::Decode);
        }
    }
    cats
}

fn first_template_for_category(
    catalog: &GeneratorCatalog,
    cat: TemplateCategory,
    lang: TemplateLanguage,
) -> Option<String> {
    if matches!(cat, TemplateCategory::Shell) {
        let preferred = match lang {
            TemplateLanguage::CSharp => SELF_DEVELOPED_CSHARP_TEMPLATE,
            TemplateLanguage::NetCore => SELF_DEVELOPED_NETCORE_TEMPLATE,
            TemplateLanguage::NodeJs => SELF_DEVELOPED_NODEJS_TEMPLATE,
            TemplateLanguage::Java => SELF_DEVELOPED_TEMPLATE,
        };
        if lang.matches(preferred) && catalog.templates.iter().any(|t| t == preferred) {
            return Some(preferred.to_string());
        }
    }
    let mut matching: Vec<&String> = catalog
        .templates
        .iter()
        .filter(|tpl| lang.matches(tpl) && cat.matches(tpl))
        .collect();
    matching.sort_by_key(|tpl| template_sort_key(tpl));
    matching.into_iter().next().cloned()
}

fn sync_selected_to_category(state: &mut DesktopAppState, page: &mut GeneratorPageState) {
    let Some(ref cat_data) = page.catalog else {
        return;
    };
    let still_matches = !page.selected_template.is_empty()
        && page.category.matches(&page.selected_template)
        && page.language.matches(&page.selected_template);
    if still_matches {
        return;
    }
    if let Some(next_tpl) = first_template_for_category(cat_data, page.category, page.language) {
        select_template(state, page, next_tpl);
    } else {
        if !page.selected_template.is_empty() {
            page.mark_params_dirty();
        }
        page.selected_template.clear();
        page.template_source_text = None;
        page.decode_source_text = None;
        if let Some(first) = page.language.file_types().first() {
            if !page
                .language
                .file_types()
                .contains(&page.file_type.as_str())
            {
                page.file_type = (*first).to_string();
                if let Some((stem, _)) = page.output_filename.rsplit_once('.') {
                    page.output_filename = format!("{stem}.{}", page.file_type);
                }
            }
        }
    }
}

#[derive(Default)]
struct GeneratorPageState {
    initialized: bool,
    catalog: Option<GeneratorCatalog>,
    catalog_error: Option<String>,
    category: TemplateCategory,
    language: TemplateLanguage,
    template_search: String,

    selected_template: String,
    selected_codec: String,
    selected_c2_profile: String,
    seen_c2_profiles: Vec<String>,
    selected_processor: String,
    obfuscate: bool,
    csharp_opts_init: bool,
    csharp_strings: bool,
    csharp_identifiers: bool,
    csharp_invisible: bool,
    csharp_unicode_case: CSharpUnicodeCase,
    csharp_comments: bool,
    output_filename: String,
    file_type: String,

    memshell_container: String,
    memshell_component: String,
    memshell_url_pattern: String,
    memshell_filter_name: String,
    memshell_header_key: String,
    memshell_header_value: String,
    memshell_runtime_key: String,
    memshell_output_format: String,

    var_key: String,
    var_pass: String,

    template_source_text: Option<String>,
    decode_source_text: Option<String>,
    preview_tab: PreviewTab,
    params_dirty: bool,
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
        if self.memshell_container.is_empty() {
            self.memshell_container = "tomcat".to_string();
        }
        if self.memshell_component.is_empty() {
            self.memshell_component = "filter".to_string();
        }
        if self.memshell_output_format.is_empty() {
            self.memshell_output_format = "class".to_string();
        }
        set_memshell_defaults(self);
        if !self.csharp_opts_init {
            self.csharp_opts_init = true;
            let defaults = CSharpObfuscateOptions::default();
            self.csharp_strings = defaults.strings;
            self.csharp_identifiers = defaults.identifiers;
            self.csharp_invisible = defaults.invisible;
            self.csharp_unicode_case = defaults.unicode_case;
            self.csharp_comments = defaults.comments;
        }
    }

    fn csharp_obfuscate_options(&self) -> Option<CSharpObfuscateOptions> {
        if !self.obfuscate {
            return None;
        }
        Some(CSharpObfuscateOptions {
            strings: self.csharp_strings,
            identifiers: self.csharp_identifiers,
            invisible: self.csharp_invisible,
            unicode_case: self.csharp_unicode_case,
            comments: self.csharp_comments,
        })
    }

    fn mark_params_dirty(&mut self) {
        if self.last_output.is_some() {
            self.params_dirty = true;
        }
    }

    fn apply_generated_output(&mut self, out: GeneratePayloadResponse) {
        self.gen_error = None;
        let full_preview = format_full_output_text(&out);
        let total_chars = full_preview.chars().count();
        if total_chars > PREVIEW_CHAR_LIMIT {
            let head: String = full_preview.chars().take(PREVIEW_CHAR_LIMIT).collect();
            self.preview_text = format!(
                "{head}\n\n... [预览已截断：完整载荷 {} / {} 字符，点击「保存...」或「复制」获取完整内容]",
                format_bytes(out.size as u64),
                total_chars
            );
            self.preview_view_truncated = true;
        } else {
            self.preview_text = full_preview;
            self.preview_view_truncated = false;
        }
        self.preview_edited = false;
        self.params_dirty = false;
        self.preview_tab = PreviewTab::Output;
        self.last_output = Some(out);
    }

    fn clear_generation(&mut self) {
        self.last_output = None;
        self.preview_text.clear();
        self.preview_edited = false;
        self.preview_view_truncated = false;
        self.params_dirty = false;
        self.gen_error = None;
        self.preview_tab = PreviewTab::Output;
        self.pending_generate = None;
    }

    fn restore_preview_from_output(&mut self) {
        if let Some(out) = self.last_output.clone() {
            let dirty = self.params_dirty;
            self.apply_generated_output(out);
            self.params_dirty = dirty;
        }
    }
}

/// Clear the cached generated result/info for the generator page (called when the
/// generator tool window is freshly opened, so stale results are not shown again).
pub(crate) fn clear_generation_result(state: &mut DesktopAppState) {
    let page = state
        .pages_store
        .get_or_default::<GeneratorPageState>(STATE_KEY);
    page.clear_generation();
}

pub fn render(ui: &mut Ui<'_>, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let mut page = take_page_state(state);
    page.ensure_defaults();

    if !page.initialized {
        page.initialized = true;
        page.wrap_lines = true;
        // Default JSP string/identifier obfuscation on so fresh payloads avoid
        // static WebShell signatures without requiring manual selection.
        page.obfuscate = true;
        page.pending_catalog = Some(backend.generator_catalog());
    }

    poll_pending(state, &mut page);

    // 流量配置页保存/删除后全局 c2_profiles 会刷新；生成器目录随之自动刷新，
    // 这样新建的流量模板无需手动点「刷新」即可出现在下拉框里。
    if page.seen_c2_profiles != state.c2_profiles {
        page.seen_c2_profiles = state.c2_profiles.clone();
        if page.pending_catalog.is_none() {
            page.pending_catalog = Some(backend.generator_catalog());
        }
    }

    // 保存对话框结果（cpui 文件对话框为非阻塞）。
    if let Some(path) = ui
        .file_dialog_result(SAVE_DIALOG_KEY)
        .and_then(|paths| paths.first().cloned())
    {
        if page.pending_save_file.is_none() {
            if let Some(out) = page.last_output.as_ref() {
                let bytes = if page.preview_edited && out.preview.is_some() {
                    page.preview_text.as_bytes().to_vec()
                } else {
                    out.data.clone()
                };
                page.pending_save_file = Some(backend.save_generated_file(path, bytes));
            }
        }
    }

    // 快捷键：Ctrl+Enter 生成、Ctrl+S 保存生成载荷
    let generating = page.pending_generate.is_some();
    if !generating
        && !page.selected_template.is_empty()
        && ui.shortcut_pressed(Shortcut::command(Key::Enter))
    {
        trigger_generate(state, &mut page);
    }
    if page.last_output.is_some()
        && page.pending_save_file.is_none()
        && ui.shortcut_pressed(Shortcut::command('s'))
    {
        request_save_payload(ui, &page);
    }

    render_generator_top_bar(ui, &palette, state, &mut page);

    if let Some(err) = page.catalog_error.clone() {
        if error_banner(ui, &palette, &err) {
            page.catalog_error = None;
        }
    }
    if let Some(err) = page.gen_error.clone() {
        if error_banner(ui, &palette, &err) {
            page.gen_error = None;
        }
    }

    let avail_w = ui.available_width();
    if avail_w >= WIDE_SPLIT_THRESHOLD {
        let left_w = (avail_w * 0.32).clamp(330.0, 384.0);
        ui.row().fill().children(|ui| {
            // Left parameter column with scrollable fields + pinned bottom action strip
            ui.column().w(left_w).h_fill().children(|ui| {
                ui.column().fill().px(10).pt(10).pb(6).children(|ui| {
                    ui.scroll().fill().children(|ui| {
                        render_generator_params(ui, &palette, state, &mut page);
                    });
                });
                components::hline(ui, &palette);
                ui.column()
                    .w_fill()
                    .bg(palette.bg_surface)
                    .px(10)
                    .py(7)
                    .children(|ui| {
                        render_generator_params_footer(ui, &palette, state, &page);
                    });
            });
            ui.vertical_separator();
            // Right full-height code inspector column
            ui.column().fill().px(10).py(8).children(|ui| {
                render_generator_preview(ui, &palette, state, &mut page, None);
            });
        });
    } else {
        ui.scroll().fill().children(|ui| {
            ui.column()
                .w_fill()
                .px(10)
                .py(8)
                .gap(0)
                .children(|ui| {
                    render_generator_params(ui, &palette, state, &mut page);
                    components::hline(ui, &palette);
                    ui.column().w_fill().py(7).children(|ui| {
                        render_generator_params_footer(ui, &palette, state, &page);
                    });
                    components::hline(ui, &palette);
                    render_generator_preview(
                        ui,
                        &palette,
                        state,
                        &mut page,
                        Some(NARROW_CODE_H),
                    );
                });
        });
    }

    save_page_state(state, page);
}

fn take_page_state(state: &mut DesktopAppState) -> GeneratorPageState {
    std::mem::take(state.pages_store.get_or_default::<GeneratorPageState>(STATE_KEY))
}

fn save_page_state(state: &mut DesktopAppState, page: GeneratorPageState) {
    *state.pages_store.get_or_default::<GeneratorPageState>(STATE_KEY) = page;
}

fn poll_pending(state: &mut DesktopAppState, page: &mut GeneratorPageState) {
    if let Some(res) = PendingResult::poll_slot(&mut page.pending_catalog) {
        match res {
            Ok(cat) => {
                page.catalog_error = None;
                let default_tpl = first_template_for_category(&cat, page.category, page.language)
                    .or_else(|| {
                        cat.templates
                            .iter()
                            .find(|t| *t == SELF_DEVELOPED_TEMPLATE)
                            .cloned()
                    })
                    .or_else(|| {
                        cat.templates
                            .iter()
                            .find(|t| !t.ends_with(".template"))
                            .cloned()
                    })
                    .unwrap_or_default();
                let need_select = page.selected_template.is_empty()
                    || !cat.templates.contains(&page.selected_template);
                page.filtered_processors = cat.processors.clone();
                page.catalog = Some(cat);
                if need_select && !default_tpl.is_empty() {
                    select_template(state, page, default_tpl);
                }
                let current_tpl = page.selected_template.clone();
                sync_c2_profile_for_template(page, &current_tpl);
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
        page.decode_source_text = Some(match std::str::from_utf8(&bytes) {
            Ok(s) => s.to_string(),
            Err(_) => format!(
                "[二进制解码器: {}]\n{}",
                format_bytes(bytes.len() as u64),
                hex_preview(&bytes, 256)
            ),
        });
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
                page.apply_generated_output(out);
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
}

fn sync_processors_for_filename(state: &mut DesktopAppState, page: &mut GeneratorPageState) {
    let ext = filename_extension(&page.output_filename);
    page.pending_processors = Some(state.backend.list_processors(ext));
}

fn select_template(state: &mut DesktopAppState, page: &mut GeneratorPageState, tpl: String) {
    let tpl_changed = page.selected_template != tpl;
    page.selected_template = tpl.clone();
    if tpl_changed {
        page.clear_generation();
    }
    let is_self_developed = tpl == SELF_DEVELOPED_TEMPLATE
        || tpl == SELF_DEVELOPED_CSHARP_TEMPLATE
        || tpl == SELF_DEVELOPED_NETCORE_TEMPLATE
        || tpl == SELF_DEVELOPED_NODEJS_TEMPLATE
        || tpl.starts_with("wsnext/");
    if is_memshell_template(&tpl) {
        sync_memshell_output(page);
    } else {
        if let Some(lang) = template_language(&tpl) {
            if !lang.file_types().contains(&page.file_type.as_str()) {
                page.file_type = lang.file_types()[0].to_string();
            }
        } else if page.file_type.is_empty() {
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
        if let Some(ext @ ("jsp" | "jspx" | "aspx" | "ashx" | "asmx" | "soap" | "cshtml")) =
            filename_extension(&page.output_filename).as_deref()
        {
            page.file_type = ext.to_string();
        }
    }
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

    sync_processors_for_filename(state, page);
    sync_c2_profile_for_template(page, &tpl);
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

/// C2 profiles usable for the given template language. Node.js hides profiles
/// containing chain steps the Node payload template cannot implement.
fn available_c2_profiles(catalog: Option<&GeneratorCatalog>, tpl: &str) -> Vec<String> {
    let Some(cat) = catalog else {
        return Vec::new();
    };
    if template_language(tpl) == Some(TemplateLanguage::NodeJs) {
        cat.nodejs_c2_profiles.clone()
    } else {
        cat.c2_profiles.clone()
    }
}

fn sync_c2_profile_for_template(page: &mut GeneratorPageState, tpl: &str) {
    let profiles = available_c2_profiles(page.catalog.as_ref(), tpl);
    if profiles.is_empty() {
        page.selected_c2_profile.clear();
    } else if !profiles.contains(&page.selected_c2_profile) {
        page.selected_c2_profile = profiles[0].clone();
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
    if is_memshell_template(&page.selected_template) {
        set_memshell_defaults(page);
        vars.insert(
            "memshell_container".to_string(),
            page.memshell_container.trim().to_ascii_lowercase(),
        );
        vars.insert(
            "memshell_component".to_string(),
            page.memshell_component.trim().to_ascii_lowercase(),
        );
        vars.insert(
            "memshell_url_pattern".to_string(),
            page.memshell_url_pattern.trim().to_string(),
        );
        vars.insert(
            "memshell_filter_name".to_string(),
            page.memshell_filter_name.trim().to_string(),
        );
        vars.insert(
            "memshell_header_key".to_string(),
            page.memshell_header_key.trim().to_string(),
        );
        vars.insert(
            "memshell_header_value".to_string(),
            page.memshell_header_value.trim().to_string(),
        );
        vars.insert(
            "memshell_runtime_key".to_string(),
            page.memshell_runtime_key.trim().to_string(),
        );
        vars.insert(
            "memshell_output_format".to_string(),
            page.memshell_output_format.clone(),
        );
    }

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
    let csharp_obfuscate = matches!(
        template_language(&page.selected_template),
        Some(TemplateLanguage::CSharp | TemplateLanguage::NetCore)
    )
    .then(|| page.csharp_obfuscate_options())
    .flatten();
    page.pending_generate = Some(state.backend.generate_payload(GeneratePayloadRequest {
        template: page.selected_template.clone(),
        codec,
        c2_profile: if page.selected_c2_profile.trim().is_empty() {
            None
        } else {
            Some(page.selected_c2_profile.trim().to_string())
        },
        obfuscate: page.obfuscate,
        csharp_obfuscate,
        processor,
        filename,
        vars,
        replacements: Vec::new(),
    }));
}

fn request_save_payload(ui: &mut Ui<'_>, page: &GeneratorPageState) {
    let Some(out) = page.last_output.as_ref() else {
        return;
    };
    if page.pending_save_file.is_some() {
        return;
    }
    let suggested = if page.output_filename.trim().is_empty() {
        out.filename.clone()
    } else {
        page.output_filename.trim().to_string()
    };
    ui.show_file_dialog(
        SAVE_DIALOG_KEY,
        FileDialog::save_file()
            .title("保存生成载荷")
            .file_name(suggested),
    );
}

fn error_banner(ui: &mut Ui<'_>, palette: &Palette, message: &str) -> bool {
    let mut closed = false;
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .px(12)
        .py(4)
        .children(|ui| {
            ui.text(message).text_sm().text_color(palette.danger);
            ui.spacer();
            if ui.button("关闭").outline().small().clicked() {
                closed = true;
            }
        });
    closed
}

fn render_generator_top_bar(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut GeneratorPageState,
) {
    let mut do_refresh = false;
    let mut do_generate = false;
    let generating = page.pending_generate.is_some();
    let can_generate = !generating && !page.selected_template.is_empty();
    let cats = available_categories(page.catalog.as_ref(), page.language);

    components::toolbar_strip(ui, palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(14)
            .gap(6)
            .children(|ui| {
                for cat in &cats {
                    let tab_label = if let Some(ref catalog) = page.catalog {
                        let count = catalog
                            .templates
                            .iter()
                            .filter(|t| page.language.matches(t) && cat.matches(t))
                            .count();
                        format!("{} ({count})", cat.label())
                    } else {
                        cat.label().to_string()
                    };
                    let active = page.category == *cat;
                    let btn = ui.button(tab_label).small();
                    let btn = if active { btn.primary() } else { btn.ghost() };
                    if btn.clicked() && page.category != *cat {
                        page.category = *cat;
                        sync_selected_to_category(state, page);
                    }
                }
                ui.vertical_separator();
                ui.text_input(&mut page.template_search)
                    .w(184.0)
                    .small()
                    .placeholder("过滤模板路径...");

                ui.spacer();
                if ui
                    .button("刷新")
                    .outline()
                    .small()
                    .clicked()
                {
                    do_refresh = true;
                }
                if ui
                    .button(if generating {
                        "生成中..."
                    } else {
                        "生成 (Ctrl+Enter)"
                    })
                    .primary()
                    .small()
                    .disabled(!can_generate)
                    .tooltip("生成载荷 (Ctrl+Enter)")
                    .clicked()
                {
                    do_generate = true;
                }
            });
    });

    if do_refresh && page.pending_catalog.is_none() {
        page.pending_catalog = Some(state.backend.generator_catalog());
    }
    if do_generate {
        trigger_generate(state, page);
    }
}

fn field_label(ui: &mut Ui<'_>, palette: &Palette, text: &str, required: bool, missing: bool) {
    ui.row()
        .w_fill()
        .items_center()
        .gap(3)
        .children(|ui| {
            ui.text(text)
                .text_sm()
                .text_color(palette.text_muted);
            if required {
                ui.text("*")
                    .font_semibold()
                    .text_sm()
                    .text_color(palette.danger);
            }
            if missing {
                ui.text("必填")
                    .font_semibold()
                    .text_sm()
                    .text_color(palette.danger);
            }
        });
}

fn render_memshell_params(ui: &mut Ui<'_>, palette: &Palette, page: &mut GeneratorPageState) {
    set_memshell_defaults(page);
    let avail = ui.available_width();
    let col_w = ((avail - 8.0) * 0.5).floor().max(120.0);

    ui.row().w_fill().gap(8).children(|ui| {
        ui.column().w(col_w).gap(3).children(|ui| {
            field_label(ui, palette, "中间件 / 框架", false, false);
            let prev_container = page.memshell_container.clone();
            let opts: Vec<(String, String)> = ws_generator::CONTAINERS
                .iter()
                .map(|(id, label, _)| ((*id).to_string(), (*label).to_string()))
                .collect();
            ui.select(&mut page.memshell_container, &opts)
                .w(col_w)
                .small();
            if page.memshell_container != prev_container {
                set_memshell_defaults(page);
                sync_memshell_output(page);
                page.mark_params_dirty();
            }
        });
        ui.column().w(col_w).gap(3).children(|ui| {
            field_label(ui, palette, "组件类型", false, false);
            let prev_component = page.memshell_component.clone();
            let comps: Vec<(&'static str, &'static str)> =
                ws_generator::supported_components(&page.memshell_container)
                    .unwrap_or(&[])
                    .iter()
                    .map(|c| (*c, memshell_component_label(c)))
                    .collect();
            let opts: Vec<(String, String)> = comps
                .into_iter()
                .map(|(v, l)| (v.to_string(), l.to_string()))
                .collect();
            ui.select(&mut page.memshell_component, &opts)
                .w(col_w)
                .small();
            if page.memshell_component != prev_component {
                sync_memshell_output(page);
                page.mark_params_dirty();
            }
        });
    });

    ui.column().h(6).w_fill();
    field_label(ui, palette, "请求路径", false, false);
    if ui
        .text_input(&mut page.memshell_url_pattern)
        .placeholder("留空使用流量模板首个 uris，如 /api/report/export/pdf")
        .changed()
    {
        page.mark_params_dirty();
    }

    ui.column().h(5).w_fill();
    field_label(ui, palette, "组件名称", false, false);
    if ui
        .text_input(&mut page.memshell_filter_name)
        .placeholder("留空自动生成逼真类名")
        .changed()
    {
        page.mark_params_dirty();
    }

    ui.column().h(6).w_fill();
    ui.row().w_fill().gap(8).children(|ui| {
        ui.column().w(col_w).gap(3).children(|ui| {
            field_label(ui, palette, "触发请求头键", false, false);
            if ui
                .text_input(&mut page.memshell_header_key)
                .placeholder("留空按模板推断")
                .tooltip("留空自动取流量模板请求头（如 X-Requested-With）")
                .changed()
            {
                page.mark_params_dirty();
            }
        });
        ui.column().w(col_w).gap(3).children(|ui| {
            field_label(ui, palette, "触发请求头值", false, false);
            if ui
                .text_input(&mut page.memshell_header_value)
                .placeholder("留空自动匹配")
                .changed()
            {
                page.mark_params_dirty();
            }
        });
    });

    ui.column().h(8).w_fill();
    ui.column()
        .w_fill()
        .bg(palette.bg_surface)
        .border(1.0, palette.border)
        .rounded(3.0)
        .px(8)
        .py(6)
        .children(|ui| {
            ui.text(
                "请求路径、组件名与触发请求头留空时自动按流量模板推断或随机生成；输出独立 .class / Base64 内存马。",
            )
            .text_sm()
            .text_color(palette.text_muted);
        });
}

/// Elevated card frame for one generator parameter section.
fn generator_card<R>(
    ui: &mut Ui<'_>,
    palette: &Palette,
    add_contents: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    ui.column()
        .w_fill()
        .bg(palette.bg_elevated)
        .border(1.0, palette.border)
        .rounded(6.0)
        .px(12)
        .pt(10)
        .pb(12)
        .gap(4)
        .children(add_contents)
}

fn generator_section_header(ui: &mut Ui<'_>, palette: &Palette, title: &str, hint: Option<&str>) {
    ui.column().w_fill().gap(3).children(|ui| {
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            ui.text(title).font_semibold().text_color(palette.text_primary);
            if let Some(hint) = hint {
                ui.text(hint)
                    .text_sm()
                    .text_color(palette.text_muted)
                    .truncate()
                    .w_fill();
            }
        });
        components::hline(ui, palette);
    });
}

fn render_generator_params(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut GeneratorPageState,
) {
    let q = page.template_search.trim().to_ascii_lowercase();
    let mut grouped: BTreeMap<(u8, String), Vec<String>> = BTreeMap::new();
    if let Some(ref cat) = page.catalog {
        for tpl in &cat.templates {
            if !page.language.matches(tpl) || !page.category.matches(tpl) {
                continue;
            }
            if !q.is_empty() && !tpl.to_ascii_lowercase().contains(&q) {
                continue;
            }
            let root = tpl.split('/').next().unwrap_or("other");
            let (rank, lang_label) = match template_language(tpl) {
                Some(TemplateLanguage::Java) => (0u8, "Java"),
                Some(TemplateLanguage::CSharp) => (1u8, "C#"),
                Some(TemplateLanguage::NetCore) => (2u8, ".NET Core"),
                Some(TemplateLanguage::NodeJs) => (3u8, "Node.js"),
                _ => (4u8, "其他"),
            };
            let key = format!("{lang_label} · {root}");
            grouped.entry((rank, key)).or_default().push(tpl.clone());
        }
        for items in grouped.values_mut() {
            items.sort_by_key(|tpl| template_sort_key(tpl));
        }
    }

    let is_memshell = is_memshell_template(&page.selected_template);
    let type_lang = template_language(&page.selected_template).unwrap_or(page.language);
    let has_templates = !grouped.is_empty();

    generator_card(ui, palette, |ui| {
        let field_w = (ui.available_width() - 4.0).max(180.0);
        generator_section_header(
            ui,
            palette,
            "模板与协议",
            Some(if is_memshell {
                "语言 / 模板 / 流量配置"
            } else {
                "语言 / 模板 / 解码器 / 流量配置"
            }),
        );
        ui.column().h(7).w_fill();

        field_label(ui, palette, "模板语言", false, false);
        let prev_lang = page.language;
        let lang_options: Vec<(TemplateLanguage, String)> = TemplateLanguage::ALL_OPTIONS
            .iter()
            .map(|lang| {
                let count = page
                    .catalog
                    .as_ref()
                    .map(|c| c.templates.iter().filter(|t| lang.matches(t)).count())
                    .unwrap_or(0);
                (*lang, format!("{} ({count})", lang.label()))
            })
            .collect();
        ui.select(&mut page.language, &lang_options)
            .w(field_w)
            .small();
        if page.language != prev_lang {
            let has_current = page
                .catalog
                .as_ref()
                .map(|c| {
                    c.templates
                        .iter()
                        .any(|t| page.language.matches(t) && page.category.matches(t))
                })
                .unwrap_or(true);
            if !has_current {
                page.category = TemplateCategory::Shell;
            }
            sync_selected_to_category(state, page);
            page.mark_params_dirty();
        }

        ui.column().h(5).w_fill();

        field_label(ui, palette, "当前模板", false, false);
        let mut template_options: Vec<(String, String)> = Vec::new();
        for items in grouped.values() {
            for item in items {
                template_options.push((item.clone(), item.clone()));
            }
        }
        let prev_tpl = page.selected_template.clone();
        if !prev_tpl.is_empty()
            && !template_options
                .iter()
                .any(|(value, _)| *value == prev_tpl)
        {
            template_options.insert(0, (prev_tpl.clone(), prev_tpl.clone()));
        }
        if template_options.is_empty() {
            let placeholder = if page.pending_catalog.is_some() {
                "加载模板目录..."
            } else if prev_tpl.is_empty() {
                "选择载荷模板"
            } else {
                prev_tpl.as_str()
            };
            template_options.push((prev_tpl.clone(), placeholder.to_string()));
        }
        let mut chosen = prev_tpl.clone();
        let picked_changed = ui
            .select(&mut chosen, &template_options)
            .w(field_w)
            .small()
            .changed();
        if picked_changed && chosen != prev_tpl {
            select_template(state, page, chosen);
        } else if !has_templates && page.selected_template.is_empty() {
            // Keep layout stable while the catalog is still loading.
        }

        ui.column().h(5).w_fill();

        if !is_memshell {
            // 解码器 (selected_codec wired to sibling decode templates)
            let available_codecs =
                template_decode_codecs(page.catalog.as_ref(), &page.selected_template);
            field_label(ui, palette, "解码器", false, false);
            if available_codecs.is_empty() {
                let hint = if page.selected_template.starts_with("wsnext/") {
                    "内置（由流量配置驱动）"
                } else {
                    "当前模板无独立解码器"
                };
                let opts = vec![(String::new(), hint.to_string())];
                let mut dummy = String::new();
                ui.select(&mut dummy, &opts)
                    .w(field_w)
                    .small()
                    .disabled(true);
            } else {
                let prev_codec = page.selected_codec.clone();
                let codec_disp = if page.selected_codec.trim().is_empty() {
                    "选择解码器".to_string()
                } else {
                    page.selected_codec.trim().to_string()
                };
                let mut codec_options: Vec<(String, String)> = available_codecs
                    .iter()
                    .map(|c| (c.clone(), c.clone()))
                    .collect();
                if !codec_options
                    .iter()
                    .any(|(v, _)| *v == page.selected_codec)
                {
                    codec_options.insert(0, (page.selected_codec.clone(), codec_disp));
                }
                ui.select(&mut page.selected_codec, &codec_options)
                    .w(field_w)
                    .small();
                if page.selected_codec != prev_codec {
                    fetch_decode_source(state, page);
                    page.mark_params_dirty();
                }
            }
        }

        ui.column().h(5).w_fill();

        // 流量配置
        field_label(ui, palette, "流量配置", false, false);
        let all_profiles = page
            .catalog
            .as_ref()
            .map(|c| c.c2_profiles.clone())
            .unwrap_or_default();
        let profiles = available_c2_profiles(page.catalog.as_ref(), &page.selected_template);
        if !profiles.is_empty() && !profiles.contains(&page.selected_c2_profile) {
            page.selected_c2_profile = profiles[0].clone();
            page.mark_params_dirty();
        }
        if profiles.is_empty() {
            let empty_hint = if all_profiles.is_empty() {
                "暂无 C2Profile，请先配置"
            } else {
                "当前模板没有可用的流量配置"
            };
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                ui.text(empty_hint)
                    .text_sm()
                    .text_color(palette.text_muted);
                if ui
                    .button("去配置")
                    .outline()
                    .small()
                    .tooltip("打开「流量配置」窗口新建或保存流量配置")
                    .clicked()
                {
                    state.emit_event(UiEvent::OpenTool(ToolWindowKind::Profiles));
                }
            });
        } else {
            let prev_profile = page.selected_c2_profile.clone();
            let sel_label = if page.selected_c2_profile.is_empty() {
                "选择流量配置".to_string()
            } else {
                page.selected_c2_profile.clone()
            };
            let mut profile_options: Vec<(String, String)> = profiles
                .iter()
                .map(|name| (name.clone(), name.clone()))
                .collect();
            if !profile_options
                .iter()
                .any(|(v, _)| *v == page.selected_c2_profile)
            {
                profile_options.insert(0, (page.selected_c2_profile.clone(), sel_label));
            }
            ui.combobox(&mut page.selected_c2_profile, &profile_options)
                .w(field_w)
                .small();
            if page.selected_c2_profile != prev_profile {
                page.mark_params_dirty();
            }
            if template_language(&page.selected_template) == Some(TemplateLanguage::NodeJs)
                && profiles.len() < all_profiles.len()
            {
                let hidden = all_profiles.len() - profiles.len();
                ui.text(format!("已隐藏 {hidden} 个 Node.js 不支持的流量模板"))
                    .text_sm()
                    .text_color(palette.text_muted);
            }
        }
    });

    if is_memshell {
        ui.column().h(10).w_fill();
        generator_card(ui, palette, |ui| {
            generator_section_header(
                ui,
                palette,
                "内存马参数",
                Some("中间件 / 组件 / 请求路径 / 触发头"),
            );
            ui.column().h(7).w_fill();
            render_memshell_params(ui, palette, page);
        });
    }
    ui.column().h(10).w_fill();

    generator_card(ui, palette, |ui| {
        generator_section_header(ui, palette, "认证凭据", Some("连接鉴权密码与通信密钥"));
        ui.column().h(7).w_fill();

        field_label(
            ui,
            palette,
            "连接密码 (pass)",
            true,
            page.var_pass.trim().is_empty(),
        );
        ui.row().w_fill().gap(4).items_center().children(|ui| {
            if ui
                .text_input(&mut page.var_pass)
                .w_fill()
                .changed()
            {
                page.mark_params_dirty();
            }
            if ui
                .button("随机")
                .outline()
                .small()
                .w(48.0)
                .tooltip("随机生成连接密码")
                .clicked()
            {
                page.var_pass = rand_alnum(10);
                page.mark_params_dirty();
            }
        });

        ui.column().h(5).w_fill();

        field_label(
            ui,
            palette,
            "通信密钥 (key)",
            true,
            page.var_key.trim().is_empty(),
        );
        ui.row().w_fill().gap(4).items_center().children(|ui| {
            if ui.text_input(&mut page.var_key).w_fill().changed() {
                page.mark_params_dirty();
            }
            if ui
                .button("随机")
                .outline()
                .small()
                .w(48.0)
                .tooltip("随机生成 16 位十六进制密钥")
                .clicked()
            {
                page.var_key = rand_hex_16();
                page.mark_params_dirty();
            }
        });
    });
    ui.column().h(10).w_fill();

    generator_card(ui, palette, |ui| {
        let field_w = (ui.available_width() - 4.0).max(180.0);
        generator_section_header(
            ui,
            palette,
            "输出与后缀",
            Some("输出格式 / 文件名 / 后缀联动"),
        );
        ui.column().h(7).w_fill();
        if is_memshell {
            field_label(ui, palette, "输出格式", false, false);
            let prev_fmt = page.memshell_output_format.clone();
            let fmt_options = vec![
                ("class".to_string(), "Class (.class)".to_string()),
                ("base64".to_string(), "BASE64 (.txt)".to_string()),
            ];
            ui.select(&mut page.memshell_output_format, &fmt_options)
                .w(field_w)
                .small();
            if page.memshell_output_format != prev_fmt {
                sync_memshell_output(page);
                page.mark_params_dirty();
            }
        } else {
            field_label(ui, palette, "文件类型", false, false);
            let file_type_options: Vec<(String, String)> = type_lang
                .file_types()
                .into_iter()
                .map(|ext| (ext.to_string(), ext.to_string()))
                .collect();
            let prev_type = page.file_type.clone();
            if !file_type_options
                .iter()
                .any(|(v, _)| *v == page.file_type)
            {
                let mut fallback = file_type_options.clone();
                fallback.insert(0, (page.file_type.clone(), page.file_type.clone()));
                ui.select(&mut page.file_type, &fallback)
                    .w(field_w)
                    .small();
            } else {
                ui.select(&mut page.file_type, &file_type_options)
                    .w(field_w)
                    .small();
            }
            if page.file_type != prev_type {
                let stem = page
                    .output_filename
                    .rsplit_once('.')
                    .map(|(s, _)| s.to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "server".to_string());
                page.output_filename = format!("{stem}.{}", page.file_type);
                sync_processors_for_filename(state, page);
                page.mark_params_dirty();
            }
        }

        ui.column().h(6).w_fill();

        field_label(
            ui,
            palette,
            "输出文件名",
            true,
            page.output_filename.trim().is_empty(),
        );
        let prev_ext = filename_extension(&page.output_filename);
        let fname_hint = if is_memshell {
            format!(
                "{}_{}.{}",
                page.memshell_container.trim().to_ascii_lowercase(),
                page.memshell_component.trim().to_ascii_lowercase(),
                page.file_type
            )
        } else {
            format!("server.{}", page.file_type)
        };
        let mut fname_edited = false;
        ui.row().w_fill().gap(4).items_center().children(|ui| {
            if ui
                .text_input(&mut page.output_filename)
                .placeholder(fname_hint)
                .w_fill()
                .changed()
            {
                fname_edited = true;
            }
            if ui
                .button("随机")
                .outline()
                .small()
                .w(48.0)
                .tooltip("随机生成输出文件名")
                .clicked()
            {
                let ext = filename_extension(&page.output_filename).unwrap_or_else(|| {
                    if page.file_type.trim().is_empty() {
                        "jsp".to_string()
                    } else {
                        page.file_type.trim().to_string()
                    }
                });
                page.output_filename = format!("{}.{}", rand_alnum(8).to_ascii_lowercase(), ext);
                page.mark_params_dirty();
            }
        });
        if fname_edited {
            let new_ext = filename_extension(&page.output_filename);
            if new_ext != prev_ext {
                if let Some(ext @ ("jsp" | "jspx" | "aspx" | "ashx" | "asmx" | "soap" | "cshtml")) =
                    new_ext.as_deref()
                {
                    page.file_type = ext.to_string();
                }
                if is_memshell {
                    match new_ext.as_deref() {
                        Some("txt") => page.memshell_output_format = "base64".to_string(),
                        Some("class") => page.memshell_output_format = "class".to_string(),
                        _ => {}
                    }
                }
                sync_processors_for_filename(state, page);
            }
            page.mark_params_dirty();
        }
    });
    ui.column().h(10).w_fill();

    generator_card(ui, palette, |ui| {
        let field_w = (ui.available_width() - 4.0).max(180.0);
        generator_section_header(
            ui,
            palette,
            "混淆与后处理",
            Some("按模板语言自动切换混淆选项"),
        );
        ui.column().h(7).w_fill();

        if is_memshell {
            ui.text("Java 内存马由内嵌 Profile 处理器生成，不使用 JSP 混淆处理器。")
                .text_sm()
                .text_color(palette.text_muted);
        } else if matches!(
            type_lang,
            TemplateLanguage::CSharp | TemplateLanguage::NetCore
        ) {
            let mut obf_changed = false;
            let obf_label = if type_lang == TemplateLanguage::NetCore {
                ".NET Core 代码混淆（默认开启）"
            } else {
                "C# 代码混淆（默认开启）"
            };
            if ui.checkbox(&mut page.obfuscate, obf_label).changed() {
                obf_changed = true;
            }
            if page.obfuscate {
                ui.column().h(4).w_fill();
                ui.row().w_fill().gap(8).children(|ui| {
                    if ui
                        .checkbox(&mut page.csharp_strings, "字符串混淆")
                        .changed()
                    {
                        obf_changed = true;
                    }
                    if ui
                        .checkbox(&mut page.csharp_identifiers, "标识符 Unicode")
                        .changed()
                    {
                        obf_changed = true;
                    }
                });
                ui.row().w_fill().gap(8).children(|ui| {
                    if ui
                        .checkbox(&mut page.csharp_invisible, "插入空白 Unicode")
                        .changed()
                    {
                        obf_changed = true;
                    }
                    if ui.checkbox(&mut page.csharp_comments, "随机注释").changed() {
                        obf_changed = true;
                    }
                });
                ui.column().h(4).w_fill();
                field_label(ui, palette, "Unicode 大小写", false, false);
                let prev_case = page.csharp_unicode_case;
                let case_options = [
                    (CSharpUnicodeCase::Mixed, "混用"),
                    (CSharpUnicodeCase::Upper, "大写"),
                    (CSharpUnicodeCase::Lower, "小写"),
                ];
                let mut case = prev_case;
                ui.select(&mut case, &case_options)
                    .w(field_w)
                    .small();
                if case != prev_case {
                    page.csharp_unicode_case = case;
                    obf_changed = true;
                }
                ui.column().h(2).w_fill();
                ui.text("字符串 Base64 解码 / 标识符 \\uXXXX 转义")
                    .text_sm()
                    .text_color(palette.text_muted);
            }
            if obf_changed {
                page.mark_params_dirty();
            }
        } else {
            field_label(ui, palette, "混淆 / 处理器", false, false);
            let processor_options: Vec<String> = if page.filtered_processors.is_empty() {
                JSP_OBFUSCATION_OPTIONS
                    .iter()
                    .map(|(_, id)| (*id).to_string())
                    .collect()
            } else {
                page.filtered_processors.clone()
            };
            let prev_proc = page.selected_processor.clone();
            let proc_select: Vec<(String, String)> = processor_options
                .iter()
                .map(|id| (id.clone(), obfuscation_label(id).to_string()))
                .collect();
            let mut proc_choice = prev_proc.clone();
            if !proc_select.iter().any(|(v, _)| *v == proc_choice) {
                proc_choice = proc_select
                    .first()
                    .map(|(v, _)| v.clone())
                    .unwrap_or_default();
            }
            ui.select(&mut proc_choice, &proc_select)
                .w(field_w)
                .small();
            if proc_choice != prev_proc {
                page.selected_processor = proc_choice;
                page.mark_params_dirty();
            }
            ui.column().h(4).w_fill();
            if ui
                .checkbox(
                    &mut page.obfuscate,
                    "Java 字符串/标识符混淆（默认开启）",
                )
                .changed()
            {
                page.mark_params_dirty();
            }
            if processor_options.len() == 1 && processor_options[0] == "none" {
                ui.column().h(2).w_fill();
                ui.text("当前后缀无可用混淆处理器")
                    .text_sm()
                    .text_color(palette.text_muted);
            }
        }
    });
    ui.column().h(2).w_fill();
}

fn render_generator_params_footer(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &GeneratorPageState,
) {
    // Pinned bottom action strip: dirty hint + 复制凭据 + 添加到目标...
    if page.params_dirty && page.last_output.is_some() {
        ui.text("参数已变更，请重新生成")
            .text_sm()
            .text_color(palette.warning);
        ui.column().h(4).w_fill();
    }

    let has_creds = !page.var_pass.trim().is_empty() || !page.var_key.trim().is_empty();
    ui.row().w_fill().gap(6).items_center().children(|ui| {
        if ui
            .button("复制凭据")
            .outline()
            .small()
            .disabled(!has_creds)
            .tooltip("复制 pass / key / c2_profile / filename 到剪贴板")
            .clicked()
        {
            state.emit_event(UiEvent::CopyText(format_credentials_snippet(page)));
        }
        if ui
            .button("添加到目标...")
            .outline()
            .small()
            .tooltip("携带当前凭据、流量配置与文件名打开新建目标弹窗")
            .clicked()
        {
            let filename = if !page.output_filename.trim().is_empty() {
                page.output_filename.trim().to_string()
            } else {
                page.last_output
                    .as_ref()
                    .map(|o| o.filename.clone())
                    .unwrap_or_default()
            };
            state.emit_event(UiEvent::OpenCreateShellModalPrefilled {
                pass: page.var_pass.trim().to_string(),
                key: page.var_key.trim().to_string(),
                c2_profile: page.selected_c2_profile.trim().to_string(),
                filename,
            });
        }
    });
}

fn render_code_area(
    ui: &mut Ui<'_>,
    palette: &Palette,
    id_salt: &str,
    text: &mut String,
    lang: CodeLang,
    editable: bool,
    wrap: bool,
    height: Option<f32>,
) -> bool {
    let mut area = ui.column();
    area = match height {
        Some(h) => area.w_fill().h(h),
        None => area.fill(),
    };
    area.bg(palette.code_bg)
        .border(1.0, palette.border)
        .rounded(4.0)
        .children(|ui| {
            code_editor::render(ui, palette, id_salt, text, lang, editable, wrap, true, "")
        })
}

fn render_code_empty_panel(
    ui: &mut Ui<'_>,
    palette: &Palette,
    height: Option<f32>,
    title: &str,
    description: &str,
    action_label: Option<&str>,
) -> bool {
    let mut clicked = false;
    let mut area = ui.column();
    area = match height {
        Some(h) => area.w_fill().h(h),
        None => area.fill(),
    };
    area.bg(palette.code_bg)
        .border(1.0, palette.border)
        .rounded(4.0)
        .children(|ui| match action_label {
            Some(label) => {
                ui.empty(title)
                    .description(description)
                    .children(|ui| {
                        if ui.button(label).primary().clicked() {
                            clicked = true;
                        }
                    });
            }
            None => {
                let _ = ui.empty(title).description(description);
            }
        });
    clicked
}

fn render_generation_info_panel(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    entries: &[GenerateInfoEntry],
    is_memshell: bool,
) -> bool {
    let mut copy_clicked = false;
    let mut clear_clicked = false;
    ui.column()
        .w_fill()
        .bg(palette.bg_elevated)
        .border(1.0, palette.border)
        .rounded(6.0)
        .px(10)
        .py(8)
        .children(|ui| {
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                ui.text(if is_memshell {
                    "内存马生成信息"
                } else {
                    "生成信息"
                })
                .font_semibold()
                .text_color(palette.text_primary);
                ui.text(format!("{} 项", entries.len()))
                    .text_sm()
                    .text_color(palette.text_muted);
                ui.spacer();
                if ui
                    .button("复制信息")
                    .outline()
                    .small()
                    .tooltip("复制全部生成信息到剪贴板")
                    .clicked()
                {
                    copy_clicked = true;
                }
                if ui
                    .button("清除结果")
                    .outline()
                    .small()
                    .tooltip("清除当前生成结果与生成信息")
                    .clicked()
                {
                    clear_clicked = true;
                }
            });
            ui.column().h(4).w_fill();
            components::hline(ui, palette);
            ui.column().h(5).w_fill();

            let pairs_per_row = if ui.available_width() >= 560.0 { 2 } else { 1 };
            for chunk in entries.chunks(pairs_per_row) {
                ui.row().w_fill().gap(14).items_center().children(|ui| {
                    for entry in chunk {
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text(entry.label.as_str())
                                .text_sm()
                                .text_color(palette.text_muted)
                                .truncate()
                                .w(78.0)
                                .tooltip(entry.label.clone());
                            ui.text(entry.value.as_str())
                                .mono()
                                .text_sm()
                                .text_color(palette.text_primary)
                                .truncate()
                                .w_fill()
                                .tooltip(entry.value.clone());
                        });
                    }
                    for _ in chunk.len()..pairs_per_row {
                        ui.column().w_fill();
                    }
                });
            }
        });
    if copy_clicked {
        let text = entries
            .iter()
            .map(|e| format!("{}: {}", e.label, e.value))
            .collect::<Vec<_>>()
            .join("\n");
        state.emit_event(UiEvent::CopyText(text));
    }
    clear_clicked
}

fn render_generator_preview(
    ui: &mut Ui<'_>,
    palette: &Palette,
    state: &mut DesktopAppState,
    page: &mut GeneratorPageState,
    explicit_code_h: Option<f32>,
) {
    let available_tabs = preview_tabs_for(page);
    if !available_tabs.contains(&page.preview_tab) {
        page.preview_tab = PreviewTab::Output;
    }
    let active_tab = page.preview_tab;
    let copy_payload = match active_tab {
        PreviewTab::Output => payload_text_to_copy(page),
        PreviewTab::TemplateSource => page.template_source_text.clone().filter(|s| !s.is_empty()),
        PreviewTab::DecodeSource => page.decode_source_text.clone().filter(|s| !s.is_empty()),
    };
    let meta_text = match active_tab {
        PreviewTab::Output => page.last_output.as_ref().map(|out| {
            if page.preview_edited {
                let lines = page.preview_text.split('\n').count().max(1);
                format!(
                    "{} · {lines} 行",
                    format_bytes(page.preview_text.len() as u64)
                )
            } else {
                let lines = out
                    .preview
                    .as_deref()
                    .map(|s| s.split('\n').count().max(1))
                    .unwrap_or_else(|| page.preview_text.split('\n').count().max(1));
                format!("{} · {lines} 行", format_bytes(out.size as u64))
            }
        }),
        PreviewTab::TemplateSource => page.template_source_text.as_ref().map(|src| {
            let lines = src.split('\n').count().max(1);
            format!("{} · {lines} 行", format_bytes(src.len() as u64))
        }),
        PreviewTab::DecodeSource => page.decode_source_text.as_ref().map(|dec| {
            let lines = dec.split('\n').count().max(1);
            format!("{} · {lines} 行", format_bytes(dec.len() as u64))
        }),
    };

    let can_save = page.last_output.is_some() && page.pending_save_file.is_none();
    let can_clear = page.last_output.is_some();
    let can_copy = copy_payload.is_some();
    let show_restore = active_tab == PreviewTab::Output && page.preview_edited;
    let copy_hint = if active_tab == PreviewTab::Output
        && page.preview_view_truncated
        && !page.preview_edited
    {
        "复制完整生成载荷（未截断）"
    } else {
        "复制到剪贴板"
    };

    let mut do_save = false;
    let mut do_copy = false;
    let mut do_restore = false;
    let mut do_clear = false;
    let mut do_toggle_wrap = false;
    let mut clicked_tab: Option<PreviewTab> = None;

    // Single toolbar-height inspector header.
    components::toolbar_strip(ui, palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(8)
            .gap(4)
            .children(|ui| {
                for tab in &available_tabs {
                    let active = active_tab == *tab;
                    let btn = ui.button(tab.label()).small();
                    let btn = if active { btn.primary() } else { btn.ghost() };
                    if btn.clicked() {
                        clicked_tab = Some(*tab);
                    }
                }
                if let Some(ref meta) = meta_text {
                    ui.text(meta.as_str())
                        .text_sm()
                        .text_color(palette.text_muted);
                }
                if active_tab == PreviewTab::Output && page.preview_edited {
                    ui.text("已修改")
                        .text_sm()
                        .text_color(palette.warning);
                }
                ui.spacer();
                if show_restore
                    && ui
                        .button("还原")
                        .outline()
                        .small()
                        .tooltip("放弃手动修改，还原本次生成内容")
                        .clicked()
                {
                    do_restore = true;
                }
                if ui
                    .button("换行")
                    .ghost()
                    .small()
                    .tooltip("切换代码区自动换行")
                    .tooltip(if page.wrap_lines { "当前：自动换行" } else { "当前：不换行" })
                    .clicked()
                {
                    do_toggle_wrap = true;
                }
                if ui
                    .button("复制")
                    .outline()
                    .small()
                    .disabled(!can_copy)
                    .tooltip(copy_hint)
                    .clicked()
                {
                    do_copy = true;
                }
                if ui
                    .button("清除结果")
                    .outline()
                    .small()
                    .disabled(!can_clear)
                    .tooltip("清除当前生成结果与生成信息")
                    .clicked()
                {
                    do_clear = true;
                }
                if ui
                    .button("保存...")
                    .outline()
                    .small()
                    .disabled(!can_save)
                    .tooltip("保存生成载荷到文件 (Ctrl+S)")
                    .clicked()
                {
                    do_save = true;
                }
            });
    });

    if let Some(tab) = clicked_tab {
        page.preview_tab = tab;
    }
    if do_clear {
        page.clear_generation();
    }
    if do_toggle_wrap {
        page.wrap_lines = !page.wrap_lines;
    }
    if do_restore {
        page.restore_preview_from_output();
    }
    if do_copy {
        if let Some(text) = copy_payload {
            state.emit_event(UiEvent::CopyText(text));
        }
    }
    if do_save {
        request_save_payload(ui, page);
    }

    if let Some(warnings) = page
        .last_output
        .as_ref()
        .filter(|o| page.preview_tab == PreviewTab::Output && !o.warnings.is_empty())
        .map(|o| o.warnings.join(" | "))
    {
        ui.column().h(4).w_fill();
        ui.text(format!("提示: {warnings}"))
            .text_sm()
            .text_color(palette.warning);
    }

    if page.preview_tab == PreviewTab::Output && !do_clear {
        let info_entries = page
            .last_output
            .as_ref()
            .map(|o| o.generation_info.clone())
            .unwrap_or_default();
        if !info_entries.is_empty() {
            let info_clear = render_generation_info_panel(
                ui,
                palette,
                state,
                &info_entries,
                is_memshell_template(&page.selected_template),
            );
            if info_clear {
                page.clear_generation();
            } else {
                ui.column().h(6).w_fill();
            }
        }
    }

    ui.column().h(4).w_fill();

    match page.preview_tab {
        PreviewTab::Output => {
            if page.preview_text.is_empty() && page.last_output.is_none() {
                let can_gen_now =
                    !page.selected_template.is_empty() && page.pending_generate.is_none();
                let action_lbl = if can_gen_now {
                    Some("立即生成")
                } else {
                    None
                };
                let is_ms = is_memshell_template(&page.selected_template);
                if render_code_empty_panel(
                    ui,
                    palette,
                    explicit_code_h,
                    if is_ms {
                        "尚未生成内存马"
                    } else {
                        "尚未生成载荷"
                    },
                    if is_ms {
                        "在左侧选择中间件/组件、流量配置并填写凭据后，点击「生成」或按 Ctrl+Enter。"
                    } else {
                        "在左侧确认模板、流量配置与凭据后，点击「生成」或按 Ctrl+Enter。"
                    },
                    action_lbl,
                ) {
                    trigger_generate(state, page);
                }
            } else {
                let editable = !page.preview_view_truncated;
                let wrap = page.wrap_lines;
                let out_hint = if !page.output_filename.trim().is_empty() {
                    page.output_filename.trim()
                } else {
                    page.selected_template.trim()
                };
                let preview_lang = if page
                    .last_output
                    .as_ref()
                    .is_some_and(|o| o.preview.is_none())
                {
                    CodeLang::Plain
                } else {
                    CodeLang::detect(out_hint)
                };
                let changed = render_code_area(
                    ui,
                    palette,
                    "gen_preview_editor",
                    &mut page.preview_text,
                    preview_lang,
                    editable,
                    wrap,
                    explicit_code_h,
                );
                if changed {
                    page.preview_edited = true;
                }
            }
        }
        PreviewTab::TemplateSource => {
            if let Some(src) = page.template_source_text.clone() {
                let mut src = src;
                let wrap = page.wrap_lines;
                let src_lang = if src.starts_with("[二进制模板:") {
                    CodeLang::Plain
                } else {
                    CodeLang::detect(&page.selected_template)
                };
                render_code_area(
                    ui,
                    palette,
                    "gen_template_source_editor",
                    &mut src,
                    src_lang,
                    false,
                    wrap,
                    explicit_code_h,
                );
            } else if page.pending_tpl_source.is_some() {
                render_code_empty_panel(
                    ui,
                    palette,
                    explicit_code_h,
                    "正在加载模板源码...",
                    "",
                    None,
                );
            } else if page.selected_template.is_empty() {
                render_code_empty_panel(
                    ui,
                    palette,
                    explicit_code_h,
                    "未选择模板",
                    "请先在左侧选择一个载荷模板。",
                    None,
                );
            } else {
                render_code_empty_panel(
                    ui,
                    palette,
                    explicit_code_h,
                    "暂无模板源码",
                    "当前模板未返回可读源码。",
                    None,
                );
            }
        }
        PreviewTab::DecodeSource => {
            if let Some(dec) = page.decode_source_text.clone() {
                let mut dec = dec;
                let wrap = page.wrap_lines;
                let dec_lang = if dec.starts_with("[二进制解码器:") {
                    CodeLang::Plain
                } else {
                    CodeLang::detect(&page.selected_template)
                };
                render_code_area(
                    ui,
                    palette,
                    "gen_decode_source_editor",
                    &mut dec,
                    dec_lang,
                    false,
                    wrap,
                    explicit_code_h,
                );
            } else if page.pending_decode_source.is_some() {
                render_code_empty_panel(
                    ui,
                    palette,
                    explicit_code_h,
                    "正在加载解码器源码...",
                    "",
                    None,
                );
            } else if page.selected_codec.trim().is_empty() {
                let desc = if page.selected_template.starts_with("wsnext/") {
                    "自研模板由流量配置（C2Profile）驱动编解码，无需独立解码器源码。"
                } else {
                    "所选模板目录下未发现配套的 decode/*.template 文件。"
                };
                render_code_empty_panel(
                    ui,
                    palette,
                    explicit_code_h,
                    "当前模板无独立解码器",
                    desc,
                    None,
                );
            } else {
                let desc = format!("当前解码器 {} 未返回可读源码。", page.selected_codec);
                render_code_empty_panel(
                    ui,
                    palette,
                    explicit_code_h,
                    "未找到解码器源码",
                    &desc,
                    None,
                );
            }
        }
    }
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

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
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
            nodejs_c2_profiles: vec!["default_json".to_string()],
        };
        assert_eq!(
            first_template_for_category(&cat, TemplateCategory::Shell, TemplateLanguage::Java)
                .as_deref(),
            Some(SELF_DEVELOPED_TEMPLATE)
        );
    }

    #[test]
    fn templates_and_file_types_are_categorized_by_language() {
        assert_eq!(
            template_language("wsnext/java/payload.tpl"),
            Some(TemplateLanguage::Java)
        );
        assert_eq!(
            template_language("wsnext/csharp/payload.tpl"),
            Some(TemplateLanguage::CSharp)
        );
        assert_eq!(
            template_language("custom/server.aspx"),
            Some(TemplateLanguage::CSharp)
        );
        assert_eq!(
            template_language("wsnext/net_core/payload.tpl"),
            Some(TemplateLanguage::NetCore)
        );
        assert_eq!(
            template_language("custom/Pages/Index.cshtml"),
            Some(TemplateLanguage::NetCore)
        );
        assert_eq!(
            template_language("wsnext/nodejs/payload.tpl"),
            Some(TemplateLanguage::NodeJs)
        );
        assert_eq!(template_language("custom/anything.tpl"), None);

        assert_eq!(TemplateLanguage::Java.file_types(), &["jsp", "jspx"]);
        assert_eq!(
            TemplateLanguage::CSharp.file_types(),
            &["aspx", "ashx", "asmx", "soap"]
        );
        assert_eq!(TemplateLanguage::NetCore.file_types(), &["cshtml"]);
        assert!(TemplateLanguage::CSharp.matches(SELF_DEVELOPED_CSHARP_TEMPLATE));
        assert!(!TemplateLanguage::CSharp.matches(SELF_DEVELOPED_TEMPLATE));
        assert!(!TemplateLanguage::CSharp.matches(SELF_DEVELOPED_NETCORE_TEMPLATE));
        assert!(TemplateLanguage::Java.matches(SELF_DEVELOPED_TEMPLATE));
        assert!(!TemplateLanguage::Java.matches(SELF_DEVELOPED_CSHARP_TEMPLATE));
        assert!(TemplateLanguage::NetCore.matches(SELF_DEVELOPED_NETCORE_TEMPLATE));
        assert!(!TemplateLanguage::NetCore.matches(SELF_DEVELOPED_CSHARP_TEMPLATE));

        let cat = GeneratorCatalog {
            templates: vec![
                SELF_DEVELOPED_TEMPLATE.to_string(),
                SELF_DEVELOPED_CSHARP_TEMPLATE.to_string(),
                SELF_DEVELOPED_NETCORE_TEMPLATE.to_string(),
            ],
            codecs: vec!["xor".to_string()],
            java_loader_codecs: vec![],
            processors: vec!["none".to_string()],
            c2_profiles: Vec::new(),
            nodejs_c2_profiles: Vec::new(),
        };
        assert_eq!(
            first_template_for_category(&cat, TemplateCategory::Shell, TemplateLanguage::CSharp)
                .as_deref(),
            Some(SELF_DEVELOPED_CSHARP_TEMPLATE)
        );
        assert_eq!(
            first_template_for_category(&cat, TemplateCategory::Shell, TemplateLanguage::Java)
                .as_deref(),
            Some(SELF_DEVELOPED_TEMPLATE)
        );
        assert_eq!(
            first_template_for_category(&cat, TemplateCategory::Shell, TemplateLanguage::NetCore)
                .as_deref(),
            Some(SELF_DEVELOPED_NETCORE_TEMPLATE)
        );

        let backend = crate::backend::BackendHandle::new_in_memory().expect("in_memory");
        let mut state = DesktopAppState::new(backend);
        let mut page = GeneratorPageState {
            catalog: Some(cat),
            ..Default::default()
        };
        select_template(
            &mut state,
            &mut page,
            SELF_DEVELOPED_CSHARP_TEMPLATE.to_string(),
        );
        assert_eq!(page.file_type, "aspx");
        assert_eq!(page.output_filename, "server.aspx");

        page.file_type = "ashx".to_string();
        select_template(
            &mut state,
            &mut page,
            SELF_DEVELOPED_CSHARP_TEMPLATE.to_string(),
        );
        assert_eq!(page.file_type, "ashx");
        assert_eq!(page.output_filename, "server.ashx");

        select_template(&mut state, &mut page, SELF_DEVELOPED_TEMPLATE.to_string());
        assert_eq!(page.file_type, "jsp");
        assert_eq!(page.output_filename, "server.jsp");

        select_template(
            &mut state,
            &mut page,
            SELF_DEVELOPED_NETCORE_TEMPLATE.to_string(),
        );
        assert_eq!(page.file_type, "cshtml");
        assert_eq!(page.output_filename, "server.cshtml");
    }

    #[test]
    fn clear_generation_result_removes_stale_output_and_info() {
        let backend = crate::backend::BackendHandle::new_in_memory().expect("in_memory");
        let mut state = DesktopAppState::new(backend);
        {
            let page = state
                .pages_store
                .get_or_default::<GeneratorPageState>(STATE_KEY);
            page.apply_generated_output(GeneratePayloadResponse {
                filename: "tomcat_filter.class".to_string(),
                size: 4,
                warnings: Vec::new(),
                data: vec![0xCA, 0xFE, 0xBA, 0xBE],
                preview: None,
                generation_info: vec![GenerateInfoEntry {
                    label: "请求路径".to_string(),
                    value: "/api/test".to_string(),
                }],
            });
            assert!(page.last_output.is_some());
        }
        clear_generation_result(&mut state);
        let page = state
            .pages_store
            .get::<GeneratorPageState>(STATE_KEY)
            .expect("page state");
        assert!(page.last_output.is_none());
        assert!(page.preview_text.is_empty());
        assert!(!page.params_dirty);
        assert_eq!(page.preview_tab, PreviewTab::Output);
    }

    #[test]
    fn preview_tabs_follow_selected_template_kind() {
        // Self-developed / memshell templates have no real source or decoder files.
        let mut page = GeneratorPageState {
            selected_template: SELF_DEVELOPED_TEMPLATE.to_string(),
            ..Default::default()
        };
        assert_eq!(preview_tabs_for(&page), vec![PreviewTab::Output]);
        page.selected_template = "wsnext/java/memshell/payload.tpl".to_string();
        assert_eq!(preview_tabs_for(&page), vec![PreviewTab::Output]);

        let cat = GeneratorCatalog {
            templates: vec![
                "wsnext/java/payload.tpl".to_string(),
                "custom/java/server.tpl".to_string(),
                "custom/java/decode/xor.template".to_string(),
            ],
            codecs: vec!["xor".to_string()],
            java_loader_codecs: vec![],
            processors: vec!["none".to_string()],
            c2_profiles: Vec::new(),
            nodejs_c2_profiles: Vec::new(),
        };
        page.catalog = Some(cat);
        page.selected_template = "custom/java/server.tpl".to_string();
        assert_eq!(
            preview_tabs_for(&page),
            vec![
                PreviewTab::Output,
                PreviewTab::TemplateSource,
                PreviewTab::DecodeSource
            ]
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
            nodejs_c2_profiles: Vec::new(),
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
                nodejs_c2_profiles: Vec::new(),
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

    #[test]
    fn nodejs_template_filters_unsupported_c2_profiles() {
        let cat = GeneratorCatalog {
            templates: vec![
                SELF_DEVELOPED_TEMPLATE.to_string(),
                SELF_DEVELOPED_NODEJS_TEMPLATE.to_string(),
            ],
            codecs: vec!["xor".to_string()],
            java_loader_codecs: Vec::new(),
            processors: vec!["none".to_string()],
            c2_profiles: vec![
                "pdfstream_stego".to_string(),
                "default_json".to_string(),
                "biz_oa_attachment_upload".to_string(),
            ],
            nodejs_c2_profiles: vec![
                "default_json".to_string(),
                "biz_oa_attachment_upload".to_string(),
            ],
        };
        assert_eq!(
            available_c2_profiles(Some(&cat), SELF_DEVELOPED_NODEJS_TEMPLATE),
            vec!["default_json", "biz_oa_attachment_upload"]
        );
        assert_eq!(
            available_c2_profiles(Some(&cat), SELF_DEVELOPED_TEMPLATE).len(),
            3
        );
        let mut page = GeneratorPageState {
            selected_c2_profile: "pdfstream_stego".to_string(),
            catalog: Some(cat),
            ..Default::default()
        };
        sync_c2_profile_for_template(&mut page, SELF_DEVELOPED_NODEJS_TEMPLATE);
        assert_eq!(page.selected_c2_profile, "default_json");
        sync_c2_profile_for_template(&mut page, SELF_DEVELOPED_TEMPLATE);
        assert_eq!(page.selected_c2_profile, "default_json");
    }

    #[test]
    fn truncated_preview_copies_full_payload_and_params_dirty_lifecycle() {
        let mut page = GeneratorPageState::default();
        page.ensure_defaults();

        // Changing params before any generation should NOT mark params_dirty.
        page.var_pass = "before_gen".to_string();
        page.mark_params_dirty();
        assert!(!page.params_dirty);
        assert!(payload_text_to_copy(&page).is_none());

        // Apply a large generated payload (> PREVIEW_CHAR_LIMIT) to trigger display truncation.
        let full_payload = format!(
            "<% // head %>\n{}\n<% // tail_marker %>",
            "A".repeat(PREVIEW_CHAR_LIMIT + 1024)
        );
        let out = GeneratePayloadResponse {
            filename: "server.jsp".to_string(),
            size: full_payload.len(),
            warnings: Vec::new(),
            data: full_payload.as_bytes().to_vec(),
            preview: Some(full_payload.clone()),
            generation_info: Vec::new(),
        };
        page.apply_generated_output(out);

        assert!(page.preview_view_truncated);
        assert!(!page.preview_edited);
        assert!(!page.params_dirty);
        assert_eq!(page.preview_tab, PreviewTab::Output);
        assert!(page.preview_text.len() < full_payload.len());
        assert!(!page.preview_text.contains("tail_marker"));

        // Truncated copy fix: copy must return the complete un-truncated payload.
        let copied = payload_text_to_copy(&page).expect("full payload to copy");
        assert_eq!(copied, full_payload);
        assert!(copied.contains("tail_marker"));

        // Editing params after generation marks params_dirty = true.
        page.var_key = "fedcba9876543210".to_string();
        page.mark_params_dirty();
        assert!(page.params_dirty);

        // New generation success resets params_dirty = false and switches back to Output tab.
        page.preview_tab = PreviewTab::DecodeSource;
        let small_out = GeneratePayloadResponse {
            filename: "mini.jsp".to_string(),
            size: 12,
            warnings: Vec::new(),
            data: b"<% out(); %>".to_vec(),
            preview: Some("<% out(); %>".to_string()),
            generation_info: Vec::new(),
        };
        page.apply_generated_output(small_out);
        assert!(!page.preview_view_truncated);
        assert!(!page.params_dirty);
        assert_eq!(page.preview_tab, PreviewTab::Output);
        assert_eq!(payload_text_to_copy(&page).as_deref(), Some("<% out(); %>"));

        // Manual edit takes precedence when copying, and restore reverts cleanly.
        page.preview_text = "<% edited(); %>".to_string();
        page.preview_edited = true;
        assert_eq!(
            payload_text_to_copy(&page).as_deref(),
            Some("<% edited(); %>")
        );
        page.restore_preview_from_output();
        assert!(!page.preview_edited);
        assert_eq!(payload_text_to_copy(&page).as_deref(), Some("<% out(); %>"));
    }
}
