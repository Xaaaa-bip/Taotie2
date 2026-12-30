//! Syntax-highlighted code editor widget drawn with cpui's canvas + IME APIs.
//!
//! The editor keeps caret/selection/undo state per `id_salt` in cpui local state and renders
//! colored tokens with a line-number gutter. Editing keys, clipboard paste and IME composition
//! are handled through [`cpui::Canvas::ime`].

use std::ops::Range;

use cpui::{Font, FontSystem, Key, Rect, Ui};

use crate::ui::next::code_highlight::{
    color_for, highlight_spans, CodeLang, HighlightSpan, TokenKind,
};
use crate::ui::next::theme::{metrics, Palette};

const FONT_SIZE: f32 = metrics::FONT_SM;
const PAD_X: f32 = 6.0;
const PAD_Y: f32 = 5.0;
const MIN_INNER: f32 = 60.0;

#[derive(Default)]
struct EditorState {
    caret: usize,
    anchor: Option<usize>,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    viewport_w: f32,
    viewport_h: f32,
    scroll_to_caret: bool,
}

impl EditorState {
    fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor?;
        if anchor == self.caret {
            None
        } else if anchor < self.caret {
            Some(anchor..self.caret)
        } else {
            Some(self.caret..anchor)
        }
    }

    fn normalize(&mut self, text: &str) {
        self.caret = clamp_boundary(text, self.caret);
        if let Some(anchor) = self.anchor {
            let anchor = clamp_boundary(text, anchor);
            self.anchor = (anchor != self.caret).then_some(anchor);
        }
    }

    fn snapshot(&mut self, text: &str) {
        if self.undo.len() >= 60 {
            self.undo.remove(0);
        }
        self.undo.push((text.to_string(), self.caret));
        self.redo.clear();
    }
}

#[derive(Clone, Copy)]
struct Row {
    line_idx: usize,
    start: usize,
    end: usize,
}

fn clamp_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn prev_boundary(text: &str, at: usize) -> usize {
    let at = clamp_boundary(text, at);
    text[..at]
        .char_indices()
        .next_back()
        .map(|(i, _)| i)
        .unwrap_or(0)
}

fn next_boundary(text: &str, at: usize) -> usize {
    let at = clamp_boundary(text, at);
    text[at..]
        .chars()
        .next()
        .map(|c| at + c.len_utf8())
        .unwrap_or(text.len())
}

fn prev_word_boundary(text: &str, at: usize) -> usize {
    let mut at = clamp_boundary(text, at);
    while at > 0 {
        let prev = prev_boundary(text, at);
        let ch = text[prev..at].chars().next().unwrap_or(' ');
        if ch.is_alphanumeric() || ch == '_' {
            break;
        }
        at = prev;
    }
    while at > 0 {
        let prev = prev_boundary(text, at);
        let ch = text[prev..at].chars().next().unwrap_or(' ');
        if !(ch.is_alphanumeric() || ch == '_') {
            break;
        }
        at = prev;
    }
    at
}

fn next_word_boundary(text: &str, at: usize) -> usize {
    let mut at = clamp_boundary(text, at);
    while at < text.len() {
        let next = next_boundary(text, at);
        let ch = text[at..next].chars().next().unwrap_or(' ');
        if ch.is_alphanumeric() || ch == '_' {
            break;
        }
        at = next;
    }
    while at < text.len() {
        let next = next_boundary(text, at);
        let ch = text[at..next].chars().next().unwrap_or(' ');
        if !(ch.is_alphanumeric() || ch == '_') {
            break;
        }
        at = next;
    }
    at
}

fn line_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    while start <= text.len() {
        let end = text[start..]
            .find('\n')
            .map_or(text.len(), |offset| start + offset);
        out.push((start, end));
        if end >= text.len() {
            break;
        }
        start = end + 1;
    }
    out
}

