//! Lightweight syntax highlighting for the cpui code editor.
//!
//! Produces byte-range tokens for JSON, YAML, C-style languages (Java / C# / JS / PHP / JSP)
//! and SQL. Rendering lives in [`super::code_editor`].

use std::ops::Range;

use cpui::Color;

use crate::ui::next::theme::Palette;

/// Maximum byte length eligible for token-level syntax highlighting.
pub const SYNTAX_HIGHLIGHT_MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CodeLang {
    #[default]
    Auto,
    Yaml,
    Json,
    CStyle,
    Sql,
    Plain,
}

impl CodeLang {
    /// Detect a language from a file name / template hint.
    pub fn detect(hint: &str) -> Self {
        let lower = hint.trim().to_ascii_lowercase();
        if lower.ends_with(".yaml") || lower.ends_with(".yml") || lower.ends_with(".profile") {
            Self::Yaml
        } else if lower.ends_with(".json") {
            Self::Json
        } else if lower.ends_with(".sql") {
            Self::Sql
        } else if lower.ends_with(".jsp")
            || lower.ends_with(".jspx")
            || lower.ends_with(".java")
            || lower.ends_with(".php")
            || lower.ends_with(".cs")
            || lower.ends_with(".ashx")
            || lower.ends_with(".aspx")
            || lower.ends_with(".cshtml")
            || lower.ends_with(".asmx")
            || lower.ends_with(".soap")
            || lower.ends_with(".asp")
            || lower.ends_with(".js")
            || lower.ends_with(".mjs")
            || lower.ends_with(".cjs")
            || lower.ends_with(".ts")
            || lower.ends_with(".html")
            || lower.ends_with(".htm")
            || lower.ends_with(".xml")
            || lower.ends_with(".template")
            || lower.ends_with(".tpl")
        {
            Self::CStyle
        } else if lower.ends_with(".txt") || lower.ends_with(".log") || lower.ends_with(".bin") {
            Self::Plain
        } else {
            Self::Auto
        }
    }

    /// Map a UI language identifier (`java`, `javascript`, `csharp`, `json`, `text`, ...) to a
    /// syntax language.
    pub fn from_ui_language(language: &str) -> Self {
        match language.trim().to_ascii_lowercase().as_str() {
            "java" | "javascript" | "csharp" | "c#" | "cs" | "php" | "python" | "py" => {
                Self::CStyle
            }
            "json" => Self::Json,
            "yaml" | "yml" => Self::Yaml,
            "sql" => Self::Sql,
            "text" | "plain" | "txt" => Self::Plain,
            _ => Self::Auto,
        }
    }

    /// Resolve [`CodeLang::Auto`] from the text content.
    pub fn resolve(self, text: &str) -> Self {
        if self != Self::Auto {
            return self;
        }
        let trimmed = text.trim_start();
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            return Self::Json;
        }
        if looks_like_yaml(text) {
            return Self::Yaml;
        }
        if text.contains(';')
            || text.contains("=>")
            || text.contains("function ")
            || text.contains("class ")
            || text.contains("<%")
            || text.contains("<?")
        {
            return Self::CStyle;
        }
        Self::Plain
    }
}

fn looks_like_yaml(text: &str) -> bool {
    let mut yaml_lines = 0usize;
    for line in text.lines().take(80) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" {
            continue;
        }
        if trimmed.starts_with("- ") || trimmed.contains(": ") || trimmed.ends_with(':') {
            yaml_lines += 1;
        } else if trimmed.contains('{') || trimmed.contains(';') {
            return false;
        }
    }
    yaml_lines > 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    Type,
    String,
    Comment,
    Tag,
    Number,
    Key,
}

