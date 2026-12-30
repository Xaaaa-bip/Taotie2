//! InteractiveShellTab: Slim multi-session terminal header + metadata strip + full-bleed
//! terminal canvas with write-time ANSI parsing and pinned bottom prompt input.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{Color32, CornerRadius, FontId, Frame, Key, Margin, RichText, Stroke, Ui, Vec2};
use serde::{Deserialize, Serialize};

use crate::backend::{PendingResult, TerminalPollResult, TerminalSessionInfo};
use crate::ui::components::{
    copy_to_clipboard, error_banner, ghost_button, hline, primary_button, secondary_button,
    status_badge, BadgeTone,
};
use crate::ui::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::theme::{self, metrics, Palette};
use crate::ui::workbench::common::{take_tab_refresh, workbench_toolbar};

const TERMINAL_PREFS_KEY: &str = "terminal.preferences";
const ANSI_LAYOUT_MAX_BYTES: usize = 64 * 1024;
const UNATTACHED_BUFFER_KEY: &str = "";
const META_BAR_H: f32 = 22.0;

fn default_poll_interval_ms() -> u64 {
    250
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalPrefs {
    font_size: f32,
    scrollback: usize,
    encoding: String,
    echo_local: bool,
    reconnect_delay_ms: u64,
    #[serde(default = "default_poll_interval_ms")]
    poll_interval_ms: u64,
}

impl Default for TerminalPrefs {
    fn default() -> Self {
        Self {
            font_size: metrics::FONT_MD,
            scrollback: 2000,
            encoding: "utf-8".to_string(),
            echo_local: true,
            reconnect_delay_ms: 3000,
            poll_interval_ms: default_poll_interval_ms(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnsiColor {
    Muted,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
}

fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let inv = 1.0 - t;
    let r = (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8;
    let g = (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8;
    let bl = (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8;
    Color32::from_rgb(r, g, bl)
}

impl AnsiColor {
    fn to_color32(self, palette: &Palette) -> Color32 {
        match self {
            AnsiColor::Muted => palette.text_muted,
            AnsiColor::Red => palette.danger,
            AnsiColor::Green => palette.success,
            AnsiColor::Yellow => palette.warning,
            AnsiColor::Blue => palette.accent_text,
            AnsiColor::Magenta => blend_color(palette.danger, palette.accent_text, 0.5),
            AnsiColor::Cyan => blend_color(palette.success, palette.accent_text, 0.55),
            AnsiColor::White => palette.text_primary,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AnsiSpan {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) color: Option<AnsiColor>,
}

/// Windows paths in shell prompts are case-insensitive: cmd.exe may render
/// `C:\Windows\System32>` while the runtime reports `C:\Windows\system32> `.
fn ends_with_ignore_ascii_case(text: &str, suffix: &str) -> bool {
    text.len() >= suffix.len()
        && text.as_bytes()[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

#[derive(Debug, Default, Clone)]
pub(crate) struct TerminalSessionBuffer {
    clean_text: String,
    spans: Vec<AnsiSpan>,
    line_count: usize,
    current_color: Option<AnsiColor>,
    pending_esc: String,
}

impl TerminalSessionBuffer {
    pub(crate) fn clean_text(&self) -> &str {
        &self.clean_text
    }

    pub(crate) fn spans(&self) -> &[AnsiSpan] {
        &self.spans
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.clean_text.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.clean_text.clear();
        self.spans.clear();
        self.line_count = 0;
        self.current_color = None;
        self.pending_esc.clear();
    }

    fn push_clean_plain(&mut self, chunk: &str, color: Option<AnsiColor>) {
        if chunk.is_empty() {
            return;
        }
        let start = self.clean_text.len();
        self.clean_text.push_str(chunk);
        let end = self.clean_text.len();
        self.line_count += chunk.bytes().filter(|&b| b == b'\n').count();
        if let Some(last) = self.spans.last_mut() {
            if last.end == start && last.color == color {
                last.end = end;
                return;
            }
        }
        self.spans.push(AnsiSpan { start, end, color });
    }

    fn backspace_clean(&mut self) {
        let Some(last) = self.clean_text.chars().next_back() else {
            return;
        };
        // Backspace never erases across a line break.
        if last == '\n' || last == '\r' {
            return;
        }
        let new_len = self.clean_text.len() - last.len_utf8();
        self.clean_text.truncate(new_len);
        let mut trimmed = Vec::with_capacity(self.spans.len());
        for span in &self.spans {
            if span.start >= new_len {
                continue;
            }
            let new_end = span.end.min(new_len);
            if span.start < new_end {
                trimmed.push(AnsiSpan {
                    start: span.start,
                    end: new_end,
                    color: span.color,
                });
            }
        }
        self.spans = trimmed;
    }

    fn push_clean_chunk(&mut self, chunk: &str, color: Option<AnsiColor>) {
        if chunk.is_empty() {
            return;
        }
        if chunk.as_bytes().contains(&0x08) {
            let mut parts = chunk.split('\x08');
            if let Some(first) = parts.next() {
                self.push_clean_plain(first, color);
            }
            for part in parts {
                self.backspace_clean();
                self.push_clean_plain(part, color);
            }
            return;
        }
        self.push_clean_plain(chunk, color);
    }

    pub(crate) fn append_output(&mut self, raw: &str) {
        if raw.is_empty() && self.pending_esc.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.pending_esc);
        let mut cur_color = self.current_color;
        strip_and_parse_ansi(raw, &mut pending, &mut cur_color, |chunk, color| {
            self.push_clean_chunk(chunk, color);
        });
        self.pending_esc = pending;
        self.current_color = cur_color;
    }

    pub(crate) fn append_status_line(&mut self, line: &str) {
        if !self.clean_text.is_empty() && !self.clean_text.ends_with('\n') {
            self.push_clean_chunk("\n", None);
        }
        self.append_output(line);
        if !self.clean_text.ends_with('\n') {
            self.push_clean_chunk("\n", None);
        }
    }

    /// Remove a trailing shell prompt (e.g. `D:\cc\tomcat>` without newline) from
    /// the scrollback, because the terminal canvas renders its own inline prompt row.
    pub(crate) fn strip_trailing_prompt(&mut self, prompt: &str) {
        let p = prompt.trim_end();
        if p.is_empty() {
            return;
        }
        // Strip up to two duplicate prompts at the tail (older runtimes may echo them).
        for _ in 0..2 {
            let trimmed_len = self.clean_text.trim_end_matches([' ', '\t', '\r']).len();
            if trimmed_len >= p.len()
                && ends_with_ignore_ascii_case(&self.clean_text[..trimmed_len], p)
            {
                let cut = trimmed_len - p.len();
                self.clean_text.truncate(cut);
                let mut trimmed = Vec::with_capacity(self.spans.len());
                for span in &self.spans {
                    if span.start >= cut {
                        continue;
                    }
                    let new_end = span.end.min(cut);
                    if span.start < new_end {
                        trimmed.push(AnsiSpan {
                            start: span.start,
                            end: new_end,
                            color: span.color,
                        });
                    }
                }
                self.spans = trimmed;
                self.line_count = self.clean_text.bytes().filter(|&b| b == b'\n').count();
            } else {
                break;
            }
        }
    }

    pub(crate) fn trim_scrollback(&mut self, max_lines: usize) {
        let limit = max_lines.clamp(200, 20_000);
        if self.line_count <= limit {
            return;
        }
        let drop_lines = self.line_count - limit;
        let mut seen = 0usize;
        let mut cut = 0usize;
        for (idx, b) in self.clean_text.bytes().enumerate() {
            if b == b'\n' {
                seen += 1;
                if seen == drop_lines {
                    cut = idx + 1;
                    break;
                }
            }
        }
        if cut == 0 || cut > self.clean_text.len() || !self.clean_text.is_char_boundary(cut) {
            return;
        }
        self.clean_text.drain(0..cut);
        self.line_count = self.line_count.saturating_sub(drop_lines);
        let mut trimmed = Vec::with_capacity(self.spans.len());
        for span in &self.spans {
            if span.end <= cut {
                continue;
            }
            let new_start = span.start.saturating_sub(cut);
            let new_end = span.end - cut;
            if new_start < new_end {
                trimmed.push(AnsiSpan {
                    start: new_start,
                    end: new_end,
                    color: span.color,
                });
            }
        }
        self.spans = trimmed;
    }
}

fn map_ansi_rgb(r: u8, g: u8, b: u8) -> Option<AnsiColor> {
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    if max_c < 90 {
        return Some(AnsiColor::Muted);
    }
    if max_c - min_c < 32 {
        return if max_c > 200 {
            Some(AnsiColor::White)
        } else {
            Some(AnsiColor::Muted)
        };
    }
    let hr = r >= max_c.saturating_sub(48);
    let hg = g >= max_c.saturating_sub(48);
    let hb = b >= max_c.saturating_sub(48);
    match (hr, hg, hb) {
        (true, false, false) => Some(AnsiColor::Red),
        (false, true, false) => Some(AnsiColor::Green),
        (true, true, false) => Some(AnsiColor::Yellow),
        (false, false, true) => Some(AnsiColor::Blue),
        (true, false, true) => Some(AnsiColor::Magenta),
        (false, true, true) => Some(AnsiColor::Cyan),
        _ => Some(AnsiColor::White),
    }
}

fn map_ansi_256(code: u16) -> Option<AnsiColor> {
    match code {
        0 | 8 => Some(AnsiColor::Muted),
        1 | 9 => Some(AnsiColor::Red),
        2 | 10 => Some(AnsiColor::Green),
        3 | 11 => Some(AnsiColor::Yellow),
        4 | 12 => Some(AnsiColor::Blue),
        5 | 13 => Some(AnsiColor::Magenta),
        6 | 14 => Some(AnsiColor::Cyan),
        7 | 15 => Some(AnsiColor::White),
        16..=231 => {
            let idx = (code - 16) as u8;
            let r = (idx / 36) * 51;
            let g = ((idx % 36) / 6) * 51;
            let b = (idx % 6) * 51;
            map_ansi_rgb(r, g, b)
        }
        232..=243 => Some(AnsiColor::Muted),
        244..=255 => Some(AnsiColor::White),
        _ => None,
    }
}

fn apply_sgr_params(params: &str, current_color: &mut Option<AnsiColor>) {
    if params.is_empty() {
        *current_color = None;
        return;
    }
    let codes: Vec<u16> = params
        .split(';')
        .map(|part| {
            let base = part.split(':').next().unwrap_or("");
            if base.is_empty() {
                0
            } else {
                base.parse::<u16>().unwrap_or(u16::MAX)
            }
        })
        .collect();
    let mut idx = 0usize;
    while idx < codes.len() {
        match codes[idx] {
            0 | 39 => *current_color = None,
            2 => *current_color = Some(AnsiColor::Muted),
            22 => {
                if *current_color == Some(AnsiColor::Muted) {
                    *current_color = None;
                }
            }
            30 | 90 => *current_color = Some(AnsiColor::Muted),
            31 | 91 => *current_color = Some(AnsiColor::Red),
            32 | 92 => *current_color = Some(AnsiColor::Green),
            33 | 93 => *current_color = Some(AnsiColor::Yellow),
            34 | 94 => *current_color = Some(AnsiColor::Blue),
            35 | 95 => *current_color = Some(AnsiColor::Magenta),
            36 | 96 => *current_color = Some(AnsiColor::Cyan),
            37 | 97 => *current_color = Some(AnsiColor::White),
            38 => {
                if idx + 2 < codes.len() && codes[idx + 1] == 5 {
                    *current_color = map_ansi_256(codes[idx + 2]);
                    idx += 2;
                } else if idx + 4 < codes.len() && codes[idx + 1] == 2 {
                    *current_color = map_ansi_rgb(
                        codes[idx + 2].min(255) as u8,
                        codes[idx + 3].min(255) as u8,
                        codes[idx + 4].min(255) as u8,
                    );
                    idx += 4;
                }
            }
            48 => {
                if idx + 2 < codes.len() && codes[idx + 1] == 5 {
                    idx += 2;
                } else if idx + 4 < codes.len() && codes[idx + 1] == 2 {
                    idx += 4;
                }
            }
            _ => {}
        }
        idx += 1;
    }
}

fn strip_and_parse_ansi(
    raw: &str,
    pending_esc: &mut String,
    current_color: &mut Option<AnsiColor>,
    mut on_chunk: impl FnMut(&str, Option<AnsiColor>),
) {
    if raw.is_empty() && pending_esc.is_empty() {
        return;
    }
    let combined_owned: String;
    let input: &str = if pending_esc.is_empty() {
        raw
    } else {
        combined_owned = format!("{pending_esc}{raw}");
        pending_esc.clear();
        &combined_owned
    };

    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut text_start = 0usize;

    while i < len {
        match bytes[i] {
            b'\r' => {
                if text_start < i {
                    on_chunk(&input[text_start..i], *current_color);
                }
                i += 1;
                text_start = i;
            }
            0x1b => {
                if text_start < i {
                    on_chunk(&input[text_start..i], *current_color);
                }
                if i + 1 >= len {
                    pending_esc.push_str(&input[i..]);
                    return;
                }
                match bytes[i + 1] {
                    b'[' => {
                        let mut j = i + 2;
                        let mut finished = false;
                        while j < len {
                            let b = bytes[j];
                            if (0x40..=0x7e).contains(&b) {
                                if b == b'm' {
                                    apply_sgr_params(&input[i + 2..j], current_color);
                                }
                                i = j + 1;
                                finished = true;
                                break;
                            } else if (0x20..=0x3f).contains(&b) {
                                j += 1;
                            } else {
                                i = j;
                                finished = true;
                                break;
                            }
                        }
                        if !finished {
                            if len - i <= 64 {
                                pending_esc.push_str(&input[i..]);
                                return;
                            }
                            i += 2;
                        }
                        text_start = i;
                    }
                    b']' => {
                        let mut j = i + 2;
                        let mut finished = false;
                        while j < len {
                            if bytes[j] == 0x07 {
                                i = j + 1;
                                finished = true;
                                break;
                            } else if bytes[j] == 0x1b {
                                if j + 1 >= len {
                                    if len - i <= 256 {
                                        pending_esc.push_str(&input[i..]);
                                        return;
                                    }
                                    i = len;
                                    finished = true;
                                    break;
                                } else if bytes[j + 1] == b'\\' {
                                    i = j + 2;
                                    finished = true;
                                    break;
                                } else {
                                    i = j;
                                    finished = true;
                                    break;
                                }
                            }
                            j += 1;
                        }
                        if !finished {
                            if len - i <= 256 {
                                pending_esc.push_str(&input[i..]);
                                return;
                            }
                            i = len;
                        }
                        text_start = i;
                    }
                    b'(' | b')' | b'*' | b'+' => {
                        if i + 2 >= len {
                            pending_esc.push_str(&input[i..]);
                            return;
                        }
                        i += 3;
                        text_start = i;
                    }
                    b'P' | b'X' | b'^' | b'_' => {
                        let mut j = i + 2;
                        let mut finished = false;
                        while j < len {
                            if bytes[j] == 0x1b {
                                if j + 1 >= len {
                                    if len - i <= 256 {
                                        pending_esc.push_str(&input[i..]);
                                        return;
                                    }
                                    i = len;
                                    finished = true;
                                    break;
                                } else if bytes[j + 1] == b'\\' {
                                    i = j + 2;
                                    finished = true;
                                    break;
                                }
                            }
                            j += 1;
                        }
                        if !finished {
                            if len - i <= 256 {
                                pending_esc.push_str(&input[i..]);
                                return;
                            }
                            i = len;
                        }
                        text_start = i;
                    }
                    b if (0x20..=0x7e).contains(&b) => {
                        i += 2;
                        text_start = i;
                    }
                    _ => {
                        i += 1;
                        text_start = i;
                    }
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    if text_start < len {
        on_chunk(&input[text_start..len], *current_color);
    }
}

pub(crate) fn build_ansi_layout_job(
    text: &str,
    spans: &[AnsiSpan],
    font: FontId,
    palette: &Palette,
    default_fg: Color32,
    wrap_width: f32,
) -> egui::text::LayoutJob {
    if text.len() > ANSI_LAYOUT_MAX_BYTES || spans.is_empty() {
        let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, default_fg, wrap_width);
        job.wrap.max_width = wrap_width;
        return job;
    }

    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let mut cursor = 0usize;

    for span in spans {
        let start = span.start.min(text.len());
        let end = span.end.min(text.len());
        if start < cursor || start >= end {
            continue;
        }
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            let mut plain =
                egui::text::LayoutJob::simple(text.to_owned(), font, default_fg, wrap_width);
            plain.wrap.max_width = wrap_width;
            return plain;
        }
        if start > cursor {
            job.append(
                &text[cursor..start],
                0.0,
                egui::TextFormat::simple(font.clone(), default_fg),
            );
        }
        let color = span
            .color
            .map(|c| c.to_color32(palette))
            .unwrap_or(default_fg);
        job.append(
            &text[start..end],
            0.0,
            egui::TextFormat::simple(font.clone(), color),
        );
        cursor = end;
    }

    if cursor < text.len() {
        job.append(
            &text[cursor..],
            0.0,
            egui::TextFormat::simple(font, default_fg),
        );
    }

    debug_assert_eq!(job.text.len(), text.len());
    job
}

enum SessionTabAction {
    None,
    Select,
    Close,
}

fn terminal_session_tab(
    ui: &mut Ui,
    palette: &Palette,
    id_salt: &str,
    label: &str,
    hover_tip: &str,
    active: bool,
) -> SessionTabAction {
    let bold_font = theme::semibold_font_for(ui, metrics::FONT_SM);
    let font = if active {
        bold_font.clone()
    } else {
        FontId::proportional(metrics::FONT_SM)
    };
    let label_w = ui.fonts(|f| {
        f.layout_no_wrap(label.to_string(), bold_font, palette.text_primary)
            .size()
            .x
    });
    let pad_left = 8.0;
    let gap = 5.0;
    let close_size = 14.0;
    let pad_right = 5.0;
    let total_w = pad_left + label_w + gap + close_size + pad_right;
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(total_w, metrics::CONTROL_H), egui::Sense::hover());

    let close_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - pad_right - close_size * 0.5, rect.center().y),
        Vec2::splat(close_size),
    );
    let tab_click_rect =
        egui::Rect::from_min_max(rect.min, egui::pos2(close_rect.left() - 2.0, rect.max.y));

    let tab_resp = ui
        .interact(
            tab_click_rect,
            ui.id().with(("term_tab_sel", id_salt)),
            egui::Sense::click(),
        )
        .on_hover_text(hover_tip);
    let close_resp = ui
        .interact(
            close_rect,
            ui.id().with(("term_tab_close", id_salt)),
            egui::Sense::click(),
        )
        .on_hover_text("关闭该终端会话");

    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered() || tab_resp.hovered() || close_resp.hovered();
        let bg = if active {
            palette.bg_selected
        } else if hovered {
            palette.bg_hover
        } else {
            palette.bg_elevated
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(metrics::RADIUS_INSET), bg);
        if active {
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left() + 1.0, rect.top() + 1.0),
                    egui::pos2(rect.right() - 1.0, rect.top() + 1.0),
                ],
                Stroke::new(2.0_f32, palette.accent),
            );
        } else {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(metrics::RADIUS_INSET),
                Stroke::new(metrics::STROKE_UI, palette.divider),
                egui::StrokeKind::Inside,
            );
        }

        let text_col = if active || tab_resp.hovered() {
            palette.text_primary
        } else {
            palette.text_muted
        };
        let galley = ui.fonts(|f| f.layout_no_wrap(label.to_string(), font, text_col));
        let text_pos = egui::pos2(
            rect.left() + pad_left,
            rect.center().y - galley.size().y * 0.5 + if active { 0.5 } else { 0.0 },
        );
        ui.painter().galley(text_pos, galley, text_col);

        if close_resp.hovered() {
            ui.painter().rect_filled(
                close_rect,
                CornerRadius::same(metrics::RADIUS_INSET),
                palette.danger_soft,
            );
        }
        let cross_col = if close_resp.hovered() {
            palette.danger
        } else {
            palette.text_muted
        };
        let c = close_rect.center();
        let half = 3.0;
        let stroke = Stroke::new(metrics::STROKE_ICON, cross_col);
        ui.painter().line_segment(
            [
                egui::pos2(c.x - half, c.y - half),
                egui::pos2(c.x + half, c.y + half),
            ],
            stroke,
        );
        ui.painter().line_segment(
            [
                egui::pos2(c.x + half, c.y - half),
                egui::pos2(c.x - half, c.y + half),
            ],
            stroke,
        );
    }

    if close_resp.clicked() {
        SessionTabAction::Close
    } else if tab_resp.clicked() {
        SessionTabAction::Select
    } else {
        SessionTabAction::None
    }
}

struct InteractiveShellState {
    initialized: bool,
    program: String,
    workdir: String,
    cols: u16,
    rows: u16,
    sessions: Vec<TerminalSessionInfo>,
    active_terminal_id: Option<String>,
    cwd: String,
    prompt: String,
    running: bool,
    last_exit_code: Option<i64>,
    auto_scroll: bool,
    session_buffers: HashMap<String, TerminalSessionBuffer>,
    command_input: String,
    history: Vec<String>,
    history_idx: Option<usize>,
    prefs: TerminalPrefs,
    error: Option<String>,
    pending_initial_cmd: Option<String>,
    auto_focus_cmd: bool,
    last_poll_at: Instant,
    create_started_at: Option<Instant>,
    input_started_at: Option<Instant>,
    interrupt_started_at: Option<Instant>,
    pending_create: Option<PendingResult<TerminalSessionInfo>>,
    pending_list: Option<PendingResult<Vec<TerminalSessionInfo>>>,
    pending_input: Option<PendingResult<TerminalPollResult>>,
    pending_poll: Option<PendingResult<TerminalPollResult>>,
    pending_interrupt: Option<PendingResult<()>>,
    pending_interrupt_tid: Option<String>,
    pending_close: Option<PendingResult<()>>,
    pending_close_tid: Option<String>,
    pending_resize: Option<PendingResult<()>>,
    pending_history: Option<PendingResult<Vec<String>>>,
    pending_load_prefs: Option<PendingResult<Option<String>>>,
    pending_save_prefs: Option<PendingResult<()>>,
    #[cfg(test)]
    last_cmd_input_rect: Option<egui::Rect>,
}

impl Default for InteractiveShellState {
    fn default() -> Self {
        Self {
            initialized: false,
            program: String::new(),
            workdir: String::new(),
            cols: 100,
            rows: 28,
            sessions: Vec::new(),
            active_terminal_id: None,
            cwd: String::new(),
            prompt: "$".to_string(),
            running: false,
            last_exit_code: None,
            auto_scroll: true,
            session_buffers: HashMap::new(),
            command_input: String::new(),
            history: Vec::new(),
            history_idx: None,
            prefs: TerminalPrefs::default(),
            error: None,
            pending_initial_cmd: None,
            auto_focus_cmd: true,
            last_poll_at: Instant::now(),
            create_started_at: None,
            input_started_at: None,
            interrupt_started_at: None,
            pending_create: None,
            pending_list: None,
            pending_input: None,
            pending_poll: None,
            pending_interrupt: None,
            pending_interrupt_tid: None,
            pending_close: None,
            pending_close_tid: None,
            pending_resize: None,
            pending_history: None,
            pending_load_prefs: None,
            pending_save_prefs: None,
            #[cfg(test)]
            last_cmd_input_rect: None,
        }
    }
}

impl InteractiveShellState {
    fn active_buffer_key(&self) -> &str {
        self.active_terminal_id
            .as_deref()
            .unwrap_or(UNATTACHED_BUFFER_KEY)
    }

    fn buffer_for(&self, key: &str) -> Option<&TerminalSessionBuffer> {
        self.session_buffers.get(key)
    }

    fn active_buffer(&self) -> Option<&TerminalSessionBuffer> {
        self.buffer_for(self.active_buffer_key())
    }

    fn active_has_output(&self) -> bool {
        self.active_buffer().is_some_and(|b| !b.is_empty())
    }

    fn clear_active_buffer(&mut self) {
        let key = self.active_buffer_key().to_string();
        if let Some(buf) = self.session_buffers.get_mut(&key) {
            buf.clear();
        }
    }

    fn append_output_for(&mut self, session_key: &str, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let max_lines = self.prefs.scrollback;
        let buf = self
            .session_buffers
            .entry(session_key.to_string())
            .or_default();
        buf.append_output(raw);
        buf.trim_scrollback(max_lines);
    }

    fn append_status_line_for(&mut self, session_key: &str, line: &str) {
        if line.is_empty() {
            return;
        }
        let max_lines = self.prefs.scrollback;
        let buf = self
            .session_buffers
            .entry(session_key.to_string())
            .or_default();
        buf.append_status_line(line);
        buf.trim_scrollback(max_lines);
    }

    /// Echo a locally-typed command without duplicating the remote prompt:
    /// if the buffer already ends with the current prompt (e.g. Windows cmd /Q
    /// waiting for input), append ` cmd` + newline to that line; otherwise start
    /// a new prompt line.
    fn echo_local_command(&mut self, session_key: &str, prompt: &str, cmd: &str) {
        let max_lines = self.prefs.scrollback;
        let prompt = prompt.trim_end();
        let buf = self
            .session_buffers
            .entry(session_key.to_string())
            .or_default();
        let clean = buf.clean_text();
        let last_line = clean.rsplit('\n').next().unwrap_or("");
        if !clean.is_empty()
            && !clean.ends_with('\n')
            && !prompt.is_empty()
            && ends_with_ignore_ascii_case(last_line.trim_end(), prompt)
        {
            buf.append_output(&format!(
                " {cmd}
"
            ));
        } else {
            buf.append_status_line(&format!("{prompt} {cmd}"));
        }
        buf.trim_scrollback(max_lines);
    }

    fn apply_poll(&mut self, res: TerminalPollResult) {
        let tid = if res.terminal_id.is_empty() {
            self.active_buffer_key().to_string()
        } else {
            res.terminal_id.clone()
        };
        let is_active = self.active_terminal_id.as_deref() == Some(tid.as_str())
            || (self.active_terminal_id.is_none() && tid == UNATTACHED_BUFFER_KEY);

        self.append_output_for(&tid, &res.output);
        if !res.prompt.is_empty() {
            if let Some(buf) = self.session_buffers.get_mut(&tid) {
                buf.strip_trailing_prompt(&res.prompt);
            }
        }
        if is_active {
            if !res.prompt.is_empty() {
                self.prompt = res.prompt;
            }
            self.running = res.running && !res.closed;
            if let Some(code) = res.exit_code {
                self.last_exit_code = Some(code);
            }
        }
        if res.closed {
            self.append_status_line_for(
                &tid,
                &format!(
                    "[会话已关闭{}]",
                    res.exit_code
                        .map(|c| format!(" (退出码: {c})"))
                        .unwrap_or_default()
                ),
            );
        }
    }
}

pub fn render(ui: &mut Ui, shell_id: &str, state: &mut DesktopAppState) {
    let palette = state.palette();
    let backend = state.backend.clone();
    let force_refresh = take_tab_refresh(state, shell_id, WorkbenchTab::InteractiveShell);

    let mut do_create = false;
    let mut do_list = force_refresh;
    let mut do_send_cmd: Option<String> = None;
    let mut do_interrupt = false;
    let mut do_close_tid: Option<String> = None;
    let mut do_resize = false;
    let mut do_save_prefs = false;
    let mut do_load_history: Option<String> = None;

    {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        if !st.initialized {
            st.initialized = true;
            st.pending_load_prefs = Some(backend.get_setting(TERMINAL_PREFS_KEY));
            do_list = true;
        }
    }

    let mut toast_ok: Option<String> = None;
    let mut toast_err: Option<String> = None;
    let mut online_ms: Option<u64> = None;
    let mut mark_online = false;
    {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);

        if let Some(Ok(Some(raw))) = PendingResult::poll_slot(&mut st.pending_load_prefs) {
            if let Ok(parsed) = serde_json::from_str::<TerminalPrefs>(&raw) {
                st.prefs = parsed;
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_save_prefs) {
            match res {
                Ok(()) => toast_ok = Some("终端设置已保存".to_string()),
                Err(e) => toast_err = Some(format!("保存终端设置失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_list) {
            match res {
                Ok(list) => {
                    st.sessions = list;
                    if let Some(active_id) = st.active_terminal_id.clone() {
                        if !st.sessions.iter().any(|s| s.terminal_id == active_id) {
                            st.active_terminal_id = None;
                            st.running = false;
                        }
                    }
                    if st.active_terminal_id.is_none() {
                        if let Some(first) = st.sessions.first().cloned() {
                            let tid = first.terminal_id.clone();
                            st.active_terminal_id = Some(tid.clone());
                            st.cwd = first.cwd;
                            st.prompt = if first.prompt.is_empty() {
                                "$".into()
                            } else {
                                first.prompt
                            };
                            st.running = first.running;
                            let is_empty_buf = st
                                .buffer_for(&tid)
                                .map(TerminalSessionBuffer::is_empty)
                                .unwrap_or(true);
                            if !first.initial_output.is_empty() && is_empty_buf {
                                st.append_output_for(&tid, &first.initial_output);
                            }
                            do_load_history = Some(tid);
                        }
                    }
                }
                Err(e) => st.error = Some(format!("获取终端会话列表失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_create) {
            let ms = st
                .create_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(info) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    let tid = info.terminal_id.clone();
                    st.active_terminal_id = Some(tid.clone());
                    st.cwd = info.cwd.clone();
                    st.prompt = if info.prompt.is_empty() {
                        "$".into()
                    } else {
                        info.prompt.clone()
                    };
                    st.running = info.running;
                    st.last_exit_code = None;
                    st.auto_focus_cmd = true;
                    st.append_status_line_for(
                        &tid,
                        &format!(
                            "[已启动会话 {} | 目录: {}]",
                            info.terminal_id,
                            if info.cwd.is_empty() { "-" } else { &info.cwd }
                        ),
                    );
                    if !info.initial_output.is_empty() {
                        st.append_output_for(&tid, &info.initial_output);
                    }
                    if let Some(queued) = st.pending_initial_cmd.take() {
                        if st.prefs.echo_local {
                            let p = st.prompt.clone();
                            st.echo_local_command(&tid, &p, &queued);
                        }
                        if st.history.last().map(String::as_str) != Some(queued.as_str()) {
                            st.history.push(queued.clone());
                        }
                        st.history_idx = None;
                        st.input_started_at = Some(Instant::now());
                        st.pending_input =
                            Some(backend.terminal_input(tid.clone(), format!("{queued}\n")));
                    }
                    do_list = true;
                    do_load_history = Some(tid);
                }
                Err(e) => {
                    st.pending_initial_cmd = None;
                    let msg = format!("创建交互终端失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_input) {
            let ms = st
                .input_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            match res {
                Ok(poll) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.error = None;
                    st.apply_poll(poll);
                    st.last_poll_at = Instant::now();
                }
                Err(e) => {
                    let msg = format!("发送终端输入失败: {e}");
                    st.error = Some(msg.clone());
                    toast_err = Some(msg);
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_poll) {
            match res {
                Ok(poll) => {
                    if !poll.output.is_empty() {
                        mark_online = true;
                    }
                    st.apply_poll(poll);
                }
                Err(e) => {
                    st.error = Some(format!("轮询终端输出失败: {e}"));
                    st.running = false;
                }
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_interrupt) {
            let ms = st
                .interrupt_started_at
                .take()
                .map(|t| (t.elapsed().as_millis() as u64).max(1));
            let target_tid = st
                .pending_interrupt_tid
                .take()
                .or_else(|| st.active_terminal_id.clone())
                .unwrap_or_else(|| UNATTACHED_BUFFER_KEY.to_string());
            match res {
                Ok(()) => {
                    mark_online = true;
                    if ms.is_some() {
                        online_ms = ms;
                    }
                    st.append_status_line_for(&target_tid, "^C");
                    toast_ok = Some("已发送中断信号".to_string());
                }
                Err(e) => toast_err = Some(format!("发送中断失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_close) {
            let closed_tid = st.pending_close_tid.take();
            match res {
                Ok(()) => {
                    if let Some(tid) = closed_tid {
                        st.session_buffers.remove(&tid);
                        st.sessions.retain(|s| s.terminal_id != tid);
                        if st.active_terminal_id.as_deref() == Some(tid.as_str()) {
                            st.running = false;
                            st.active_terminal_id = None;
                            st.last_exit_code = None;
                            st.append_status_line_for(UNATTACHED_BUFFER_KEY, "[终端已断开]");
                        }
                    } else {
                        st.running = false;
                        st.active_terminal_id = None;
                        st.last_exit_code = None;
                        st.append_status_line_for(UNATTACHED_BUFFER_KEY, "[终端已断开]");
                    }
                    do_list = true;
                    toast_ok = Some("终端会话已关闭".to_string());
                }
                Err(e) => toast_err = Some(format!("关闭终端失败: {e}")),
            }
        }
        if let Some(res) = PendingResult::poll_slot(&mut st.pending_resize) {
            if let Err(e) = res {
                toast_err = Some(format!("调整尺寸失败: {e}"));
            } else {
                toast_ok = Some("已调整终端窗口尺寸".to_string());
            }
        }
        if let Some(Ok(hist)) = PendingResult::poll_slot(&mut st.pending_history) {
            for h in hist {
                if !st.history.contains(&h) {
                    st.history.push(h);
                }
            }
        }
    }

    if mark_online {
        state.mark_shell_online(shell_id, None, online_ms);
    }
    if let Some(ok) = toast_ok {
        state.toast_success(ok.clone());
        state.push_log(LogLevel::Info, format!("[{shell_id}] {ok}"));
    }
    if let Some(err) = toast_err {
        state.toast_error(err.clone());
        state.push_log(LogLevel::Error, format!("[{shell_id}] {err}"));
    }

    let conn_state = state
        .shell_states
        .get(shell_id)
        .cloned()
        .unwrap_or_default();
    let is_offline = matches!(conn_state, TargetConnState::Offline { .. });
    let mut cancel_creating = false;

    let term_cmd_id = egui::Id::new(("term_cmd_input", shell_id));

    // 1. Slim Multi-Session Terminal Header Bar
    let mut copied_all = false;
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    workbench_toolbar(ui, &palette, |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        let creating = st.pending_create.is_some();
        let has_active = st.active_terminal_id.is_some();
        let has_output = st.active_has_output();

        ui.horizontal(|ui| {
            let sessions_clone = st.sessions.clone();
            if !sessions_clone.is_empty() {
                for (idx, sess) in sessions_clone.iter().enumerate() {
                    let is_sel =
                        st.active_terminal_id.as_deref() == Some(sess.terminal_id.as_str());
                    let label = format!("会话 {}", idx + 1);
                    match terminal_session_tab(
                        ui,
                        &palette,
                        &sess.terminal_id,
                        &label,
                        &sess.terminal_id,
                        is_sel,
                    ) {
                        SessionTabAction::Select => {
                            let tid = sess.terminal_id.clone();
                            st.active_terminal_id = Some(tid.clone());
                            st.cwd = sess.cwd.clone();
                            st.prompt = if sess.prompt.is_empty() {
                                "$".into()
                            } else {
                                sess.prompt.clone()
                            };
                            st.running = sess.running;
                            st.last_exit_code = None;
                            let is_empty_buf = st
                                .buffer_for(&tid)
                                .map(TerminalSessionBuffer::is_empty)
                                .unwrap_or(true);
                            if !sess.initial_output.is_empty() && is_empty_buf {
                                st.append_output_for(&tid, &sess.initial_output);
                            }
                            do_load_history = Some(tid);
                        }
                        SessionTabAction::Close => {
                            do_close_tid = Some(sess.terminal_id.clone());
                        }
                        SessionTabAction::None => {}
                    }
                }
                status_badge(
                    ui,
                    &palette,
                    if st.running { "运行中" } else { "已连接" },
                    BadgeTone::Success,
                );
            }

            let create_clicked = ui
                .add_enabled_ui(!creating, |ui| {
                    if has_active {
                        secondary_button(ui, &palette, "+ 新建")
                    } else {
                        primary_button(ui, &palette, "新建会话")
                    }
                })
                .inner
                .clicked();
            if create_clicked {
                do_create = true;
            }
            if creating {
                ui.spinner();
            }
            if let Some(code) = st.last_exit_code {
                status_badge(
                    ui,
                    &palette,
                    &format!("exit {code}"),
                    if code == 0 {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Warning
                    },
                );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                ui.scope(|ui| {
                    let w = &mut ui.visuals_mut().widgets;
                    w.inactive.weak_bg_fill = palette.bg_elevated;
                    w.inactive.bg_fill = palette.bg_elevated;
                    w.inactive.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border);
                    w.hovered.weak_bg_fill = palette.bg_hover;
                    w.hovered.bg_fill = palette.bg_hover;
                    w.hovered.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.border_strong);
                    w.open.weak_bg_fill = palette.bg_selected;
                    w.open.bg_fill = palette.bg_selected;
                    w.open.bg_stroke = Stroke::new(metrics::STROKE_UI, palette.accent);
                    ui.spacing_mut().button_padding = Vec2::new(8.0, 3.0);
                    ui.menu_button(
                        RichText::new("设置 ▼")
                            .size(metrics::FONT_MD)
                            .color(palette.text_primary),
                        |ui| {
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_min_width(276.0);
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                ui.label(
                                    RichText::new("终端配置")
                                        .font(theme::semibold_font_for(ui, metrics::FONT_SM))
                                        .color(palette.text_primary),
                                );
                                hline(ui, &palette);
                                egui::Grid::new(("term_settings_grid", shell_id))
                                    .num_columns(2)
                                    .spacing([10.0, 6.0])
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("终端程序")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(&mut st.program)
                                                .id(egui::Id::new(("term_prog", shell_id)))
                                                .desired_width(168.0)
                                                .hint_text("默认终端"),
                                        );
                                        ui.end_row();

                                        ui.label(
                                            RichText::new("工作目录")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(&mut st.workdir)
                                                .id(egui::Id::new(("term_wd", shell_id)))
                                                .desired_width(168.0)
                                                .hint_text("工作目录"),
                                        );
                                        ui.end_row();

                                        ui.label(
                                            RichText::new("字符编码")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                                            for enc in ["utf-8", "gbk", "gb2312"] {
                                                let active =
                                                    st.prefs.encoding.eq_ignore_ascii_case(enc);
                                                if ghost_button(
                                                    ui,
                                                    &palette,
                                                    &enc.to_ascii_uppercase(),
                                                    active,
                                                )
                                                .clicked()
                                                {
                                                    st.prefs.encoding = enc.to_string();
                                                }
                                            }
                                        });
                                        ui.end_row();

                                        ui.label(
                                            RichText::new("列 / 行")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                                            ui.add(
                                                egui::DragValue::new(&mut st.cols).range(40..=240),
                                            );
                                            ui.label(
                                                RichText::new("×")
                                                    .size(metrics::FONT_SM)
                                                    .color(palette.text_muted),
                                            );
                                            ui.add(
                                                egui::DragValue::new(&mut st.rows).range(12..=80),
                                            );
                                            if ui
                                                .add_enabled_ui(has_active, |ui| {
                                                    secondary_button(ui, &palette, "应用")
                                                })
                                                .inner
                                                .clicked()
                                            {
                                                do_resize = true;
                                            }
                                        });
                                        ui.end_row();

                                        ui.label(
                                            RichText::new("字号 / 回滚")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                            ui.add(
                                                egui::DragValue::new(&mut st.prefs.font_size)
                                                    .range(10.0..=24.0)
                                                    .speed(1.0)
                                                    .fixed_decimals(0)
                                                    .suffix("px"),
                                            );
                                            ui.add(
                                                egui::DragValue::new(&mut st.prefs.scrollback)
                                                    .range(200..=20000)
                                                    .speed(100)
                                                    .suffix("行"),
                                            );
                                        });
                                        ui.end_row();

                                        ui.label(
                                            RichText::new("轮询间隔")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut st.prefs.poll_interval_ms)
                                                .range(100..=5000)
                                                .speed(50)
                                                .suffix(" ms"),
                                        );
                                        ui.end_row();

                                        ui.label(
                                            RichText::new("交互选项")
                                                .size(metrics::FONT_SM)
                                                .color(palette.text_muted),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                            ui.checkbox(&mut st.auto_scroll, "自动滚底");
                                            ui.checkbox(&mut st.prefs.echo_local, "本地回显");
                                        });
                                        ui.end_row();
                                    });
                                hline(ui, &palette);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if primary_button(ui, &palette, "保存设置").clicked() {
                                            st.prefs.font_size =
                                                st.prefs.font_size.round().clamp(10.0, 24.0);
                                            do_save_prefs = true;
                                            ui.close_menu();
                                        }
                                        if secondary_button(ui, &palette, "重置").clicked() {
                                            st.prefs = TerminalPrefs::default();
                                        }
                                    },
                                );
                            });
                        },
                    );
                });
                if ui
                    .add_enabled_ui(has_output, |ui| secondary_button(ui, &palette, "清屏"))
                    .inner
                    .clicked()
                {
                    st.clear_active_buffer();
                }
                if ui
                    .add_enabled_ui(has_output, |ui| secondary_button(ui, &palette, "复制"))
                    .inner
                    .clicked()
                {
                    let text = st
                        .active_buffer()
                        .map(TerminalSessionBuffer::clean_text)
                        .unwrap_or("");
                    copy_to_clipboard(ui.ctx(), text);
                    copied_all = true;
                }
                if secondary_button(ui, &palette, "刷新").clicked() {
                    do_list = true;
                }
                if has_active && secondary_button(ui, &palette, "中断").clicked() {
                    do_interrupt = true;
                }
            });
        });
    });
    if copied_all {
        state.toast_info("终端输出已复制");
    }

    let err_copy = state
        .workbench_store
        .get::<InteractiveShellState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        if error_banner(ui, &palette, &err) {
            state
                .workbench_store
                .get_or_default::<InteractiveShellState>(shell_id)
                .error = None;
        }
        hline(ui, &palette);
    }

    // 2. Slim 22px terminal metadata strip cleanly OUTSIDE the black canvas
    {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        let has_active = st.active_terminal_id.is_some();
        let creating = st.pending_create.is_some();
        let meta_resp = Frame::NONE
            .fill(palette.bg_elevated)
            .inner_margin(Margin::symmetric(10, 2))
            .show(ui, |ui| {
                let avail_w = ui.available_width();
                let target_w = if avail_w.is_finite() && avail_w > 0.0 {
                    avail_w
                } else {
                    120.0
                };
                let inner_h = META_BAR_H - 4.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(target_w, inner_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        let cwd_txt = if st.cwd.is_empty() { "~" } else { &st.cwd };
                        ui.label(
                            RichText::new(format!(
                                "{cwd_txt}  ·  {}×{}  ·  {}",
                                st.cols,
                                st.rows,
                                st.prefs.encoding.to_ascii_uppercase()
                            ))
                            .size(metrics::FONT_XS)
                            .monospace()
                            .color(palette.text_muted),
                        );
                        if st.pending_poll.is_some() || st.pending_input.is_some() || creating {
                            ui.add(egui::Spinner::new().size(12.0));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if has_active {
                                let pull_btn = egui::Button::new(
                                    RichText::new("拉取输出")
                                        .size(metrics::FONT_XS)
                                        .color(palette.text_primary),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(metrics::STROKE_UI, palette.border))
                                .corner_radius(CornerRadius::same(metrics::RADIUS_INSET))
                                .min_size(Vec2::new(0.0, inner_h));
                                if ui.add(pull_btn).clicked() {
                                    if let Some(tid) = &st.active_terminal_id {
                                        st.pending_poll = Some(backend.terminal_poll(tid.clone()));
                                    }
                                }
                            }
                        });
                    },
                );
            });
        let r = meta_resp.response.rect;
        ui.painter().line_segment(
            [
                egui::pos2(r.left(), r.bottom()),
                egui::pos2(r.right(), r.bottom()),
            ],
            Stroke::new(metrics::STROKE_UI, palette.divider),
        );
    }

    let term_bg = palette.terminal_bg;
    let term_fg = palette.terminal_fg;

    // 3. Full-bleed terminal canvas: scrollback with an inline terminal prompt
    //    (prompt follows output like a real terminal; no separate bottom input bar).
    egui::CentralPanel::default()
        .frame(
            Frame::NONE
                .fill(term_bg)
                .inner_margin(Margin::symmetric(12, 8)),
        )
        .show_inside(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let st = state
                .workbench_store
                .get_or_default::<InteractiveShellState>(shell_id);
            let has_active = st.active_terminal_id.is_some();
            let creating = st.pending_create.is_some();
            let sending = st.pending_input.is_some();
            let input_enabled = !(is_offline && !has_active);
            let active_buf_key = st.active_buffer_key().to_string();
            let term_out_id = egui::Id::new(("term_out_edit", shell_id, active_buf_key.as_str()));
            let term_font_size = st.prefs.font_size.round().clamp(10.0, 24.0);
            let prompt_row_h = (term_font_size * 1.45 + 6.0).max(metrics::CONTROL_H);
            let viewport_h = ui.available_height().max(48.0);
            let mut clicked_blank_canvas = false;

            egui::ScrollArea::both()
                .id_salt(("term_out_scroll", shell_id, active_buf_key.as_str()))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .max_height(viewport_h)
                .min_scrolled_height(viewport_h)
                .auto_shrink([false, false])
                .stick_to_bottom(st.auto_scroll)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let content_top = ui.cursor().top();
                    let active_has_output = st.active_has_output();
                    if !has_active && !active_has_output {
                        if creating {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                                ui.spinner();
                                ui.label(
                                    RichText::new(
                                        "正在建立交互终端会话，初始化远端 PTY / 交互进程...",
                                    )
                                    .monospace()
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                                );
                                if secondary_button(ui, &palette, "取消等待").clicked() {
                                    cancel_creating = true;
                                }
                            });
                        } else {
                            let hint = if is_offline {
                                "# 当前目标离线，请先点击顶部「测试」检查连通性后再新建交互终端。"
                            } else {
                                "# 尚未建立交互终端会话 — 点击上方「新建会话」，或直接在终端中输入首条命令按 Enter 自动建连。"
                            };
                            ui.label(
                                RichText::new(hint)
                                    .monospace()
                                    .size(metrics::FONT_SM)
                                    .color(palette.text_muted),
                            );
                        }
                    }

                    if let Some(buf) = st.buffer_for(&active_buf_key).filter(|b| !b.is_empty()) {
                        let mut text_ref = buf.clean_text();
                        let spans = buf.spans();
                        let font = FontId::monospace(term_font_size);
                        let mut layouter = |ui: &Ui, text: &str, wrap_width: f32| {
                            let job = build_ansi_layout_job(
                                text,
                                spans,
                                font.clone(),
                                &palette,
                                term_fg,
                                wrap_width,
                            );
                            ui.fonts(|f| f.layout_job(job))
                        };
                        ui.add(
                            egui::TextEdit::multiline(&mut text_ref)
                                .id(term_out_id)
                                .font(FontId::monospace(term_font_size))
                                .text_color(term_fg)
                                .frame(false)
                                .desired_width(f32::INFINITY)
                                .desired_rows(1)
                                .layouter(&mut layouter),
                        );
                    }

                    // Inline terminal prompt line (follows scrollback output).
                    ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.set_min_height(prompt_row_h);
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                let cwd_trim = st.cwd.trim();
                let cwd_norm = cwd_trim
                    .trim_end_matches([' ', '\t', '\r'])
                    .to_ascii_lowercase();
                let prompt_trim = st.prompt.trim_start();
                let prompt_norm = prompt_trim.to_ascii_lowercase();
                let prompt_str = if cwd_trim.is_empty()
                    || cwd_trim == "~"
                    || (!cwd_norm.is_empty() && prompt_norm.contains(&cwd_norm))
                {
                    st.prompt.clone()
                } else {
                    format!("{cwd_trim} {}", st.prompt)
                };
                let prompt_col = if input_enabled {
                    if palette.mode.is_dark() {
                        palette.success
                    } else {
                        palette.accent_text
                    }
                } else {
                    palette.text_disabled
                };
                ui.label(
                    RichText::new(&prompt_str)
                        .font(FontId::monospace(term_font_size))
                        .color(prompt_col),
                );
                ui.add_space(4.0);
                let edit_w = (ui.available_width() - 6.0).max(120.0);
                let hint = if !input_enabled {
                    " 目标处于离线状态，请先测试连接..."
                } else if !has_active {
                    " 输入命令按 Enter 自动新建会话并发送..."
                } else {
                    ""
                };
                let edit = ui
                    .add_enabled(
                        input_enabled,
                        egui::TextEdit::singleline(&mut st.command_input)
                            .id(term_cmd_id)
                            .font(FontId::monospace(term_font_size))
                            .text_color(if input_enabled {
                                term_fg
                            } else {
                                palette.text_disabled
                            })
                            .vertical_align(egui::Align::Center)
                            .frame(false)
                            .desired_width(edit_w)
                            .hint_text(hint),
                    )
                    .on_hover_text("Enter 发送，↑/↓ 切换历史，Ctrl+C 中断，Ctrl+L 清屏，Ctrl+U 清行");

                #[cfg(test)]
                {
                    st.last_cmd_input_rect = Some(edit.rect);
                }

                if input_enabled && st.auto_focus_cmd && !ui.ctx().wants_keyboard_input() {
                    edit.request_focus();
                    st.auto_focus_cmd = false;
                }

                let out_focused = ui.ctx().memory(|m| m.has_focus(term_out_id));
                let has_or_lost_focus = edit.has_focus() || edit.lost_focus();
                let ctrl_c = ui.input(|i| {
                    i.modifiers.ctrl && !i.modifiers.alt && i.key_pressed(Key::C)
                });
                let ctrl_l = ui.input(|i| {
                    (i.modifiers.ctrl || i.modifiers.command)
                        && !i.modifiers.alt
                        && i.key_pressed(Key::L)
                });
                let ctrl_u = ui.input(|i| {
                    (i.modifiers.ctrl || i.modifiers.command)
                        && !i.modifiers.alt
                        && i.key_pressed(Key::U)
                });
                let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                let text_has_sel = |id: egui::Id| -> bool {
                    egui::TextEdit::load_state(ui.ctx(), id)
                        .and_then(|s| s.cursor.char_range())
                        .map(|r| r.primary.index != r.secondary.index)
                        .unwrap_or(false)
                };
                let any_term_selection = text_has_sel(edit.id) || text_has_sel(term_out_id);

                if clicked_blank_canvas && !any_term_selection {
                    edit.request_focus();
                }

                let interrupt_context =
                    has_or_lost_focus || out_focused || !ui.ctx().wants_keyboard_input();

                if interrupt_context
                    && ctrl_c
                    && !any_term_selection
                    && st.active_terminal_id.is_some()
                {
                    do_interrupt = true;
                } else if (has_or_lost_focus || out_focused) && ctrl_l {
                    st.clear_active_buffer();
                } else if edit.has_focus() && ctrl_u {
                    st.command_input.clear();
                    st.history_idx = None;
                } else if input_enabled
                    && (has_or_lost_focus || out_focused)
                    && enter_pressed
                    && !sending
                {
                    do_send_cmd = Some(st.command_input.clone());
                    edit.request_focus();
                } else if edit.has_focus() {
                    if ui.input(|i| i.key_pressed(Key::ArrowUp)) && !st.history.is_empty() {
                        let next = match st.history_idx {
                            None => st.history.len() - 1,
                            Some(idx) => idx.saturating_sub(1),
                        };
                        st.history_idx = Some(next);
                        st.command_input = st.history[next].clone();
                        crate::ui::workbench::common::set_text_edit_cursor_end(
                            ui.ctx(),
                            edit.id,
                            &st.command_input,
                        );
                    } else if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                        if let Some(idx) = st.history_idx {
                            if idx + 1 < st.history.len() {
                                st.history_idx = Some(idx + 1);
                                st.command_input = st.history[idx + 1].clone();
                                crate::ui::workbench::common::set_text_edit_cursor_end(
                                    ui.ctx(),
                                    edit.id,
                                    &st.command_input,
                                );
                            } else {
                                st.history_idx = None;
                                st.command_input.clear();
                            }
                        }
                    }
                }
            });

                    // Fill remaining terminal height; clicking empty canvas focuses prompt.
                    let consumed_h = (ui.cursor().top() - content_top).max(0.0);
                    let rem_h = (viewport_h - consumed_h - 2.0).max(0.0);
                    if rem_h > 4.0 {
                        let rem_w = (ui.available_width() - 2.0).max(1.0);
                        let (_, blank_resp) = ui.allocate_exact_size(
                            Vec2::new(rem_w, rem_h),
                            egui::Sense::click(),
                        );
                        if blank_resp.clicked() && input_enabled {
                            clicked_blank_canvas = true;
                        }
                    }
                });

            if clicked_blank_canvas && input_enabled {
                ui.ctx().memory_mut(|m| m.request_focus(term_cmd_id));
            }
        });

    if cancel_creating {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        st.pending_create = None;
        st.pending_initial_cmd = None;
        st.create_started_at = None;
    }

    // Execute deferred backend calls
    let st = state
        .workbench_store
        .get_or_default::<InteractiveShellState>(shell_id);
    if do_list && st.pending_list.is_none() {
        st.pending_list = Some(backend.terminal_list(Some(shell_id.to_string())));
    }
    if do_create && st.pending_create.is_none() {
        let prog = (!st.program.trim().is_empty()).then(|| st.program.trim().to_string());
        let wd = (!st.workdir.trim().is_empty()).then(|| st.workdir.trim().to_string());
        st.create_started_at = Some(Instant::now());
        st.pending_create = Some(backend.terminal_create(shell_id, prog, wd, st.cols, st.rows));
    }
    if let Some(tid) = do_load_history {
        if st.pending_history.is_none() {
            st.pending_history = Some(backend.terminal_history(tid));
        }
    }
    if let Some(raw_cmd) = do_send_cmd {
        let cmd = raw_cmd.trim_end_matches([' ', '\t', '\r']).to_string();
        if cmd.trim().is_empty() {
            if let Some(tid) = st.active_terminal_id.clone() {
                st.input_started_at = Some(Instant::now());
                st.pending_input = Some(backend.terminal_input(tid, "\n"));
                st.command_input.clear();
            }
        } else if let Some(tid) = st.active_terminal_id.clone() {
            if st.prefs.echo_local {
                let p = st.prompt.clone();
                st.echo_local_command(&tid, &p, &cmd);
            }
            if st.history.last().map(String::as_str) != Some(cmd.as_str()) {
                st.history.push(cmd.clone());
            }
            st.history_idx = None;
            st.command_input.clear();
            st.input_started_at = Some(Instant::now());
            st.pending_input = Some(backend.terminal_input(tid, format!("{cmd}\n")));
        } else {
            st.error = None;
            st.pending_initial_cmd = Some(cmd.clone());
            if st.history.last().map(String::as_str) != Some(cmd.as_str()) {
                st.history.push(cmd);
            }
            st.history_idx = None;
            st.command_input.clear();
            let prog = (!st.program.trim().is_empty()).then(|| st.program.trim().to_string());
            let wd = (!st.workdir.trim().is_empty()).then(|| st.workdir.trim().to_string());
            if st.pending_create.is_none() {
                st.create_started_at = Some(Instant::now());
                st.pending_create =
                    Some(backend.terminal_create(shell_id, prog, wd, st.cols, st.rows));
            }
        }
    }
    if do_interrupt {
        if let Some(tid) = st.active_terminal_id.clone() {
            st.interrupt_started_at = Some(Instant::now());
            st.pending_interrupt_tid = Some(tid.clone());
            st.pending_interrupt = Some(backend.terminal_interrupt(tid));
        }
    }
    if let Some(tid) = do_close_tid {
        if st.pending_close.is_none() {
            st.pending_close_tid = Some(tid.clone());
            st.pending_close = Some(backend.terminal_close(tid));
        }
    }
    if do_resize {
        if let Some(tid) = st.active_terminal_id.clone() {
            st.pending_resize = Some(backend.terminal_resize(tid, st.cols, st.rows));
        }
    }
    if do_save_prefs {
        if let Ok(json_str) = serde_json::to_string(&st.prefs) {
            st.pending_save_prefs = Some(backend.set_setting(TERMINAL_PREFS_KEY, json_str));
        }
    }

    if st.running {
        if let Some(tid) = st.active_terminal_id.clone() {
            let poll_interval = Duration::from_millis(st.prefs.poll_interval_ms.clamp(100, 5000));
            if st.pending_poll.is_none()
                && st.pending_input.is_none()
                && st.last_poll_at.elapsed() >= poll_interval
            {
                st.last_poll_at = Instant::now();
                st.pending_poll = Some(backend.terminal_poll(tid));
            }
            ui.ctx().request_repaint_after(poll_interval);
        }
    }
}