fn build_rows(
    text: &str,
    font: Font,
    wrap_width: f32,
    wrap: bool,
    fs: &FontSystem,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for (line_idx, (start, end)) in line_spans(text).into_iter().enumerate() {
        if !wrap
            || end <= start
            || fs.measure(font, &text[start..end]) <= wrap_width
        {
            rows.push(Row {
                line_idx,
                start,
                end,
            });
            continue;
        }
        let mut row_start = start;
        while row_start < end {
            let mut best_end = row_start;
            let mut last_break: Option<usize> = None;
            let mut advanced = false;
            for (off, ch) in text[row_start..end].char_indices() {
                let cand = row_start + off + ch.len_utf8();
                if ch.is_whitespace() {
                    last_break = Some(cand);
                }
                let width = measure_with_tabs(fs, font, &text[row_start..cand]);
                if width > wrap_width && cand > row_start {
                    let break_end = last_break
                        .filter(|&b| b > row_start && b < cand)
                        .unwrap_or(cand);
                    best_end = break_end;
                    advanced = true;
                    break;
                }
                best_end = cand;
                advanced = true;
            }
            if !advanced || best_end <= row_start {
                break;
            }
            rows.push(Row {
                line_idx,
                start: row_start,
                end: best_end,
            });
            row_start = best_end;
        }
        if row_start <= end {
            rows.push(Row {
                line_idx,
                start: row_start,
                end,
            });
        }
    }
    if rows.is_empty() {
        rows.push(Row {
            line_idx: 0,
            start: 0,
            end: 0,
        });
    }
    rows
}

fn space_width(fs: &FontSystem, font: Font) -> f32 {
    fs.measure(font, " ")
}

fn measure_with_tabs(fs: &FontSystem, font: Font, s: &str) -> f32 {
    if !s.contains('\t') {
        return fs.measure(font, s);
    }
    let space = space_width(fs, font) * 4.0;
    let mut width = 0.0;
    for (idx, part) in s.split('\t').enumerate() {
        if idx > 0 {
            width += space;
        }
        if !part.is_empty() {
            width += fs.measure(font, part);
        }
    }
    width
}

fn locate_caret(
    rows: &[Row],
    text: &str,
    caret: usize,
    font: Font,
    fs: &FontSystem,
) -> (usize, f32) {
    let caret = clamp_boundary(text, caret);
    let mut found = rows.len().saturating_sub(1);
    for (i, row) in rows.iter().enumerate() {
        if caret >= row.start && caret <= row.end {
            found = i;
            if caret < row.end || i + 1 == rows.len() {
                break;
            }
        }
    }
    let row = rows[found];
    let rel = caret.clamp(row.start, row.end);
    let x = measure_with_tabs(fs, font, &text[row.start..rel]);
    (found, x)
}

fn byte_at_x(
    row: Row,
    text: &str,
    lx: f32,
    font: Font,
    fs: &FontSystem,
) -> usize {
    if lx <= 0.0 || row.start >= row.end {
        return row.start;
    }
    let mut prev_x = 0.0f32;
    for (off, ch) in text[row.start..row.end].char_indices() {
        let at = row.start + off;
        let next_at = at + ch.len_utf8();
        let w = if ch == '\t' {
            space_width(fs, font) * 4.0
        } else {
            fs.measure(font, &text[at..next_at])
        };
        let next_x = prev_x + w;
        if next_x >= lx {
            return if lx - prev_x <= next_x - lx {
                at
            } else {
                next_at
            };
        }
        prev_x = next_x;
    }
    row.end
}

fn draw_with_tabs(
    p: &mut cpui::Painter<'_>,
    font: Font,
    x: f32,
    y: f32,
    s: &str,
    color: cpui::Color,
    space4: f32,
) -> f32 {
    let mut cx = x;
    for (idx, part) in s.split('\t').enumerate() {
        if idx > 0 {
            cx += space4;
        }
        if !part.is_empty() {
            p.text(font, (cx, y), part, color);
            cx += p.measure(font, part);
        }
    }
    cx
}

fn replace_range(
    st: &mut EditorState,
    text: &mut String,
    range: Range<usize>,
    insert: &str,
) {
    st.snapshot(text);
    text.replace_range(range.clone(), insert);
    st.caret = range.start + insert.len();
    st.anchor = None;
}

fn delete_selection_or(
    st: &mut EditorState,
    text: &mut String,
    fallback: Range<usize>,
) -> bool {
    let range = st.selection().unwrap_or(fallback);
    if range.start == range.end {
        return false;
    }
    replace_range(st, text, range, "");
    true
}