#[derive(Debug, Clone)]
pub struct HighlightSpan {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

pub fn color_for(kind: TokenKind, palette: &Palette) -> Color {
    if palette.mode.is_dark() {
        match kind {
            TokenKind::Keyword => Color::hex(0xcf8e6d),
            TokenKind::Type => Color::hex(0x6fafbd),
            TokenKind::String => Color::hex(0x6aab73),
            TokenKind::Comment => Color::hex(0x7a7e85),
            TokenKind::Tag => Color::hex(0xd5b778),
            TokenKind::Number => Color::hex(0x2aacb8),
            TokenKind::Key => Color::hex(0x56a8f5),
        }
    } else {
        match kind {
            TokenKind::Keyword => Color::hex(0x0033b3),
            TokenKind::Type => Color::hex(0x00627a),
            TokenKind::String => Color::hex(0x067d17),
            TokenKind::Comment => Color::hex(0x6e7681),
            TokenKind::Tag => Color::hex(0x9e6a03),
            TokenKind::Number => Color::hex(0x1750eb),
            TokenKind::Key => Color::hex(0x871094),
        }
    }
}

fn push_span(out: &mut Vec<HighlightSpan>, start: usize, end: usize, kind: TokenKind) {
    if start < end {
        out.push(HighlightSpan {
            range: start..end,
            kind,
        });
    }
}

pub fn highlight_spans(text: &str, lang: CodeLang) -> Vec<HighlightSpan> {
    if text.len() > SYNTAX_HIGHLIGHT_MAX_BYTES {
        return Vec::new();
    }
    match lang.resolve(text) {
        CodeLang::Json => highlight_json(text),
        CodeLang::Yaml => highlight_yaml(text),
        CodeLang::CStyle => highlight_cstyle(text, false),
        CodeLang::Sql => highlight_cstyle(text, true),
        CodeLang::Plain | CodeLang::Auto => Vec::new(),
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn advance_char(text: &str, i: usize) -> usize {
    text[i..]
        .chars()
        .next()
        .map(|c| i + c.len_utf8())
        .unwrap_or(text.len())
}

fn scan_string(text: &str, start: usize, quote: u8) -> usize {
    let mut chars = text[start + 1..].char_indices();
    while let Some((off, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
            continue;
        }
        let at = start + 1 + off;
        if ch as u32 == quote as u32 {
            return at + ch.len_utf8();
        }
        if ch == '\n' && quote != b'`' {
            return at;
        }
    }
    text.len()
}

fn highlight_json(text: &str) -> Vec<HighlightSpan> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            let end = text[i..].find('\n').map_or(bytes.len(), |n| i + n);
            push_span(&mut out, i, end, TokenKind::Comment);
            i = end;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let end = text[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |n| i + 2 + n + 2);
            push_span(&mut out, i, end, TokenKind::Comment);
            i = end;
        } else if b == b'"' {
            let end = scan_string(text, i, b'"');
            let mut j = end;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let kind = if j < bytes.len() && bytes[j] == b':' {
                TokenKind::Key
            } else {
                TokenKind::String
            };
            push_span(&mut out, i, end, kind);
            i = end;
        } else if b.is_ascii_digit()
            || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let mut end = i + 1;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'.' | b'+' | b'-'))
            {
                end += 1;
            }
            push_span(&mut out, i, end, TokenKind::Number);
            i = end;
        } else if is_ident_start(b) {
            let mut end = i + 1;
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += 1;
            }
            if matches!(&text[i..end], "true" | "false" | "null") {
                push_span(&mut out, i, end, TokenKind::Keyword);
            }
            i = end;
        } else {
            i = advance_char(text, i);
        }
    }
    out
}

fn highlight_yaml(text: &str) -> Vec<HighlightSpan> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut line_start = 0usize;
    while line_start <= bytes.len() {
        let line_end = text[line_start..]
            .find('\n')
            .map_or(bytes.len(), |n| line_start + n);
        highlight_yaml_line(text, line_start, line_end, &mut out);
        if line_end >= bytes.len() {
            break;
        }
        line_start = line_end + 1;
    }
    out
}

