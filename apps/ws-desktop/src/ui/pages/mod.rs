//! Global (non-target) pages for `apps/ws-desktop`.

pub mod about;
pub mod audit_tasks;
pub mod generator;
pub mod home;
pub mod mcp;
pub mod profiles;
pub mod settings;

use egui::text::LayoutJob;
use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Layout, Margin, RichText, Stroke, TextFormat, Ui,
};

use crate::backend::{TaskState, TaskStatus};
use crate::ui::components::{copy_to_clipboard, status_badge, BadgeTone};
pub(super) use crate::ui::components::{hline, vline};
use crate::ui::state::{DesktopAppState, PageKind, UiEvent};
use crate::ui::theme::Palette;

/// Render an authenticated central-workspace global page.
pub fn render(ui: &mut Ui, page: PageKind, state: &mut DesktopAppState) {
    match page {
        PageKind::Home => home::render(ui, state),
        PageKind::Generator => generator::render(ui, state),
        PageKind::Profiles => profiles::render(ui, state),
        PageKind::Mcp => mcp::render(ui, state),
        PageKind::AuditTasks => audit_tasks::render(ui, state),
        PageKind::Settings => settings::render(ui, state),
        PageKind::About => about::render(ui, state),
    }
}

pub(super) fn take_page_state<T: Default + Send + 'static>(
    state: &mut DesktopAppState,
    key: &str,
) -> T {
    std::mem::take(state.pages_store.get_or_default::<T>(key))
}

pub(super) fn save_page_state<T: Default + Send + 'static>(
    state: &mut DesktopAppState,
    key: &str,
    val: T,
) {
    *state.pages_store.get_or_default::<T>(key) = val;
}

pub(super) fn copy_with_toast(state: &mut DesktopAppState, text: impl Into<String>) {
    state.emit_event(UiEvent::CopyText(text.into()));
}

/// Flat desktop page toolbar strip (`bg_surface`) anchored by a `1px` bottom hairline.
pub(super) fn compact_toolbar(ui: &mut Ui, palette: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
    hline(ui, palette);
}

/// Renders left and right controls on one line when wide enough, or cleanly stacked
/// on two wrapped rows when narrow (e.g., when a side drawer is open) to avoid overlap.
pub(super) fn responsive_bar(
    ui: &mut Ui,
    wide_threshold: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui),
) {
    if ui.available_width() >= wide_threshold {
        ui.horizontal(|ui| {
            left(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.horizontal(right);
            });
        });
    } else {
        ui.vertical(|ui| {
            ui.horizontal_wrapped(left);
            ui.horizontal_wrapped(right);
        });
    }
}

/// Borderless flush container avoiding nested card strokes inside IDEA split layouts.
pub(super) fn thin_panel(ui: &mut Ui, _palette: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .inner_margin(Margin::symmetric(4, 4))
        .show(ui, add_contents);
}

/// Flush bottom detail strip anchored by a crisp `1px` top structural hairline.
pub(super) fn bottom_detail_bar(
    ui: &mut Ui,
    palette: &Palette,
    add_contents: impl FnOnce(&mut Ui),
) {
    hline(ui, palette);
    Frame::NONE
        .fill(palette.bg_surface)
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, add_contents);
}

/// Single-line truncated table cell with full-text hover tooltip.
pub(super) fn truncated_cell(
    ui: &mut Ui,
    palette: &Palette,
    text: &str,
    monospace: bool,
    selected: bool,
) -> egui::Response {
    let mut rt = RichText::new(text).size(12.5).color(palette.text_primary);
    if selected {
        rt = rt.strong();
    }
    if monospace {
        rt = rt.monospace();
    }
    ui.add(egui::Label::new(rt).truncate().sense(egui::Sense::click()))
}

/// Truncated cell label leaving click handling to a full-cell interaction rect underneath.
pub(super) fn truncated_text(
    ui: &mut Ui,
    palette: &Palette,
    text: &str,
    monospace: bool,
    selected: bool,
) -> egui::Response {
    let mut rt = RichText::new(text).size(12.5).color(palette.text_primary);
    if selected {
        rt = rt.strong();
    }
    if monospace {
        rt = rt.monospace();
    }
    ui.add(egui::Label::new(rt).truncate())
}

/// Detect standard `Ctrl+F` / `Cmd+F` search focus shortcut inside standalone tool windows.
pub(super) fn ctrl_f_pressed(ui: &Ui) -> bool {
    ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F))
}