#[cfg(test)]
pub(crate) fn pending_state_for_test(
    state: &DesktopAppState,
    shell_id: &str,
) -> (Option<String>, Option<String>, bool) {
    state
        .workbench_store
        .get::<InteractiveShellState>(shell_id)
        .map(|s| {
            (
                s.pending_initial_cmd.clone(),
                s.error.clone(),
                s.pending_create.is_some(),
            )
        })
        .unwrap_or((None, None, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendHandle, PublicShellProfile, ShellProfile};
    use crate::ui::theme::ThemeMode;

    #[test]
    fn windows_prompt_strip_and_echo_match_ignore_ascii_case() {
        let prompt = "C:\\Windows\\system32> ";
        let mut st = InteractiveShellState {
            active_terminal_id: Some("win-sess".to_string()),
            prompt: prompt.to_string(),
            ..Default::default()
        };
        st.append_status_line_for("win-sess", "[已启动会话]");
        st.echo_local_command("win-sess", prompt, "whoami");
        assert_eq!(
            st.buffer_for("win-sess").unwrap().clean_text(),
            "[已启动会话]\nC:\\Windows\\system32> whoami\n"
        );

        // cmd.exe renders the path with different casing than the runtime prompt.
        st.apply_poll(TerminalPollResult {
            terminal_id: "win-sess".to_string(),
            output: "\r\nnt service\\mssql$sqlexpress\r\n\r\nC:\\Windows\\System32>".to_string(),
            cursor: 64,
            running: true,
            exit_code: None,
            prompt: prompt.to_string(),
            closed: false,
        });
        let text = st.buffer_for("win-sess").unwrap().clean_text();
        assert_eq!(
            text,
            "[已启动会话]\nC:\\Windows\\system32> whoami\n\nnt service\\mssql$sqlexpress\n\n"
        );
        assert!(!text.ends_with("C:\\Windows\\System32>"));
        assert!(!text.ends_with("C:\\Windows\\system32>"));

        // A trailing prompt that was not stripped (e.g. after switching runtime)
        // still gets the locally echoed command appended on the same line.
        let mut echo = TerminalSessionBuffer::default();
        echo.append_output("hello\r\nC:\\Windows\\System32>");
        let mut st2 = InteractiveShellState {
            active_terminal_id: Some("win-sess-2".to_string()),
            ..Default::default()
        };
        st2.session_buffers.insert("win-sess-2".to_string(), echo);
        st2.echo_local_command("win-sess-2", prompt, "dir");
        assert_eq!(
            st2.buffer_for("win-sess-2").unwrap().clean_text(),
            "hello\nC:\\Windows\\System32> dir\n"
        );

        // cmd.exe with PROMPT=$h emits `\b \b` as an invisible prompt; backspace
        // must erase the overwrite space without crossing line breaks.
        let mut hidden = TerminalSessionBuffer::default();
        hidden.append_output("\u{8} \u{8}HI\r\n\r\n\u{8} \u{8}");
        assert_eq!(hidden.clean_text(), "HI\n\n");
    }

    #[test]
    fn interactive_shell_ansi_strip_equal_len_and_isolated_session_buffers_and_prompt_visible() {
        // 1. Write-time ANSI CSI + OSC stripping, span char-boundary validity, and LayoutJob byte equality.
        let mut buf = TerminalSessionBuffer::default();
        buf.append_output("\x1b[32mok\x1b[0m \x1b[1;31merr\x1b[0m\n");
        buf.append_output("\x1b]0;title\x07hello");

        let clean = buf.clean_text();
        assert_eq!(clean, "ok err\nhello");
        assert!(
            buf.spans()
                .iter()
                .any(|s| { s.color == Some(AnsiColor::Green) && &clean[s.start..s.end] == "ok" }),
            "expected green ANSI span for 'ok', got {:?}",
            buf.spans()
        );
        assert!(
            buf.spans()
                .iter()
                .any(|s| { s.color == Some(AnsiColor::Red) && &clean[s.start..s.end] == "err" }),
            "expected red ANSI span for 'err', got {:?}",
            buf.spans()
        );
        for span in buf.spans() {
            assert!(span.start < span.end, "empty/inverted span {span:?}");
            assert!(span.end <= clean.len(), "span out of bounds {span:?}");
            assert!(
                clean.is_char_boundary(span.start) && clean.is_char_boundary(span.end),
                "span not on UTF-8 char boundary: {span:?}"
            );
        }

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let pal = theme::palette(mode);
            let job = build_ansi_layout_job(
                clean,
                buf.spans(),
                FontId::monospace(metrics::FONT_MD),
                &pal,
                pal.terminal_fg,
                640.0,
            );
            assert_eq!(
                job.text.len(),
                clean.len(),
                "LayoutJob text byte length must equal clean_text length ({mode:?})"
            );
            assert_eq!(job.text, clean);
        }

        // Chunk-split escape sequence + UTF-8 characters.
        let mut split_buf = TerminalSessionBuffer::default();
        split_buf.append_output("中文\x1b[3");
        split_buf.append_output("2m绿字\x1b[0m");
        assert_eq!(split_buf.clean_text(), "中文绿字");
        for span in split_buf.spans() {
            assert!(
                split_buf.clean_text().is_char_boundary(span.start)
                    && split_buf.clean_text().is_char_boundary(span.end)
            );
        }
        let dark_pal = theme::palette(ThemeMode::Dark);
        let split_job = build_ansi_layout_job(
            split_buf.clean_text(),
            split_buf.spans(),
            FontId::monospace(metrics::FONT_MD),
            &dark_pal,
            dark_pal.terminal_fg,
            640.0,
        );
        assert_eq!(split_job.text.len(), split_buf.clean_text().len());

        // > 64KB plain fallback keeps exact byte length with a single plain section.
        let mut large_buf = TerminalSessionBuffer::default();
        let repeated = "\x1b[32m0123456789abcdef\x1b[0m\n".repeat(4500);
        large_buf.append_output(&repeated);
        assert!(large_buf.clean_text().len() > ANSI_LAYOUT_MAX_BYTES);
        let large_job = build_ansi_layout_job(
            large_buf.clean_text(),
            large_buf.spans(),
            FontId::monospace(metrics::FONT_MD),
            &dark_pal,
            dark_pal.terminal_fg,
            640.0,
        );
        assert_eq!(large_job.text.len(), large_buf.clean_text().len());
        assert_eq!(large_job.sections.len(), 1);

        // 2. Multi-session isolation: two session IDs keep strictly isolated buffers.
        let mut st = InteractiveShellState {
            active_terminal_id: Some("sess-a".to_string()),
            ..Default::default()
        };
        st.append_output_for("sess-a", "\x1b[32mONLY_IN_A\x1b[0m\n");
        st.append_output_for("sess-b", "\x1b[31mONLY_IN_B\x1b[0m\n");
        st.apply_poll(TerminalPollResult {
            terminal_id: "sess-b".to_string(),
            output: "POLL_FOR_B\n".to_string(),
            cursor: 2,
            running: true,
            exit_code: None,
            prompt: "b$".to_string(),
            closed: false,
        });

        let a_text = st.buffer_for("sess-a").expect("sess-a buffer").clean_text();
        let b_text = st.buffer_for("sess-b").expect("sess-b buffer").clean_text();
        assert_eq!(a_text, "ONLY_IN_A\n");
        assert_eq!(b_text, "ONLY_IN_B\nPOLL_FOR_B\n");
        assert!(!a_text.contains("ONLY_IN_B"));
        assert!(!a_text.contains("POLL_FOR_B"));
        assert!(!b_text.contains("ONLY_IN_A"));

        st.clear_active_buffer();
        assert!(st.buffer_for("sess-a").expect("sess-a buffer").is_empty());
        assert_eq!(
            st.buffer_for("sess-b").expect("sess-b buffer").clean_text(),
            "ONLY_IN_B\nPOLL_FOR_B\n"
        );

        // 3. Headless render at 920x600 (Dark & Light): bottom term_cmd_input stays completely
        // inside viewport (max.y <= 600.0, zero 32px bottom clipping!).
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let backend = BackendHandle::new_in_memory().expect("in-memory backend");
            let mut state = DesktopAppState::new(backend);
            state.theme = mode;
            let profile = ShellProfile {
                id: "term-vis-shell".to_string(),
                url: "http://127.0.0.1:8080/wsnext_test.jsp".to_string(),
                ..ShellProfile::default()
            };
            state
                .shells
                .push(PublicShellProfile::from_profile(&profile));

            {
                let shell_st = state
                    .workbench_store
                    .get_or_default::<InteractiveShellState>("term-vis-shell");
                shell_st.initialized = true;
                shell_st.active_terminal_id = Some("sess-1".to_string());
                shell_st.cwd = "/var/www/html".to_string();
                shell_st.prompt = "root@box:$".to_string();
                shell_st.running = true;
                shell_st.sessions = vec![
                    TerminalSessionInfo {
                        terminal_id: "sess-1".to_string(),
                        shell_id: "term-vis-shell".to_string(),
                        cwd: "/var/www/html".to_string(),
                        prompt: "root@box:$".to_string(),
                        cols: 100,
                        rows: 28,
                        running: true,
                        initial_output: String::new(),
                        cursor: 0,
                    },
                    TerminalSessionInfo {
                        terminal_id: "sess-2".to_string(),
                        shell_id: "term-vis-shell".to_string(),
                        cwd: "/tmp".to_string(),
                        prompt: "$".to_string(),
                        cols: 100,
                        rows: 28,
                        running: false,
                        initial_output: String::new(),
                        cursor: 0,
                    },
                ];
                for line_idx in 0..60 {
                    shell_st.append_output_for(
                        "sess-1",
                        &format!("\x1b[32mline-{line_idx:02}\x1b[0m output payload\n"),
                    );
                }
            }

            let ctx = egui::Context::default();
            theme::apply_theme(&ctx, mode);
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(920.0, 600.0),
                )),
                ..Default::default()
            };
            for _ in 0..2 {
                let _ = ctx.run(raw.clone(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        render(ui, "term-vis-shell", &mut state);
                    });
                });
            }

            let cmd_rect = state
                .workbench_store
                .get::<InteractiveShellState>("term-vis-shell")
                .and_then(|s| s.last_cmd_input_rect)
                .expect("term_cmd_input rect must be recorded");
            assert!(
                cmd_rect.min.y >= 0.0 && cmd_rect.max.y <= 600.0,
                "term_cmd_input clipped outside 920x600 viewport in {mode:?} mode: {cmd_rect:?}"
            );
            assert!(
                cmd_rect.max.x <= 920.0 && cmd_rect.width() >= 100.0 && cmd_rect.height() >= 14.0,
                "term_cmd_input rect invalid in {mode:?} mode: {cmd_rect:?}"
            );
        }
    }
}