fn highlight_yaml_line(text: &str, start: usize, end: usize, out: &mut Vec<HighlightSpan>) {
    let line = &text[start..end];
    let lead = line.len() - line.trim_start().len();
    let trimmed = &line[lead..];
    if trimmed.is_empty() {
        return;
    }
    if trimmed.starts_with('#') {
        push_span(out, start + lead, end, TokenKind::Comment);
        return;
    }
    if trimmed == "---" || trimmed == "..." {
        push_span(out, start + lead, end, TokenKind::Tag);
        return;
    }
    let trimmed_end = trimmed.trim_end().len();
    let code_end = find_yaml_comment(trimmed).unwrap_or(trimmed_end);
    if code_end < trimmed_end {
        push_span(
            out,
            start + lead + code_end,
            start + lead + trimmed_end,
            TokenKind::Comment,
        );
    }
    let code = &trimmed[..code_end];
    let mut rest_off = 0usize;
    if let Some(after_dash) = code.strip_prefix("- ") {
        push_span(out, start + lead, start + lead + 2, TokenKind::Tag);
        rest_off = 2;
        let _ = after_dash;
    }
    let code_after_dash = &code[rest_off..];
    if let Some(colon) = find_yaml_colon(code_after_dash) {
        let key_start = start + lead + rest_off;
        let key_raw = &code_after_dash[..colon];
        let key_trim = key_raw.trim_end();
        if !key_trim.is_empty() {
            let key_lead = key_trim.len() - key_trim.trim_start().len();
            push_span(
                out,
                key_start + key_lead,
                key_start + key_trim.len(),
                TokenKind::Key,
            );
        }
        let val_start = key_start + colon + 1;
        highlight_yaml_value(text, val_start, start + lead + code_end, out);
    } else {
        highlight_yaml_value(text, start + lead + rest_off, start + lead + code_end, out);
    }
}

fn find_yaml_comment(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_yaml_colon(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b':' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn highlight_yaml_value(text: &str, start: usize, end: usize, out: &mut Vec<HighlightSpan>) {
    let value = &text[start..end];
    let bytes = value.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if value[i..].starts_with("@@@CHANNEL") {
            push_span(
                out,
                start + i,
                start + i + "@@@CHANNEL".len(),
                TokenKind::Tag,
            );
            i += "@@@CHANNEL".len();
        } else if b == b'"' || b == b'\'' {
            let local_end = scan_relative_string(value, i, b);
            push_span(out, start + i, start + local_end, TokenKind::String);
            i = local_end;
        } else if b.is_ascii_digit()
            || (b == b'-' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let mut j = i + 1;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'.' | b'+' | b'-'))
            {
                j += 1;
            }
            push_span(out, start + i, start + j, TokenKind::Number);
            i = j;
        } else if is_ident_start(b) {
            let mut j = i + 1;
            while j < bytes.len() && is_ident_continue(bytes[j]) {
                j += 1;
            }
            if matches!(&value[i..j], "true" | "false" | "null" | "~" | "yes" | "no") {
                push_span(out, start + i, start + j, TokenKind::Keyword);
            }
            i = j;
        } else {
            i = advance_char(value, i);
        }
    }
}

fn scan_relative_string(text: &str, start: usize, quote: u8) -> usize {
    let mut chars = text[start + 1..].char_indices();
    while let Some((off, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
            continue;
        }
        let at = start + 1 + off;
        if ch as u32 == quote as u32 {
            return at + ch.len_utf8();
        }
        if ch == '\n' {
            return at;
        }
    }
    text.len()
}