/// Filter input with inline clear `×` button and optional programmatic focus request.
pub(super) fn search_input_focusable(
    ui: &mut Ui,
    query: &mut String,
    width: f32,
    hint: &str,
    request_focus: bool,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let input_w = if query.is_empty() {
            width.max(110.0)
        } else {
            (width - 26.0).max(84.0)
        };
        let resp = ui.add_sized(
            [input_w, 24.0],
            egui::TextEdit::singleline(query).hint_text(hint),
        );
        if request_focus {
            resp.request_focus();
        }
        if resp.changed() {
            changed = true;
        }
        if !query.is_empty() && ui.small_button("×").on_hover_text("清除筛选").clicked() {
            query.clear();
            changed = true;
        }
    });
    changed
}

/// Filter input with inline clear `×` button.
pub(super) fn search_input_with_clear(
    ui: &mut Ui,
    query: &mut String,
    width: f32,
    hint: &str,
) -> bool {
    search_input_focusable(ui, query, width, hint, false)
}

/// Smartly middle-truncate long filesystem paths keeping drive/root prefix and tail filename.
pub(super) fn middle_truncate_path(path: &str, max_chars: usize) -> String {
    let total = path.chars().count();
    if total <= max_chars || max_chars < 12 {
        return path.to_string();
    }
    let keep_head = (max_chars / 3).clamp(6, 22);
    let keep_tail = max_chars.saturating_sub(keep_head + 3);
    let head: String = path.chars().take(keep_head).collect();
    let tail: String = path.chars().skip(total.saturating_sub(keep_tail)).collect();
    format!("{head}...{tail}")
}

/// Desktop-style flat tab strip button delegating to `components::underline_tab`.
pub(super) fn desktop_tab_button(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    active: bool,
) -> egui::Response {
    crate::ui::components::underline_tab(ui, palette, label, active)
}

/// Container frame for data tables adapted to dark (`bg_base`) and light (`bg_surface`) themes.
pub(super) fn bordered_table_frame(palette: &Palette) -> Frame {
    let fill = if palette.mode.is_dark() {
        palette.bg_base
    } else {
        palette.bg_surface
    };
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(3))
}

pub(super) fn get_table_hovered_row(ui: &Ui, table_id: &str) -> Option<usize> {
    ui.ctx()
        .data(|d| d.get_temp::<Option<usize>>(egui::Id::new(("tbl_hover", table_id))))
        .flatten()
}

pub(super) fn set_table_hovered_row(ui: &Ui, table_id: &str, row: Option<usize>) {
    let id = egui::Id::new(("tbl_hover", table_id));
    let prev = ui.ctx().data(|d| d.get_temp::<Option<usize>>(id)).flatten();
    if prev != row {
        ui.ctx().data_mut(|d| d.insert_temp(id, row));
        ui.ctx().request_repaint();
    }
}

/// Paint crisp zebra stripe, full-row hover/selection highlight, left accent indicator,
/// and subtle horizontal/vertical grid hairlines inside a `TableBuilder` cell.
pub(super) fn paint_table_cell_bg(
    ui: &mut Ui,
    palette: &Palette,
    row_idx: usize,
    is_sel: bool,
    is_hovered: bool,
    is_first_col: bool,
    is_last_col: bool,
) {
    let rect = ui.max_rect().expand2(egui::vec2(4.0, 0.0));
    let bg = if is_sel {
        Some(palette.bg_selected)
    } else if is_hovered {
        Some(palette.bg_hover)
    } else if row_idx % 2 == 1 {
        Some(palette.table_alt_row)
    } else {
        None
    };
    if let Some(fill) = bg {
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    if is_sel && is_first_col {
        let bar = egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + 2.5, rect.max.y));
        ui.painter().rect_filled(bar, 0.0, palette.accent);
    }
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.bottom()),
            egui::pos2(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0_f32, palette.divider),
    );
    if !is_last_col {
        ui.painter().line_segment(
            [
                egui::pos2(rect.right(), rect.top()),
                egui::pos2(rect.right(), rect.bottom()),
            ],
            Stroke::new(1.0_f32, palette.divider),
        );
    }
}

/// Sortable table header label with `▲` / `▼` direction indicator.
pub(super) fn sort_header_button<C: PartialEq + Copy>(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    col: C,
    active_col: C,
    ascending: bool,
) -> bool {
    let text = if col == active_col {
        let arrow = if ascending { " ▲" } else { " ▼" };
        format!("{label}{arrow}")
    } else {
        label.to_string()
    };
    let color = if col == active_col {
        palette.accent
    } else {
        palette.text_primary
    };
    ui.add(egui::Button::new(RichText::new(text).size(12.0).strong().color(color)).frame(false))
        .clicked()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum CodeLang {
    #[default]
    Auto,
    Yaml,
    Json,
    CStyle,
    Plain,
}

pub(super) fn detect_code_lang(hint: &str) -> CodeLang {
    let lower = hint.trim().to_ascii_lowercase();
    if lower.ends_with(".yaml") || lower.ends_with(".yml") || lower.ends_with(".profile") {
        CodeLang::Yaml
    } else if lower.ends_with(".json") {
        CodeLang::Json
    } else if lower.ends_with(".jsp")
        || lower.ends_with(".jspx")
        || lower.ends_with(".java")
        || lower.ends_with(".php")
        || lower.ends_with(".cs")
        || lower.ends_with(".ashx")
        || lower.ends_with(".aspx")
        || lower.ends_with(".asp")
        || lower.ends_with(".js")
        || lower.ends_with(".mjs")
        || lower.ends_with(".template")
    {
        CodeLang::CStyle
    } else if lower.ends_with(".txt") {
        CodeLang::Plain
    } else {
        CodeLang::Auto
    }
}

pub(super) struct CodeAreaSpec<'a> {
    pub id_salt: &'a str,
    pub title: &'a str,
    pub editable: bool,
    pub show_copy: bool,
    pub max_height: f32,
    pub lang: CodeLang,
    pub wrap: bool,
}