fn undo(st: &mut EditorState, text: &mut String) -> bool {
    if let Some((prev, caret)) = st.undo.pop() {
        st.redo.push((std::mem::take(text), st.caret));
        *text = prev;
        st.caret = clamp_boundary(text, caret);
        st.anchor = None;
        return true;
    }
    false
}

fn redo(st: &mut EditorState, text: &mut String) -> bool {
    if let Some((next, caret)) = st.redo.pop() {
        st.undo.push((std::mem::take(text), st.caret));
        *text = next;
        st.caret = clamp_boundary(text, caret);
        st.anchor = None;
        return true;
    }
    false
}

/// Render a syntax-highlighted code editor inside the current container.
///
/// The caller owns the outer background/border; this widget fills the remaining area.
#[allow(clippy::too_many_arguments)]
pub fn render(
    ui: &mut Ui<'_>,
    palette: &Palette,
    id_salt: &str,
    text: &mut String,
    lang: CodeLang,
    editable: bool,
    wrap: bool,
    show_line_numbers: bool,
    placeholder: &str,
) -> bool {
    ui.key(("code_editor", id_salt), |ui| {
        let mut st = ui.local_mut("state", EditorState::default, std::mem::take);
        let mut changed = false;
        let result = (|| {
            st.normalize(text);
            let font = Font::mono(FONT_SIZE);
            let fs_owned = ui.font_system().clone();
            let fs = &fs_owned;
            let m = fs.metrics(font);
            let glyph_h = (m.ascent + m.descent).ceil().max(10.0);
            let line_h = ((FONT_SIZE * 1.5).max(glyph_h)).round();
            let cell_w = fs.measure(font, "0").max(5.0);
            let space4 = space_width(fs, font) * 4.0;
            let logical = line_spans(text);
            let line_count = logical.len().max(1);
            let digits = line_count.to_string().len().max(2);
            let gutter_w = if show_line_numbers {
                digits as f32 * cell_w + 14.0
            } else {
                0.0
            };
            let line_offsets = if show_line_numbers {
                let mut s = String::with_capacity(line_count * (digits + 1));
                for n in 1..=line_count {
                    if n > 1 {
                        s.push('\n');
                    }
                    s.push_str(&format!("{n:>digits$}"));
                }
                s
            } else {
                String::new()
            };
            let fallback_w = ui.available_width();
            let viewport_w = if st.viewport_w > 1.0 {
                st.viewport_w
            } else if fallback_w.is_finite() && fallback_w > 1.0 {
                fallback_w
            } else {
                420.0
            };
            let wrap_width = (viewport_w - gutter_w - PAD_X * 2.0).max(MIN_INNER);
            let rows = build_rows(text, font, wrap_width, wrap, fs);
            let max_text_w = logical
                .iter()
                .map(|&(s, e)| measure_with_tabs(fs, font, &text[s..e]))
                .fold(0.0f32, f32::max);
            let content_w = if wrap {
                viewport_w.max(gutter_w + PAD_X * 2.0 + MIN_INNER)
            } else {
                (gutter_w + PAD_X * 2.0 + max_text_w).max(viewport_w).max(120.0)
            };
            let content_h = rows.len() as f32 * line_h + PAD_Y * 2.0;
            let canvas_h = content_h
                .max(st.viewport_h)
                .max(MIN_INNER + PAD_Y * 2.0);
            let caret = clamp_boundary(text, st.caret);
            let selection = st.selection();
            let focused_hint = st.anchor.is_some();
            let _ = focused_hint;
            let spans = highlight_spans(text, lang);

            let (canvas_resp, scroll_resp) = ui
                .scroll()
                .fill()
                .both_axes()
                .children_with_response(|ui| {
                    let text_view: &str = text;
                    let rows_view = &rows;
                    let spans_view = &spans;
                    let offsets_view = &line_offsets;
                    ui.canvas(content_w, canvas_h)
                        .ime()
                        .aria_label("代码编辑器")
                        .paint(move |p| {
                            let (_, ch) = p.size();
                            if show_line_numbers && gutter_w > 0.0 {
                                let g = Rect::new(0.0, 0.0, gutter_w, ch);
                                p.rect(g, palette.bg_surface);
                                p.line(
                                    (gutter_w - 0.5, 0.0),
                                    (gutter_w - 0.5, ch),
                                    1.0,
                                    palette.divider,
                                );
                            }
                            let focused = p.response().focused();
                            let mut sp = 0usize;
                            let mut prev_line_idx = usize::MAX;
                            for (row_i, row) in rows_view.iter().enumerate() {
                                let row_top = PAD_Y + row_i as f32 * line_h;
                                if show_line_numbers && row.line_idx != prev_line_idx {
                                    prev_line_idx = row.line_idx;
                                    let num = offsets_view
                                        .split('\n')
                                        .nth(row.line_idx)
                                        .unwrap_or("");
                                    let nw = p.measure(font, num);
                                    p.text(
                                        font,
                                        (gutter_w - 8.0 - nw, row_top),
                                        num,
                                        palette.text_muted,
                                    );
                                }
                                // Selection background.
                                if let Some(sel) = &selection {
                                    let lo = sel.start.max(row.start);
                                    let hi = sel.end.min(row.end);
                                    let tail = sel.end > row.end
                                        && row.end < text_view.len()
                                        && text_view[row.end..].starts_with('\n');
                                    if lo < hi || tail {
                                        let x0 = gutter_w
                                            + PAD_X
                                            + measure_with_tabs(
                                                fs,
                                                font,
                                                &text_view[row.start..lo],
                                            );
                                        let x1 = if lo < hi {
                                            gutter_w
                                                + PAD_X
                                                + measure_with_tabs(
                                                    fs,
                                                    font,
                                                    &text_view[row.start..hi],
                                                )
                                        } else {
                                            x0
                                        };
                                        let w = (x1 - x0).max(if tail { 6.0 } else { 0.0 });
                                        if w > 0.0 {
                                            p.rect(
                                                Rect::new(x0, row_top, w, line_h),
                                                palette.bg_selected,
                                            );
                                        }
                                    }
                                }
                                // Colored text segments.
                                let mut cursor = row.start;
                                let mut x = gutter_w + PAD_X;
                                while cursor < row.end {
                                    while sp < spans_view.len()
                                        && spans_view[sp].range.end <= cursor
                                    {
                                        sp += 1;
                                    }
                                    let (seg_end, color) = if sp < spans_view.len()
                                        && spans_view[sp].range.start <= cursor
                                    {
                                        (
                                            spans_view[sp].range.end.min(row.end),
                                            color_for(spans_view[sp].kind, palette),
                                        )
                                    } else if sp < spans_view.len()
                                        && spans_view[sp].range.start < row.end
                                    {
                                        (spans_view[sp].range.start, palette.code_fg)
                                    } else {
                                        (row.end, palette.code_fg)
                                    };
                                    let seg_end = seg_end.max(next_boundary(text_view, cursor));
                                    let seg_end = seg_end.min(row.end);
                                    if seg_end > cursor {
                                        let seg = &text_view[cursor..seg_end];
                                        x = draw_with_tabs(
                                            p, font, x, row_top, seg, color, space4,
                                        );
                                        cursor = seg_end;
                                    } else {
                                        break;
                                    }
                                }
                            }
                            if text_view.is_empty()
                                && !placeholder.is_empty()
                                && !focused
                            {
                                draw_with_tabs(
                                    p,
                                    font,
                                    gutter_w + PAD_X,
                                    PAD_Y,
                                    placeholder,
                                    palette.text_muted,
                                    space4,
                                );
                            }
                            if focused {
                                let (row_i, x_rel) =
                                    locate_caret(rows_view, text_view, caret, font, fs);
                                let row = rows_view[row_i];
                                let cx = gutter_w + PAD_X + x_rel;
                                let cy = PAD_Y + row_i as f32 * line_h;
                                p.rect(
                                    Rect::new(cx, cy + 1.0, 1.5, line_h - 2.0),
                                    palette.accent,
                                );
                                p.ime_caret(Rect::new(cx, cy, 1.5, line_h));
                                let preedit = p.ime().map(|ime| ime.preedit().to_string());
                                if let Some(preedit) = preedit {
                                    if !preedit.is_empty() {
                                        let px = draw_with_tabs(
                                            p,
                                            font,
                                            cx,
                                            cy,
                                            &preedit,
                                            palette.text_primary,
                                            space4,
                                        );
                                        p.line(
                                            (cx, cy + line_h - 2.0),
                                            (px, cy + line_h - 2.0),
                                            1.0,
                                            palette.accent,
                                        );
                                    }
                                }
                                let _ = row;
                            }
                        })
                });

            let view_rect = scroll_resp.rect();
            if view_rect.w > 1.0 {
                st.viewport_w = view_rect.w;
            }
            if view_rect.h > 1.0 {
                st.viewport_h = view_rect.h;
            }

            // Pointer: click to place the caret (Shift extends the selection).
            if canvas_resp.clicked() {
                if let Some((px, py)) = ui.pointer() {
                    let rect = canvas_resp.rect();
                    let lx = px - rect.x - gutter_w - PAD_X;
                    let ly = py - rect.y - PAD_Y;
                    if !rows.is_empty() {
                        let row_i = ((ly / line_h).floor() as isize)
                            .clamp(0, rows.len() as isize - 1) as usize;
                        let old_caret = st.caret;
                        let byte = byte_at_x(rows[row_i], text, lx, font, &fs);
                        if ui.input().shift {
                            if st.anchor.is_none() {
                                st.anchor = Some(old_caret);
                            }
                        } else {
                            st.anchor = None;
                        }
                        st.caret = byte;
                        st.scroll_to_caret = true;
                    }
                }
            }

            // Keyboard and text input.
            if canvas_resp.focused() {
                let shift = ui.input().shift;
                let select_range = st.selection();
                let k_select_all = ui.key_pressed_on(&canvas_resp, Key::SelectAll);
                let k_copy = ui.key_pressed_on(&canvas_resp, Key::Copy);
                let k_cut = ui.key_pressed_on(&canvas_resp, Key::Cut);
                let k_undo = ui.key_pressed_on(&canvas_resp, Key::Undo);
                let k_redo = ui.key_pressed_on(&canvas_resp, Key::Redo);
                let k_backspace = ui.key_pressed_on(&canvas_resp, Key::Backspace);
                let k_delete = ui.key_pressed_on(&canvas_resp, Key::Delete);
                let k_enter = ui.key_pressed_on(&canvas_resp, Key::Enter);
                let k_left = ui.key_pressed_on(&canvas_resp, Key::Left);
                let k_right = ui.key_pressed_on(&canvas_resp, Key::Right);
                let k_word_left = ui.key_pressed_on(&canvas_resp, Key::WordLeft);
                let k_word_right = ui.key_pressed_on(&canvas_resp, Key::WordRight);
                let k_up = ui.key_pressed_on(&canvas_resp, Key::Up);
                let k_down = ui.key_pressed_on(&canvas_resp, Key::Down);
                let k_home = ui.key_pressed_on(&canvas_resp, Key::Home);
                let k_end = ui.key_pressed_on(&canvas_resp, Key::End);
                let mut moved = false;
                let mut edited = false;

                if k_select_all {
                    st.anchor = Some(0);
                    st.caret = text.len();
                    moved = true;
                }
                if k_copy || k_cut {
                    if let Some(sel) = select_range.clone() {
                        ui.copy_text(&text[sel.clone()]);
                        if editable && k_cut {
                            replace_range(&mut st, text, sel, "");
                            edited = true;
                        }
                    }
                }
                if editable && k_undo && undo(&mut st, text) {
                    edited = true;
                    moved = true;
                }
                if editable && k_redo && redo(&mut st, text) {
                    edited = true;
                    moved = true;
                }
                if k_backspace {
                    if editable {
                        if st.selection().is_some() {
                            edited = delete_selection_or(&mut st, text, 0..0);
                        } else {
                            let caret = st.caret;
                            let prev = prev_boundary(text, caret);
                            if prev < caret {
                                replace_range(&mut st, text, prev..caret, "");
                                edited = true;
                            }
                        }
                    }
                    moved = true;
                }
                if k_delete {
                    if editable {
                        if st.selection().is_some() {
                            edited = delete_selection_or(&mut st, text, 0..0);
                        } else {
                            let caret = st.caret;
                            let next = next_boundary(text, caret);
                            if next > caret {
                                replace_range(&mut st, text, caret..next, "");
                                edited = true;
                            }
                        }
                    }
                    moved = true;
                }
                if k_enter && editable {
                    let range = st.selection().unwrap_or(st.caret..st.caret);
                    replace_range(&mut st, text, range, "\n");
                    edited = true;
                    moved = true;
                }
                if k_left || k_right {
                    if let Some(sel) = st.selection() {
                        let target = if k_left { sel.start } else { sel.end };
                        st.caret = target;
                        if !shift {
                            st.anchor = None;
                        }
                    } else if k_left {
                        let prev = prev_boundary(text, st.caret);
                        if shift {
                            if st.anchor.is_none() {
                                st.anchor = Some(st.caret);
                            }
                        } else {
                            st.anchor = None;
                        }
                        st.caret = prev;
                    } else {
                        let next = next_boundary(text, st.caret);
                        if shift {
                            if st.anchor.is_none() {
                                st.anchor = Some(st.caret);
                            }
                        } else {
                            st.anchor = None;
                        }
                        st.caret = next;
                    }
                    moved = true;
                }
                if k_word_left || k_word_right {
                    let target = if k_word_left {
                        prev_word_boundary(text, st.caret)
                    } else {
                        next_word_boundary(text, st.caret)
                    };
                    if shift {
                        if st.anchor.is_none() {
                            st.anchor = Some(st.caret);
                        }
                    } else {
                        st.anchor = None;
                    }
                    st.caret = target;
                    moved = true;
                }
                if k_up || k_down {
                    if !rows.is_empty() {
                        let (row_i, x_rel) = locate_caret(&rows, text, st.caret, font, fs);
                        let target = if k_up {
                            row_i.checked_sub(1)
                        } else if row_i + 1 < rows.len() {
                            Some(row_i + 1)
                        } else {
                            None
                        };
                        if let Some(target) = target {
                            let byte = byte_at_x(rows[target], text, x_rel, font, fs);
                            if shift {
                                if st.anchor.is_none() {
                                    st.anchor = Some(st.caret);
                                }
                            } else {
                                st.anchor = None;
                            }
                            st.caret = byte;
                            moved = true;
                        }
                    }
                }
                if k_home || k_end {
                    if !rows.is_empty() {
                        let (row_i, _) = locate_caret(&rows, text, st.caret, font, fs);
                        let target = if k_home {
                            rows[row_i].start
                        } else {
                            rows[row_i].end
                        };
                        if shift {
                            if st.anchor.is_none() {
                                st.anchor = Some(st.caret);
                            }
                        } else {
                            st.anchor = None;
                        }
                        st.caret = target;
                        moved = true;
                    }
                }
                let typed = ui
                    .ime_on(&canvas_resp)
                    .map(|ime| ime.text().to_string())
                    .unwrap_or_default();
                if editable && !typed.is_empty() {
                    let range = st.selection().unwrap_or(st.caret..st.caret);
                    replace_range(&mut st, text, range, &typed);
                    edited = true;
                    moved = true;
                }
                if edited {
                    changed = true;
                }
                if moved {
                    st.scroll_to_caret = true;
                    ui.request_repaint();
                }
            }

            // Keep the caret in view.
            if st.scroll_to_caret && !rows.is_empty() {
                let (row_i, x_rel) = locate_caret(&rows, text, st.caret, font, fs);
                let caret_y = PAD_Y + row_i as f32 * line_h;
                let caret_x = gutter_w + PAD_X + x_rel;
                if let Some(m) = ui.scroll_metrics(&scroll_resp) {
                    let mut offset = m.offset;
                    if caret_y < offset + 2.0 {
                        offset = caret_y - 2.0;
                    } else if caret_y + line_h > offset + m.viewport - 2.0 {
                        offset = caret_y + line_h - m.viewport + 2.0;
                    }
                    if (offset - m.offset).abs() > 0.5 {
                        ui.set_scroll_offset(&scroll_resp, offset.max(0.0));
                    }
                }
                if let Some(mx) = ui.scroll_metrics_x(&scroll_resp) {
                    let mut offset = mx.offset;
                    if caret_x < offset + 4.0 {
                        offset = caret_x - 4.0;
                    } else if caret_x > offset + mx.viewport - 10.0 {
                        offset = caret_x - mx.viewport + 10.0;
                    }
                    if (offset - mx.offset).abs() > 0.5 {
                        ui.set_scroll_offset_x(&scroll_resp, offset.max(0.0));
                    }
                }
                st.scroll_to_caret = false;
            }

            if canvas_resp.hovered() {
                ui.set_cursor(cpui::CursorIcon::Text);
            }
            changed
        })();
        ui.local_mut("state", EditorState::default, |saved| *saved = st);
        result
    })
}