fn highlight_cstyle(text: &str, sql: bool) -> Vec<HighlightSpan> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            let end = text[i..].find('\n').map_or(bytes.len(), |n| i + n);
            push_span(&mut out, i, end, TokenKind::Comment);
            i = end;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let end = text[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |n| i + 2 + n + 2);
            push_span(&mut out, i, end, TokenKind::Comment);
            i = end;
        } else if text[i..].starts_with("<%--") {
            let end = text[i + 4..]
                .find("--%>")
                .map_or(bytes.len(), |n| i + 4 + n + 4);
            push_span(&mut out, i, end, TokenKind::Comment);
            i = end;
        } else if text[i..].starts_with("<%") {
            push_span(&mut out, i, i + 2, TokenKind::Tag);
            i += 2;
        } else if text[i..].starts_with("%>") {
            push_span(&mut out, i, i + 2, TokenKind::Tag);
            i += 2;
        } else if text[i..].starts_with("<?") {
            let end = if text[i..].to_ascii_lowercase().starts_with("<?php") {
                i + 5
            } else {
                i + 2
            };
            push_span(&mut out, i, end, TokenKind::Tag);
            i = end;
        } else if text[i..].starts_with("?>") {
            push_span(&mut out, i, i + 2, TokenKind::Tag);
            i += 2;
        } else if b == b'"' || b == b'\'' || b == b'`' {
            let end = scan_string(text, i, b);
            push_span(&mut out, i, end, TokenKind::String);
            i = end;
        } else if b == b'#' && sql && i + 1 < bytes.len() && bytes[i + 1].is_ascii_whitespace() {
            let end = text[i..].find('\n').map_or(bytes.len(), |n| i + n);
            push_span(&mut out, i, end, TokenKind::Comment);
            i = end;
        } else if b.is_ascii_digit() {
            let mut end = i + 1;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || matches!(bytes[end], b'.' | b'_' | b'x' | b'X'))
            {
                end += 1;
            }
            push_span(&mut out, i, end, TokenKind::Number);
            i = end;
        } else if b == b'@' && i + 1 < bytes.len() && is_ident_start(bytes[i + 1]) {
            let mut end = i + 2;
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += 1;
            }
            push_span(&mut out, i, end, TokenKind::Tag);
            i = end;
        } else if is_ident_start(b) {
            let mut end = i + 1;
            while end < bytes.len() && is_ident_continue(bytes[end]) {
                end += 1;
            }
            let word = &text[i..end];
            if is_keyword(word, sql) {
                push_span(&mut out, i, end, TokenKind::Keyword);
            } else if is_builtin_type(word)
                || (word.len() > 1
                    && word.as_bytes()[0].is_ascii_uppercase()
                    && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            {
                push_span(&mut out, i, end, TokenKind::Type);
            }
            i = end;
        } else {
            i = advance_char(text, i);
        }
    }
    out
}

fn is_keyword(word: &str, sql: bool) -> bool {
    if matches!(
        word,
        "true"
            | "false"
            | "null"
            | "nil"
            | "this"
            | "try"
            | "catch"
            | "finally"
            | "throw"
            | "throws"
            | "return"
            | "if"
            | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "break"
            | "continue"
            | "new"
            | "class"
            | "interface"
            | "enum"
            | "struct"
            | "public"
            | "private"
            | "protected"
            | "internal"
            | "static"
            | "final"
            | "abstract"
            | "synchronized"
            | "volatile"
            | "transient"
            | "sealed"
            | "void"
            | "var"
            | "let"
            | "const"
            | "function"
            | "async"
            | "await"
            | "yield"
            | "echo"
            | "eval"
            | "using"
            | "namespace"
            | "import"
            | "package"
            | "extends"
            | "implements"
            | "override"
            | "virtual"
            | "readonly"
            | "delegate"
            | "event"
            | "foreach"
            | "in"
            | "out"
            | "ref"
            | "params"
            | "require"
            | "module"
            | "export"
            | "exports"
            | "default"
            | "from"
            | "as"
            | "typeof"
            | "instanceof"
            | "delete"
            | "super"
            | "assert"
            | "goto"
            | "byte"
            | "short"
            | "int"
            | "long"
            | "float"
            | "double"
            | "char"
            | "boolean"
            | "bool"
            | "string"
            | "decimal"
            | "object"
            | "dynamic"
    ) {
        return true;
    }
    sql && matches!(
        word.to_ascii_uppercase().as_str(),
        "SELECT"
            | "FROM"
            | "WHERE"
            | "INSERT"
            | "INTO"
            | "VALUES"
            | "UPDATE"
            | "SET"
            | "DELETE"
            | "CREATE"
            | "ALTER"
            | "DROP"
            | "TABLE"
            | "DATABASE"
            | "INDEX"
            | "VIEW"
            | "JOIN"
            | "LEFT"
            | "RIGHT"
            | "INNER"
            | "OUTER"
            | "ON"
            | "GROUP"
            | "BY"
            | "ORDER"
            | "ASC"
            | "DESC"
            | "LIMIT"
            | "OFFSET"
            | "UNION"
            | "ALL"
            | "AS"
            | "AND"
            | "OR"
            | "NOT"
            | "NULL"
            | "IS"
            | "IN"
            | "LIKE"
            | "BETWEEN"
            | "EXISTS"
            | "DISTINCT"
            | "COUNT"
            | "SUM"
            | "AVG"
            | "MIN"
            | "MAX"
            | "TOP"
            | "SHOW"
            | "DESCRIBE"
            | "EXPLAIN"
            | "USE"
            | "HAVING"
            | "CASE"
            | "WHEN"
            | "THEN"
            | "ELSE"
            | "END"
    )
}