struct SyntaxColors {
    normal: Color32,
    keyword: Color32,
    ty: Color32,
    string: Color32,
    comment: Color32,
    tag: Color32,
    number: Color32,
    key: Color32,
}

impl SyntaxColors {
    fn from_palette(palette: &Palette) -> Self {
        if palette.mode.is_dark() {
            Self {
                normal: palette.code_fg,
                keyword: Color32::from_rgb(0xcf, 0x8e, 0x6d),
                ty: Color32::from_rgb(0x6f, 0xaf, 0xbd),
                string: Color32::from_rgb(0x6a, 0xab, 0x73),
                comment: Color32::from_rgb(0x7a, 0x7e, 0x85),
                tag: Color32::from_rgb(0xd5, 0xb7, 0x78),
                number: Color32::from_rgb(0x2a, 0xac, 0xb8),
                key: Color32::from_rgb(0x56, 0xa8, 0xf5),
            }
        } else {
            Self {
                normal: palette.code_fg,
                keyword: Color32::from_rgb(0x00, 0x33, 0xb3),
                ty: Color32::from_rgb(0x00, 0x62, 0x7a),
                string: Color32::from_rgb(0x06, 0x7d, 0x17),
                comment: Color32::from_rgb(0x6e, 0x76, 0x81),
                tag: Color32::from_rgb(0x9e, 0x6a, 0x03),
                number: Color32::from_rgb(0x17, 0x50, 0xeb),
                key: Color32::from_rgb(0x87, 0x10, 0x94),
            }
        }
    }
}

fn push_span(job: &mut LayoutJob, text: &str, font: &FontId, color: Color32) {
    if !text.is_empty() {
        job.append(text, 0.0, TextFormat::simple(font.clone(), color));
    }
}

fn is_cstyle_keyword(w: &str) -> bool {
    matches!(
        w,
        "try"
            | "catch"
            | "finally"
            | "if"
            | "else"
            | "return"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "break"
            | "continue"
            | "new"
            | "class"
            | "public"
            | "private"
            | "protected"
            | "static"
            | "final"
            | "void"
            | "var"
            | "let"
            | "const"
            | "function"
            | "async"
            | "await"
            | "echo"
            | "eval"
            | "using"
            | "namespace"
            | "import"
            | "package"
            | "extends"
            | "implements"
            | "throw"
            | "throws"
            | "true"
            | "false"
            | "null"
            | "nil"
            | "this"
            | "byte"
            | "int"
            | "long"
            | "boolean"
            | "bool"
            | "string"
            | "object"
            | "foreach"
            | "in"
            | "require"
            | "module"
            | "exports"
    )
}

fn is_cstyle_builtin_type(w: &str) -> bool {
    matches!(
        w,
        "String"
            | "Object"
            | "Class"
            | "Thread"
            | "Throwable"
            | "Exception"
            | "Integer"
            | "ClassLoader"
            | "ByteArrayOutputStream"
            | "InputStream"
            | "Method"
            | "System"
            | "Convert"
            | "Encoding"
            | "Assembly"
            | "HttpContext"
            | "Buffer"
            | "require"
            | "request"
            | "response"
            | "application"
            | "pageContext"
            | "session"
            | "out"
            | "Request"
            | "Response"
            | "Server"
    )
}

