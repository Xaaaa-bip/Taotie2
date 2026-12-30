//! InteractiveShellTab: slim multi-session terminal header + metadata strip +
//! full-bleed terminal canvas with write-time ANSI parsing and inline prompt
//! (cpui port).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use cpui::{Shortcut, Ui};
use serde::{Deserialize, Serialize};

use crate::backend::{PendingResult, TerminalPollResult, TerminalSessionInfo};
use crate::ui::next::components::{self, BadgeTone};
use crate::ui::next::state::{DesktopAppState, LogLevel, TargetConnState, WorkbenchTab};
use crate::ui::next::theme::{metrics, Palette};
use crate::ui::next::workbench::common::{take_tab_refresh, workbench_toolbar};

const TERMINAL_PREFS_KEY: &str = "terminal.preferences";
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

impl AnsiColor {
    fn to_color(self, palette: &Palette) -> cpui::Color {
        match self {
            AnsiColor::Muted => palette.text_muted,
            AnsiColor::Red => palette.danger,
            AnsiColor::Green => palette.success,
            AnsiColor::Yellow => palette.warning,
            AnsiColor::Blue => palette.accent_text,
            AnsiColor::Magenta => palette.danger.mix(palette.accent_text, 0.5),
            AnsiColor::Cyan => palette.success.mix(palette.accent_text, 0.55),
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

    pub(crate) fn strip_trailing_prompt(&mut self, prompt: &str) {
        let p = prompt.trim_end();
        if p.is_empty() {
            return;
        }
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
            buf.append_output(&format!(" {cmd}\n"));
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

fn render_ansi_lines(
    ui: &mut Ui<'_>,
    palette: &Palette,
    text: &str,
    spans: &[AnsiSpan],
    default_fg: cpui::Color,
    font_size: f32,
) {
    if text.is_empty() {
        return;
    }
    let line_h = (font_size * 1.45).max(16.0);
    let mut line_start = 0usize;
    let lines: Vec<&str> = text.split('\n').collect();
    ui.column().w_fill().gap(0).children(|ui| {
        for (line_idx, line) in lines.iter().enumerate() {
            let line_end = line_start + line.len();
            if line.is_empty() {
                ui.column().h(line_h).w_fill();
            } else {
                let mut start_span = 0usize;
                while start_span < spans.len() && spans[start_span].end <= line_start {
                    start_span += 1;
                }
                ui.row().w_fill().gap(0).items_start().children(|ui| {
                    let mut pos = line_start;
                    let mut idx = start_span;
                    while idx < spans.len() && spans[idx].start < line_end {
                        let sp = &spans[idx];
                        let s = sp.start.max(line_start).max(pos);
                        let e = sp.end.min(line_end);
                        if s > pos {
                            ui.text(&text[pos..s])
                                .mono()
                                .text_size(font_size)
                                .text_color(default_fg);
                        }
                        if e > s {
                            let color = sp.color.map(|c| c.to_color(palette)).unwrap_or(default_fg);
                            ui.text(&text[s..e])
                                .mono()
                                .text_size(font_size)
                                .text_color(color);
                            pos = e;
                        }
                        idx += 1;
                    }
                    if pos < line_end {
                        ui.text(&text[pos..line_end])
                            .mono()
                            .text_size(font_size)
                            .text_color(default_fg);
                    }
                });
            }
            line_start = if line_end < text.len() {
                line_end + 1
            } else {
                text.len()
            };
            let _ = line_idx;
        }
    });
}

pub fn render(ui: &mut Ui<'_>, shell_id: &str, state: &mut DesktopAppState) {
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
    let mut copied_all = false;

    // 1. Slim multi-session terminal header bar.
    workbench_toolbar(ui, &palette, |ui| {
        ui.row()
            .fill()
            .items_center()
            .px(10)
            .gap(6)
            .children(|ui| {
                let st = state
                    .workbench_store
                    .get_or_default::<InteractiveShellState>(shell_id);
                let creating = st.pending_create.is_some();
                let has_active = st.active_terminal_id.is_some();
                let has_output = st.active_has_output();

                let sessions_clone = st.sessions.clone();
                for (idx, sess) in sessions_clone.iter().enumerate() {
                    let is_sel =
                        st.active_terminal_id.as_deref() == Some(sess.terminal_id.as_str());
                    let label = format!("会话 {}", idx + 1);
                    let tab_btn = ui.button(label).small();
                    let tab_btn = if is_sel { tab_btn.primary() } else { tab_btn.ghost() };
                    if tab_btn
                        .tooltip(sess.terminal_id.clone())
                        .clicked()
                    {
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
                    if ui
                        .button("×")
                        .ghost()
                        .small()
                        .w(22.0)
                        .tooltip("关闭该终端会话")
                        .clicked()
                    {
                        do_close_tid = Some(sess.terminal_id.clone());
                    }
                }
                if !sessions_clone.is_empty() {
                    components::status_badge(
                        ui,
                        if st.running { "运行中" } else { "已连接" },
                        BadgeTone::Success,
                    );
                }

                if ui
                    .button(if has_active { "+ 新建" } else { "新建会话" })
                    .outline()
                    .small()
                    .disabled(creating)
                    .clicked()
                {
                    do_create = true;
                }
                if creating {
                    ui.spinner();
                }
                if let Some(code) = st.last_exit_code {
                    components::status_badge(
                        ui,
                        format!("exit {code}"),
                        if code == 0 {
                            BadgeTone::Success
                        } else {
                            BadgeTone::Warning
                        },
                    );
                }

                ui.spacer();

                let settings_resp = ui.button("设置 ▼").outline().small().response();
                ui.popover(&settings_resp).children(|ui| {
                    ui.column().w(310.0).gap(6).children(|ui| {
                        ui.text("终端配置")
                            .text_sm()
                            .font_semibold()
                            .text_color(palette.text_primary);
                        components::hline(ui, &palette);
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text("终端程序")
                                .text_sm()
                                .text_color(palette.text_muted)
                                .w(70.0);
                            ui.text_input(&mut st.program)
                                .small()
                                .w_fill()
                                .placeholder("默认终端");
                        });
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text("工作目录")
                                .text_sm()
                                .text_color(palette.text_muted)
                                .w(70.0);
                            ui.text_input(&mut st.workdir)
                                .small()
                                .w_fill()
                                .placeholder("工作目录");
                        });
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text("字符编码")
                                .text_sm()
                                .text_color(palette.text_muted)
                                .w(70.0);
                            for enc in ["utf-8", "gbk", "gb2312"] {
                                let active = st.prefs.encoding.eq_ignore_ascii_case(enc);
                                let btn = ui.button(enc.to_ascii_uppercase()).small();
                                let btn = if active { btn.primary() } else { btn.ghost() };
                                if btn.clicked() {
                                    st.prefs.encoding = enc.to_string();
                                }
                            }
                        });
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text("列 / 行")
                                .text_sm()
                                .text_color(palette.text_muted)
                                .w(70.0);
                            ui.number_input(&mut st.cols, 40..=240).w(64.0);
                            ui.text("×").text_sm().muted();
                            ui.number_input(&mut st.rows, 12..=80).w(64.0);
                            if ui
                                .button("应用")
                                .outline()
                                .small()
                                .disabled(!has_active)
                                .clicked()
                            {
                                do_resize = true;
                            }
                        });
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text("字号 / 回滚")
                                .text_sm()
                                .text_color(palette.text_muted)
                                .w(70.0);
                            ui.number_input(&mut st.prefs.font_size, 10.0..=24.0)
                                .step(1.0)
                                .w(64.0);
                            ui.number_input(&mut st.prefs.scrollback, 200..=20_000)
                                .step(100)
                                .w(84.0);
                        });
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.text("轮询间隔")
                                .text_sm()
                                .text_color(palette.text_muted)
                                .w(70.0);
                            ui.number_input(&mut st.prefs.poll_interval_ms, 100..=5000)
                                .step(50)
                                .w(96.0);
                            ui.text("ms").text_sm().muted();
                        });
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.checkbox(&mut st.auto_scroll, "自动滚底");
                            ui.checkbox(&mut st.prefs.echo_local, "本地回显");
                        });
                        components::hline(ui, &palette);
                        ui.row().w_fill().items_center().gap(6).children(|ui| {
                            ui.spacer();
                            if ui.button("重置").outline().small().clicked() {
                                st.prefs = TerminalPrefs::default();
                            }
                            if ui.button("保存设置").primary().small().clicked() {
                                st.prefs.font_size = st.prefs.font_size.round().clamp(10.0, 24.0);
                                do_save_prefs = true;
                                ui.close_popover();
                            }
                        });
                    });
                });
                if has_active
                    && ui
                        .button("中断")
                        .outline()
                        .small()
                        .clicked()
                {
                    do_interrupt = true;
                }
                if ui
                    .button("刷新")
                    .outline()
                    .small()
                    .clicked()
                {
                    do_list = true;
                }
                if ui
                    .button("复制")
                    .outline()
                    .small()
                    .disabled(!has_output)
                    .clicked()
                {
                    let text = st
                        .active_buffer()
                        .map(TerminalSessionBuffer::clean_text)
                        .unwrap_or("")
                        .to_string();
                    ui.copy_text(text);
                    copied_all = true;
                }
                if ui
                    .button("清屏")
                    .outline()
                    .small()
                    .disabled(!has_output)
                    .clicked()
                {
                    st.clear_active_buffer();
                }
            });
    });
    if copied_all {
        state.toast_info("终端输出已复制");
    }

    // Ctrl+C / Ctrl+L / Ctrl+U shortcuts.
    if ui.shortcut_pressed(Shortcut::new('c').ctrl()) {
        let has_active = state
            .workbench_store
            .get::<InteractiveShellState>(shell_id)
            .is_some_and(|s| s.active_terminal_id.is_some());
        if has_active {
            do_interrupt = true;
        }
    }
    if ui.shortcut_pressed(Shortcut::new('l').ctrl()) {
        state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id)
            .clear_active_buffer();
    }
    if ui.shortcut_pressed(Shortcut::new('u').ctrl()) {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        st.command_input.clear();
        st.history_idx = None;
    }

    let err_copy = state
        .workbench_store
        .get::<InteractiveShellState>(shell_id)
        .and_then(|s| s.error.clone());
    if let Some(err) = err_copy {
        let mut closed = false;
        ui.row()
            .w_fill()
            .items_center()
            .gap(8)
            .px(12)
            .py(4)
            .children(|ui| {
                ui.text(err.as_str()).text_sm().text_color(palette.danger);
                ui.spacer();
                if ui.button("关闭").outline().small().clicked() {
                    closed = true;
                }
            });
        if closed {
            state
                .workbench_store
                .get_or_default::<InteractiveShellState>(shell_id)
                .error = None;
        }
        components::hline(ui, &palette);
    }

    // 2. Slim 22px terminal metadata strip.
    {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        let has_active = st.active_terminal_id.is_some();
        let creating = st.pending_create.is_some();
        let cwd_txt = if st.cwd.is_empty() { "~" } else { &st.cwd };
        let mut pull_poll = false;
        ui.column()
            .w_fill()
            .h(META_BAR_H)
            .bg(palette.bg_elevated)
            .px(10)
            .children(|ui| {
                ui.row().fill().items_center().gap(8).children(|ui| {
                    ui.text(format!(
                        "{cwd_txt}  ·  {}×{}  ·  {}",
                        st.cols,
                        st.rows,
                        st.prefs.encoding.to_ascii_uppercase()
                    ))
                    .mono()
                    .text_sm()
                    .text_color(palette.text_muted);
                    if st.pending_poll.is_some() || st.pending_input.is_some() || creating {
                        ui.spinner();
                    }
                    ui.spacer();
                    if has_active
                        && ui
                            .button("拉取输出")
                            .outline()
                            .small()
                            .clicked()
                    {
                        pull_poll = true;
                    }
                });
            });
        if pull_poll {
            if let Some(tid) = st.active_terminal_id.clone() {
                st.pending_poll = Some(backend.terminal_poll(tid));
            }
        }
        components::hline(ui, &palette);
    }

    let term_bg = palette.terminal_bg;
    let term_fg = palette.terminal_fg;

    // 3. Full-bleed terminal canvas with inline prompt.
    ui.column()
        .fill()
        .bg(term_bg)
        .px(12)
        .py(8)
        .gap(0)
        .children(|ui| {
            let active_buf_key = state
                .workbench_store
                .get_or_default::<InteractiveShellState>(shell_id)
                .active_buffer_key()
                .to_string();
            let has_active = state
                .workbench_store
                .get::<InteractiveShellState>(shell_id)
                .is_some_and(|s| s.active_terminal_id.is_some());
            let creating = state
                .workbench_store
                .get::<InteractiveShellState>(shell_id)
                .is_some_and(|s| s.pending_create.is_some());
            let sending = state
                .workbench_store
                .get::<InteractiveShellState>(shell_id)
                .is_some_and(|s| s.pending_input.is_some());
            let auto_scroll = state
                .workbench_store
                .get::<InteractiveShellState>(shell_id)
                .is_some_and(|s| s.auto_scroll);
            let input_enabled = !(is_offline && !has_active);

            let mut scroll = ui.scroll().fill().both_axes();
            if auto_scroll {
                scroll = scroll.stick_to_end();
            }
            scroll.children(|ui| {
                ui.column().w_fill().gap(0).children(|ui| {
                    let active_has_output = state
                        .workbench_store
                        .get::<InteractiveShellState>(shell_id)
                        .is_some_and(|s| s.active_has_output());
                    if !has_active && !active_has_output {
                        if creating {
                            ui.row().items_center().gap(6).children(|ui| {
                                ui.spinner();
                                ui.text("正在建立交互终端会话，初始化远端 PTY / 交互进程...")
                                    .mono()
                                    .text_sm()
                                    .text_color(palette.text_muted);
                                if ui.button("取消等待").outline().small().clicked() {
                                    cancel_creating = true;
                                }
                            });
                        } else {
                            let hint = if is_offline {
                                "# 当前目标离线，请先点击顶部「测试」检查连通性后再新建交互终端。"
                            } else {
                                "# 尚未建立交互终端会话 — 点击上方「新建会话」，或直接在终端中输入首条命令按 Enter 自动建连。"
                            };
                            ui.text(hint)
                                .mono()
                                .text_sm()
                                .text_color(palette.text_muted);
                        }
                    }

                    {
                        let term_font_size = state
                            .workbench_store
                            .get_or_default::<InteractiveShellState>(shell_id)
                            .prefs
                            .font_size
                            .round()
                            .clamp(10.0, 24.0);
                        if let Some(st) = state
                            .workbench_store
                            .get::<InteractiveShellState>(shell_id)
                        {
                            if let Some(buf) =
                                st.buffer_for(&active_buf_key).filter(|b| !b.is_empty())
                            {
                                render_ansi_lines(
                                    ui,
                                    &palette,
                                    buf.clean_text(),
                                    buf.spans(),
                                    term_fg,
                                    term_font_size,
                                );
                            }
                        }
                    }

                    ui.column().h(2).w_fill();
                    let st = state
                        .workbench_store
                        .get_or_default::<InteractiveShellState>(shell_id);
                    let term_font_size = st.prefs.font_size.round().clamp(10.0, 24.0);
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
                    let hint = if !input_enabled {
                        " 目标处于离线状态，请先测试连接..."
                    } else if !has_active {
                        " 输入命令按 Enter 自动新建会话并发送..."
                    } else {
                        ""
                    };
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        ui.text(prompt_str.as_str())
                            .mono()
                            .text_size(term_font_size)
                            .text_color(prompt_col);
                        let resp = ui
                            .text_input(&mut st.command_input)
                            .mono()
                            .small()
                            .unframed()
                            .w_fill()
                            .disabled(!input_enabled)
                            .placeholder(hint)
                            .tooltip("Enter 发送，↑/↓ 切换历史，Ctrl+C 中断，Ctrl+L 清屏，Ctrl+U 清行")
                            .response();
                        if st.auto_focus_cmd && input_enabled && !resp.focused() {
                            ui.focus(&resp);
                            st.auto_focus_cmd = false;
                        }
                        if resp.submitted() && input_enabled && !sending {
                            do_send_cmd = Some(st.command_input.clone());
                        } else if resp.focused() {
                            if ui.key_pressed(cpui::Key::Up) && !st.history.is_empty() {
                                let next = match st.history_idx {
                                    None => st.history.len() - 1,
                                    Some(idx) => idx.saturating_sub(1),
                                };
                                st.history_idx = Some(next);
                                st.command_input = st.history[next].clone();
                            } else if ui.key_pressed(cpui::Key::Down) {
                                if let Some(idx) = st.history_idx {
                                    if idx + 1 < st.history.len() {
                                        st.history_idx = Some(idx + 1);
                                        st.command_input = st.history[idx + 1].clone();
                                    } else {
                                        st.history_idx = None;
                                        st.command_input.clear();
                                    }
                                }
                            }
                        }
                    });
                });
            });
        });

    if cancel_creating {
        let st = state
            .workbench_store
            .get_or_default::<InteractiveShellState>(shell_id);
        st.pending_create = None;
        st.pending_initial_cmd = None;
        st.create_started_at = None;
    }

    // Execute deferred backend calls.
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
            ui.request_repaint_after(poll_interval);
        }
    }
}