fn is_builtin_type(word: &str) -> bool {
    matches!(
        word,
        "String"
            | "Object"
            | "Class"
            | "Thread"
            | "Throwable"
            | "Exception"
            | "RuntimeException"
            | "Integer"
            | "Long"
            | "Boolean"
            | "Double"
            | "Float"
            | "Byte"
            | "Short"
            | "Character"
            | "ClassLoader"
            | "ByteArrayOutputStream"
            | "InputStream"
            | "OutputStream"
            | "Method"
            | "System"
            | "Convert"
            | "Encoding"
            | "Assembly"
            | "HttpContext"
            | "Buffer"
            | "Request"
            | "Response"
            | "Server"
            | "List"
            | "Map"
            | "Set"
            | "HashMap"
            | "ArrayList"
            | "Process"
            | "ProcessBuilder"
            | "Runtime"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_languages_from_hints_and_text() {
        assert_eq!(CodeLang::detect("server.jsp"), CodeLang::CStyle);
        assert_eq!(CodeLang::detect("config.yaml"), CodeLang::Yaml);
        assert_eq!(CodeLang::detect("args.json"), CodeLang::Json);
        assert_eq!(CodeLang::detect("query.sql"), CodeLang::Sql);
        assert_eq!(CodeLang::Auto.resolve("{\"a\": 1}"), CodeLang::Json);
        assert_eq!(
            CodeLang::Auto.resolve("name: demo\nport: 80\n"),
            CodeLang::Yaml
        );
        assert_eq!(CodeLang::from_ui_language("java"), CodeLang::CStyle);
    }

    #[test]
    fn highlights_json_keys_strings_and_numbers() {
        let text = r#"{"name": "demo", "count": 42, "ok": true}"#;
        let spans = highlight_spans(text, CodeLang::Json);
        let kinds: Vec<TokenKind> = spans.iter().map(|s| s.kind).collect();
        assert!(kinds.contains(&TokenKind::Key));
        assert!(kinds.contains(&TokenKind::String));
        assert!(kinds.contains(&TokenKind::Number));
        assert!(kinds.contains(&TokenKind::Keyword));
        assert!(spans
            .iter()
            .all(|s| text.is_char_boundary(s.range.start) && text.is_char_boundary(s.range.end)));
    }

    #[test]
    fn highlights_yaml_keys_and_values() {
        let text = "name: demo\nenabled: true\nport: 8080\n# comment\n";
        let spans = highlight_spans(text, CodeLang::Yaml);
        assert!(spans.iter().any(|s| s.kind == TokenKind::Key));
        assert!(spans.iter().any(|s| s.kind == TokenKind::Keyword));
        assert!(spans.iter().any(|s| s.kind == TokenKind::Number));
        assert!(spans.iter().any(|s| s.kind == TokenKind::Comment));
    }

    #[test]
    fn highlights_cstyle_comments_strings_and_keywords() {
        let text = "public class Demo {\n  // note\n  String s = \"hi\";\n}";
        let spans = highlight_spans(text, CodeLang::CStyle);
        assert!(spans.iter().any(|s| s.kind == TokenKind::Keyword));
        assert!(spans.iter().any(|s| s.kind == TokenKind::Type));
        assert!(spans.iter().any(|s| s.kind == TokenKind::Comment));
        assert!(spans.iter().any(|s| s.kind == TokenKind::String));
        assert!(spans
            .iter()
            .all(|s| text.is_char_boundary(s.range.start) && text.is_char_boundary(s.range.end)));
    }
}