fn highlight_yaml_line(job: &mut LayoutJob, line: &str, font: &FontId, c: &SyntaxColors) {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        push_span(job, line, font, c.comment);
        return;
    }
    if let Some(colon_idx) = line.find(':') {
        let before = &line[..colon_idx];
        let is_key = !before.trim().is_empty()
            && !before.trim_start().starts_with('"')
            && !before.trim_start().starts_with('\'');
        if is_key {
            let lead_ws_len = before.len() - before.trim_start().len();
            if lead_ws_len > 0 {
                push_span(job, &before[..lead_ws_len], font, c.normal);
            }
            let key_part = &before[lead_ws_len..];
            if let Some(rest_after_dash) = key_part.strip_prefix("- ") {
                push_span(job, "- ", font, c.tag);
                push_span(job, rest_after_dash, font, c.key);
            } else {
                push_span(job, key_part, font, c.key);
            }
            push_span(job, ":", font, c.normal);
            highlight_yaml_value(job, &line[colon_idx + 1..], font, c);
            return;
        }
    }
    if let Some(idx) = line.find("- ") {
        if line[..idx].chars().all(char::is_whitespace) {
            push_span(job, &line[..idx], font, c.normal);
            push_span(job, "- ", font, c.tag);
            highlight_yaml_value(job, &line[idx + 2..], font, c);
            return;
        }
    }
    highlight_yaml_value(job, line, font, c);
}

fn highlight_yaml_value(job: &mut LayoutJob, val: &str, font: &FontId, c: &SyntaxColors) {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        push_span(job, val, font, c.normal);
        return;
    }
    if val.contains("@@@CHANNEL") {
        let mut rest = val;
        while let Some(pos) = rest.find("@@@CHANNEL") {
            push_span(job, &rest[..pos], font, c.string);
            push_span(job, "@@@CHANNEL", font, c.tag);
            rest = &rest[pos + "@@@CHANNEL".len()..];
        }
        push_span(job, rest, font, c.string);
        return;
    }
    if (trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('\'') && trimmed.ends_with('\''))
    {
        push_span(job, val, font, c.string);
    } else if matches!(trimmed, "true" | "false" | "null" | "~")
        || trimmed.chars().all(|ch| ch.is_ascii_digit())
    {
        push_span(job, val, font, c.number);
    } else if val.contains("->") {
        let mut rest = val;
        while let Some(pos) = rest.find("->") {
            push_span(job, &rest[..pos], font, c.ty);
            push_span(job, "->", font, c.keyword);
            rest = &rest[pos + 2..];
        }
        push_span(job, rest, font, c.ty);
    } else {
        push_span(job, val, font, c.string);
    }
}

fn highlight_json_line(job: &mut LayoutJob, line: &str, font: &FontId, c: &SyntaxColors) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let after = line[i..].trim_start();
            let color = if after.starts_with(':') {
                c.key
            } else {
                c.string
            };
            push_span(job, &line[start..i], font, color);
        } else if b.is_ascii_digit()
            || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'.' | b'e' | b'E' | b'+' | b'-'))
            {
                i += 1;
            }
            push_span(job, &line[start..i], font, c.number);
        } else if line[i..].starts_with("true")
            || line[i..].starts_with("false")
            || line[i..].starts_with("null")
        {
            let kw = if line[i..].starts_with("false") { 5 } else { 4 };
            push_span(job, &line[i..i + kw], font, c.keyword);
            i += kw;
        } else {
            let ch = line[i..].chars().next().unwrap_or(' ');
            let next = i + ch.len_utf8();
            let color = if matches!(ch, '{' | '}' | '[' | ']') {
                c.tag
            } else {
                c.normal
            };
            push_span(job, &line[i..next], font, color);
            i = next;
        }
    }
}

fn highlight_cstyle_line(job: &mut LayoutJob, line: &str, font: &FontId, c: &SyntaxColors) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &line[i..];
        if rest.starts_with("//") {
            push_span(job, rest, font, c.comment);
            return;
        }
        if let Some(after_open) = rest.strip_prefix("/*") {
            if let Some(end) = after_open.find("*/") {
                let stop = i + 2 + end + 2;
                push_span(job, &line[i..stop], font, c.comment);
                i = stop;
            } else {
                push_span(job, rest, font, c.comment);
                return;
            }
            continue;
        }
        let mut matched_tag = false;
        for tag in ["<%@", "<%=", "<%", "%>", "<?php", "<?=", "?>"] {
            if rest.starts_with(tag) {
                push_span(job, tag, font, c.tag);
                i += tag.len();
                matched_tag = true;
                break;
            }
        }
        if matched_tag {
            continue;
        }
        if let Some(after_open) = rest.strip_prefix("{{") {
            if let Some(end) = after_open.find("}}") {
                let stop = i + 2 + end + 2;
                push_span(job, &line[i..stop], font, c.tag);
                i = stop;
                continue;
            }
        }
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let quote = b;
            let start = i;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            push_span(job, &line[start..i], font, c.string);
        } else if b.is_ascii_alphabetic() || b == b'_' || b == b'$' {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$')
            {
                i += 1;
            }
            let word = &line[start..i];
            let color = if is_cstyle_keyword(word) {
                c.keyword
            } else if is_cstyle_builtin_type(word) {
                c.ty
            } else {
                c.normal
            };
            push_span(job, word, font, color);
        } else if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_hexdigit() || matches!(bytes[i], b'x' | b'X' | b'.' | b'L'))
            {
                i += 1;
            }
            push_span(job, &line[start..i], font, c.number);
        } else {
            let ch = rest.chars().next().unwrap_or(' ');
            let next = i + ch.len_utf8();
            push_span(job, &line[i..next], font, c.normal);
            i = next;
        }
    }
}