/// Convenience: token kind color accessor used by the editor's tests/other UI.
pub fn token_color(kind: TokenKind, palette: &Palette) -> cpui::Color {
    color_for(kind, palette)
}

/// Returns whether the span list covers any tokens for the language.
pub fn has_tokens(spans: &[HighlightSpan]) -> bool {
    !spans.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_spans_include_trailing_empty_line() {
        assert_eq!(line_spans(""), vec![(0, 0)]);
        assert_eq!(line_spans("a\nb\n"), vec![(0, 1), (2, 3), (4, 4)]);
    }

    #[test]
    fn boundary_helpers_handle_utf8() {
        let text = "a中b";
        assert_eq!(next_boundary(text, 0), 1);
        assert_eq!(next_boundary(text, 1), 4);
        assert_eq!(prev_boundary(text, 4), 1);
        assert_eq!(prev_boundary(text, 1), 0);
    }

    #[test]
    fn editor_accepts_click_typing_and_editing_keys() {
        use cpui::{App, Appearance, Context, Offscreen, Theme};
        use crate::ui::next::theme::{cpui_theme, palette, ThemeMode};

        struct Harness {
            text: String,
        }
        impl App for Harness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let p = palette(ThemeMode::Light);
                ui.set_theme(cpui_theme(&p));
                ui.set_appearance(Appearance::Light);
                ui.column().fill().p(10).children(|ui| {
                    ui.column().w(420.0).h(150.0).children(|ui| {
                        render(
                            ui,
                            &p,
                            "test_editor",
                            &mut self.text,
                            CodeLang::Json,
                            true,
                            true,
                            true,
                            "",
                        );
                    });
                });
            }
        }

        let mut off = Offscreen::new(500.0, 300.0, 1.0).expect("offscreen");
        let mut ctx = Context::new(Theme::light());
        let mut app = Harness {
            text: String::new(),
        };
        for _ in 0..3 {
            ctx.frame(&mut off, &mut app);
        }
        // Click inside the editing area (gutter is ~28px wide, left padding 6px).
        ctx.input.pointer = Some((70.0, 30.0));
        ctx.input.pressed = true;
        ctx.frame(&mut off, &mut app);
        ctx.input.pressed = false;
        ctx.input.released = true;
        ctx.frame(&mut off, &mut app);
        ctx.input.released = false;

        ctx.input.text.push_str("hello world");
        ctx.frame(&mut off, &mut app);
        ctx.input.text.clear();
        ctx.frame(&mut off, &mut app);
        assert_eq!(app.text, "hello world");

        // Backspace removes the last character.
        ctx.input.push_key(Key::Backspace);
        ctx.frame(&mut off, &mut app);
        assert_eq!(app.text, "hello worl");

        // Undo restores it; redo removes it again.
        ctx.input.push_key(Key::Undo);
        ctx.frame(&mut off, &mut app);
        assert_eq!(app.text, "hello world");
        ctx.input.push_key(Key::Redo);
        ctx.frame(&mut off, &mut app);
        assert_eq!(app.text, "hello worl");

        // Enter inserts a newline at the end.
        ctx.input.push_key(Key::Enter);
        ctx.frame(&mut off, &mut app);
        assert_eq!(app.text, "hello worl\n");
    }
}