#[cfg(test)]
#[allow(dead_code)]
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

        let mut hidden = TerminalSessionBuffer::default();
        hidden.append_output("\u{8} \u{8}HI\r\n\r\n\u{8} \u{8}");
        assert_eq!(hidden.clean_text(), "HI\n\n");
    }

    #[test]
    fn interactive_shell_ansi_strip_and_isolated_session_buffers() {
        let mut buf = TerminalSessionBuffer::default();
        buf.append_output("\x1b[32mok\x1b[0m \x1b[1;31merr\x1b[0m\n");
        buf.append_output("\x1b]0;title\x07hello");

        let clean = buf.clean_text();
        assert_eq!(clean, "ok err\nhello");
        assert!(buf
            .spans()
            .iter()
            .any(|s| s.color == Some(AnsiColor::Green) && &clean[s.start..s.end] == "ok"));
        assert!(buf
            .spans()
            .iter()
            .any(|s| s.color == Some(AnsiColor::Red) && &clean[s.start..s.end] == "err"));
        for span in buf.spans() {
            assert!(span.start < span.end, "empty/inverted span {span:?}");
            assert!(span.end <= clean.len(), "span out of bounds {span:?}");
            assert!(
                clean.is_char_boundary(span.start) && clean.is_char_boundary(span.end),
                "span not on UTF-8 char boundary: {span:?}"
            );
        }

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
    }
}