pub(super) fn build_syntax_layout_job(
    text: &str,
    lang: CodeLang,
    font: FontId,
    palette: &Palette,
    wrap_width: f32,
) -> LayoutJob {
    let resolved = match lang {
        CodeLang::Auto => {
            let trimmed = text.trim_start();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                CodeLang::Json
            } else if trimmed.starts_with("supportPayload:")
                || trimmed.starts_with("name:")
                || trimmed.starts_with("request:")
            {
                CodeLang::Yaml
            } else {
                CodeLang::CStyle
            }
        }
        other => other,
    };

    if resolved == CodeLang::Plain {
        let mut job = LayoutJob::simple(text.to_owned(), font, palette.code_fg, wrap_width);
        job.wrap.max_width = wrap_width;
        return job;
    }

    let colors = SyntaxColors::from_palette(palette);
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let lines: Vec<&str> = text.split('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
        match resolved {
            CodeLang::Yaml => highlight_yaml_line(&mut job, line, &font, &colors),
            CodeLang::Json => highlight_json_line(&mut job, line, &font, &colors),
            CodeLang::CStyle | CodeLang::Auto => {
                highlight_cstyle_line(&mut job, line, &font, &colors)
            }
            CodeLang::Plain => push_span(&mut job, line, &font, colors.normal),
        }
        if idx + 1 < lines.len() {
            push_span(&mut job, "\n", &font, colors.normal);
        }
    }
    job
}

/// Line-numbered, syntax-highlighted code/YAML viewer & editor adapted to dark/light `Palette`.
/// Uses a non-wrapping `LayoutJob` (`wrap = false`) or visual-row-synced wrapping (`wrap = true`).
pub(super) fn numbered_code_area(
    ui: &mut Ui,
    palette: &Palette,
    spec: CodeAreaSpec<'_>,
    text: &mut String,
    right_extra: impl FnOnce(&mut Ui),
) -> bool {
    let mut changed = false;
    let mono_font = egui::TextStyle::Monospace.resolve(ui.style());
    let viewport_w = ui.available_width();
    let line_count = text.split('\n').count().max(1);
    let max_chars = text
        .split('\n')
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0);
    let line_digits = line_count.to_string().len().max(2);
    let gutter_w = (line_digits as f32 * 8.0 + 16.0).max(34.0);
    let min_editor_w = (viewport_w - gutter_w - 32.0).max(220.0);
    let unwrapped_w = (max_chars as f32 * 7.8 + 48.0).max(min_editor_w);
    let wrap_width = if spec.wrap {
        (min_editor_w - 8.0).max(160.0)
    } else {
        f32::INFINITY
    };

    let gutter_text = if spec.wrap {
        let mut out = Vec::new();
        for (idx, line) in text.split('\n').enumerate() {
            let line_no = idx + 1;
            let mut ljob = LayoutJob::simple(
                line.to_owned(),
                mono_font.clone(),
                palette.code_fg,
                wrap_width,
            );
            ljob.wrap.max_width = wrap_width;
            let rows = ui.fonts(|f| f.layout_job(ljob)).rows.len().max(1);
            out.push(format!("{line_no:>line_digits$}"));
            for _ in 1..rows {
                out.push(" ".repeat(line_digits));
            }
        }
        out.join("\n")
    } else {
        (1..=line_count)
            .map(|n| format!("{n:>line_digits$}"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let mut gutter_job = LayoutJob::simple(
        gutter_text,
        mono_font.clone(),
        palette.text_muted,
        f32::INFINITY,
    );
    gutter_job.wrap.max_width = f32::INFINITY;

    let pal_copy = *palette;
    let lang = spec.lang;
    let mut layouter = move |ui: &Ui, buf: &str, _wrap_width: f32| {
        let job = build_syntax_layout_job(buf, lang, mono_font.clone(), &pal_copy, wrap_width);
        ui.fonts(|f| f.layout_job(job))
    };

    Frame::NONE
        .fill(palette.code_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(CornerRadius::same(4))
        .show(ui, |ui| {
            Frame::NONE
                .fill(palette.bg_elevated)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(spec.title)
                                .size(12.0)
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if spec.show_copy && ui.small_button("复制").clicked() {
                                copy_to_clipboard(ui.ctx(), text);
                            }
                            right_extra(ui);
                        });
                    });
                });
            hline(ui, palette);

            let scroll_res = if spec.wrap {
                egui::ScrollArea::vertical()
                    .id_salt(spec.id_salt)
                    .max_height(spec.max_height)
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        ui.horizontal_top(|ui| {
                            let start_y = ui.cursor().min.y;
                            let gutter_alloc = ui.allocate_ui_with_layout(
                                egui::vec2(gutter_w, 0.0),
                                Layout::top_down(Align::RIGHT),
                                |ui| {
                                    ui.add_space(2.0);
                                    ui.add(egui::Label::new(gutter_job).selectable(false));
                                },
                            );
                            ui.add_space(8.0);
                            let sep_x = gutter_alloc.response.rect.right() + 4.0;
                            let ed_resp = if spec.editable {
                                let r = ui.add(
                                    egui::TextEdit::multiline(text)
                                        .layouter(&mut layouter)
                                        .text_color(palette.code_fg)
                                        .code_editor()
                                        .frame(false)
                                        .desired_width(wrap_width)
                                        .desired_rows(12),
                                );
                                if r.changed() {
                                    changed = true;
                                }
                                r
                            } else {
                                let mut read_buf = text.as_str();
                                ui.add(
                                    egui::TextEdit::multiline(&mut read_buf)
                                        .layouter(&mut layouter)
                                        .text_color(palette.code_fg)
                                        .frame(false)
                                        .desired_width(wrap_width),
                                )
                            };
                            let bottom_y = gutter_alloc
                                .response
                                .rect
                                .bottom()
                                .max(ed_resp.rect.bottom());
                            ui.painter().line_segment(
                                [egui::pos2(sep_x, start_y), egui::pos2(sep_x, bottom_y)],
                                Stroke::new(1.0_f32, palette.divider),
                            );
                        });
                        ui.add_space(6.0);
                    })
            } else {
                egui::ScrollArea::both()
                    .id_salt(spec.id_salt)
                    .max_height(spec.max_height)
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        ui.horizontal_top(|ui| {
                            let start_y = ui.cursor().min.y;
                            let gutter_alloc = ui.allocate_ui_with_layout(
                                egui::vec2(gutter_w, 0.0),
                                Layout::top_down(Align::RIGHT),
                                |ui| {
                                    ui.add_space(2.0);
                                    ui.add(egui::Label::new(gutter_job).selectable(false));
                                },
                            );
                            ui.add_space(8.0);
                            let sep_x = gutter_alloc.response.rect.right() + 4.0;
                            let ed_resp = if spec.editable {
                                let r = ui.add(
                                    egui::TextEdit::multiline(text)
                                        .layouter(&mut layouter)
                                        .text_color(palette.code_fg)
                                        .code_editor()
                                        .frame(false)
                                        .desired_width(unwrapped_w)
                                        .desired_rows(12),
                                );
                                if r.changed() {
                                    changed = true;
                                }
                                r
                            } else {
                                let mut read_buf = text.as_str();
                                ui.add(
                                    egui::TextEdit::multiline(&mut read_buf)
                                        .layouter(&mut layouter)
                                        .text_color(palette.code_fg)
                                        .frame(false)
                                        .desired_width(unwrapped_w),
                                )
                            };
                            ui.add_space(24.0);
                            let bottom_y = gutter_alloc
                                .response
                                .rect
                                .bottom()
                                .max(ed_resp.rect.bottom());
                            ui.painter().line_segment(
                                [egui::pos2(sep_x, start_y), egui::pos2(sep_x, bottom_y)],
                                Stroke::new(1.0_f32, palette.divider),
                            );
                        });
                        ui.add_space(6.0);
                    })
            };
            let _ = scroll_res;
        });

    changed
}

pub(super) fn task_progress_fraction(task: &TaskStatus) -> Option<f32> {
    match task.progress_total {
        Some(total) if total > 0 => {
            Some((task.progress_done as f32 / total as f32).clamp(0.0, 1.0))
        }
        _ => match task.state {
            TaskState::Done => Some(1.0),
            _ => None,
        },
    }
}

pub(super) fn task_state_label(st: TaskState) -> &'static str {
    match st {
        TaskState::Queued => "排队中",
        TaskState::Running => "运行中",
        TaskState::Done => "已完成",
        TaskState::Failed => "失败",
        TaskState::Cancelled => "已取消",
    }
}

pub(super) fn task_state_tone(st: TaskState) -> BadgeTone {
    match st {
        TaskState::Queued => BadgeTone::Neutral,
        TaskState::Running => BadgeTone::Info,
        TaskState::Done => BadgeTone::Success,
        TaskState::Failed => BadgeTone::Danger,
        TaskState::Cancelled => BadgeTone::Warning,
    }
}

pub(super) fn task_state_badge(ui: &mut Ui, palette: &Palette, st: TaskState) {
    status_badge(ui, palette, task_state_label(st), task_state_tone(st));
}

pub(super) fn format_audit_ts(ts: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts.trim()) {
        dt.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    } else {
        ts.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::BackendHandle;
    use crate::ui::theme::ThemeMode;

    #[test]
    fn task_progress_fraction_computes_bounds() {
        let mut t = TaskStatus {
            id: "t1".into(),
            kind: "scan".into(),
            shell_id: None,
            state: TaskState::Running,
            created_at_ms: 0,
            finished_at_ms: None,
            progress_done: 5,
            progress_total: Some(10),
            message: String::new(),
            pages: 1,
            total_chars: 0,
            error: None,
            preview: None,
        };
        assert_eq!(task_progress_fraction(&t), Some(0.5));

        t.progress_done = 25;
        assert_eq!(task_progress_fraction(&t), Some(1.0));

        t.progress_total = None;
        assert_eq!(task_progress_fraction(&t), None);

        t.state = TaskState::Done;
        assert_eq!(task_progress_fraction(&t), Some(1.0));
    }

    #[test]
    fn headless_render_all_global_pages_dark_and_light_without_panic() {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let sample = backend
            .sample_c2_profiles()
            .into_iter()
            .next()
            .expect("sample c2 profile");
        let saved = backend
            .save_c2_profile(sample.name.clone(), sample.body)
            .wait_blocking()
            .expect("save sample c2 profile");
        assert!(saved.valid);

        let mut state = DesktopAppState::new(backend);
        state.health = Some(state.backend.health().wait_blocking().expect("health"));
        state.c2_profiles = state
            .backend
            .list_c2_profiles()
            .wait_blocking()
            .expect("list c2 profiles");

        let ctx = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };

        let pages = [
            PageKind::Home,
            PageKind::Generator,
            PageKind::Profiles,
            PageKind::Mcp,
            PageKind::AuditTasks,
            PageKind::Settings,
            PageKind::About,
        ];

        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            state.theme = theme;
            crate::ui::theme::apply_theme(&ctx, theme);
            for page in pages {
                for _ in 0..3 {
                    let _ = ctx.run(raw_input.clone(), |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            render(ui, page, &mut state);
                        });
                    });
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
        }
    }

    #[test]
    fn headless_narrow_home_and_non_wrapping_code_area_align() {
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        state.theme = ThemeMode::Light;

        let ctx = egui::Context::default();
        crate::ui::theme::apply_theme(&ctx, ThemeMode::Light);

        let narrow_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 720.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(narrow_input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, PageKind::Home, &mut state);
            });
        });

        let long_line = "Object cls = Class.forName(\"java.net.URLClassLoader\").getConstructor(java.net.URL[].class, ClassLoader.class).newInstance();";
        let mut sample = format!("<%\n{long_line}\n{long_line}\n%>");
        let mut measured_rows = 0usize;
        let _ = ctx.run(narrow_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(300.0);
                let pal = state.palette();
                numbered_code_area(
                    ui,
                    &pal,
                    CodeAreaSpec {
                        id_salt: "test_nowrap",
                        title: "test",
                        editable: true,
                        show_copy: false,
                        max_height: 180.0,
                        lang: CodeLang::CStyle,
                        wrap: false,
                    },
                    &mut sample,
                    |_| {},
                );
                let mono = egui::TextStyle::Monospace.resolve(ui.style());
                let mut job =
                    egui::text::LayoutJob::simple(sample.clone(), mono, pal.code_fg, f32::INFINITY);
                job.wrap.max_width = f32::INFINITY;
                let galley = ui.fonts(|f| f.layout_job(job));
                measured_rows = galley.rows.len();
            });
        });
        assert_eq!(measured_rows, 4, "long lines must not soft-wrap");
    }

    #[test]
    fn online_unknown_latency_never_displays_zero_ms_in_home() {
        use crate::backend::{
            BasicInfo, ChunkConfig, ProxyConfig, PublicShellProfile, RuntimeKind, ServerMode,
            ShellAuth, ShellProfile, TextEncoding, Timeouts,
        };
        let backend = BackendHandle::new_in_memory().expect("in-memory backend");
        let mut state = DesktopAppState::new(backend);
        let profile = ShellProfile {
            id: "s1".into(),
            url: "http://127.0.0.1:8080/wsnext_test.jsp".into(),
            runtime: RuntimeKind::Java,
            server_mode: ServerMode::Mini,
            payload: "wsnext".into(),
            cryption: "xor".into(),
            encoding: TextEncoding::Auto,
            auth: ShellAuth::default(),
            headers: Vec::new(),
            req_left: String::new(),
            req_right: String::new(),
            c2_profile: String::new(),
            proxy: ProxyConfig::default(),
            timeouts: Timeouts::default(),
            chunk: ChunkConfig::default(),
            err_retry_num: 0,
            remark: "local tomcat".into(),
            note: String::new(),
            env: Default::default(),
            extras: serde_json::Value::Null,
        };
        state
            .shells
            .push(PublicShellProfile::from_profile(&profile));
        state.selected_shell_id = Some("s1".into());
        state.mark_shell_online(
            "s1",
            Some(BasicInfo {
                os: "Windows 11".into(),
                user: "nox".into(),
                arch: "64".into(),
                hostname: "HOST1".into(),
            }),
            None,
        );

        let ctx = egui::Context::default();
        crate::ui::theme::apply_theme(&ctx, ThemeMode::Dark);
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };

        let mut texts_unknown = Vec::new();
        let out = ctx.run(raw_input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, PageKind::Home, &mut state);
            });
        });
        for clipped in out.shapes {
            if let egui::epaint::Shape::Text(t) = clipped.shape {
                texts_unknown.push(t.galley.text().to_string());
            }
        }
        assert!(
            !texts_unknown.iter().any(|s| s.contains("0 ms")),
            "unknown latency must never show 0 ms; got {:?}",
            texts_unknown
        );

        state.mark_shell_online("s1", None, Some(42));
        let mut texts_measured = Vec::new();
        let out2 = ctx.run(raw_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, PageKind::Home, &mut state);
            });
        });
        for clipped in out2.shapes {
            if let egui::epaint::Shape::Text(t) = clipped.shape {
                texts_measured.push(t.galley.text().to_string());
            }
        }
        assert!(
            texts_measured.iter().any(|s| s.contains("42 ms")),
            "measured latency 42 ms must render in home; got {:?}",
            texts_measured
        );

        state.mark_shell_online(
            "s1",
            Some(BasicInfo {
                os: String::new(),
                user: String::new(),
                arch: String::new(),
                hostname: String::new(),
            }),
            Some(88),
        );
        let mut texts_empty_info = Vec::new();
        let raw_input3 = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let out3 = ctx.run(raw_input3, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render(ui, PageKind::Home, &mut state);
            });
        });
        for clipped in out3.shapes {
            if let egui::epaint::Shape::Text(t) = clipped.shape {
                texts_empty_info.push(t.galley.text().to_string());
            }
        }
        assert!(
            !texts_empty_info.iter().any(|s| s.contains("- / - / - / -")),
            "empty BasicInfo must never render placeholder dashes; got {:?}",
            texts_empty_info
        );
        assert!(
            !texts_empty_info
                .iter()
                .any(|s| s == "进入工作台" || s == "工作台快捷入口"),
            "main table must not show SaaS bottom preview/shortcut card; got {:?}",
            texts_empty_info
        );
        assert!(
            texts_empty_info.iter().any(|s| s == "local tomcat"),
            "full-bleed table must render real target remark; got {:?}",
            texts_empty_info
        );
    }

    #[test]
    fn path_truncation_and_syntax_highlight_work_in_dark_and_light() {
        let long = r"C:\Users\nox\.gemini\antigravity-cli\brain\13e23658-6443-4709-81bb-42cfb8578e21\scratch\demo_appdata\ws-next\data.db";
        let short = middle_truncate_path(long, 48);
        assert!(short.chars().count() <= 48);
        assert!(short.contains("..."));
        assert!(short.ends_with("data.db"));

        let cjk = "C:\\测试目录\\很长很长的子目录名\\工作区数据\\ws-next\\data.db";
        let short_cjk = middle_truncate_path(cjk, 26);
        assert!(short_cjk.chars().count() <= 26);
        assert!(short_cjk.ends_with("data.db"));

        assert_eq!(detect_code_lang("server.jsp"), CodeLang::CStyle);
        assert_eq!(detect_code_lang("default.yaml"), CodeLang::Yaml);
        assert_eq!(detect_code_lang("schema.json"), CodeLang::Json);

        let font = FontId::new(12.5, egui::FontFamily::Monospace);
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let pal = crate::ui::theme::palette(mode);
            let j1 = build_syntax_layout_job(
                "<%@ page %><% String x = \"ok\"; // comment %>",
                CodeLang::CStyle,
                font.clone(),
                &pal,
                f32::INFINITY,
            );
            assert!(j1.sections.len() >= 3);
            let j2 = build_syntax_layout_job(
                "name: demo\nrequest:\n  requestBody: \"@@@CHANNEL\"",
                CodeLang::Yaml,
                font.clone(),
                &pal,
                f32::INFINITY,
            );
            assert!(j2.sections.len() >= 4);
            let j3 = build_syntax_layout_job(
                "{\"method\": \"tools/call\", \"count\": 2, \"ok\": true}",
                CodeLang::Json,
                font.clone(),
                &pal,
                f32::INFINITY,
            );
            assert!(j3.sections.len() >= 5);
        }
    }
}
