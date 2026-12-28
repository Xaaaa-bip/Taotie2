//! C# (.NET Framework ASPX/ASHX/ASMX/SOAP) source obfuscation pass.
//!
//! Mirrors the Glutton `net_framework` obfuscation switches:
//! - `strings`: rewrite non-empty string literals into
//!   `System.Text.Encoding.UTF8.GetString(System.Convert.FromBase64String("...".Replace("x","y")))`.
//! - `identifiers`: escape non-keyword identifiers with `\uXXXX` sequences while preserving
//!   their runtime spelling.
//! - `invisible`: replace ASCII spaces with Unicode space separators (C# whitespace).
//! - `unicode_case`: mixed / upper / lower hex casing for `\uXXXX` escapes.
//! - `comments`: inject random `/*<hex>*/` comments at whitespace boundaries.

use base64::Engine as _;
use rand::Rng;
use serde::{Deserialize, Serialize};

/// Hex digit casing for Unicode escapes emitted by the C# identifier obfuscator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CSharpUnicodeCase {
    #[default]
    Mixed,
    Upper,
    Lower,
}

impl CSharpUnicodeCase {
    pub fn label(self) -> &'static str {
        match self {
            CSharpUnicodeCase::Mixed => "混用",
            CSharpUnicodeCase::Upper => "大写",
            CSharpUnicodeCase::Lower => "小写",
        }
    }
}

/// Glutton-compatible C# obfuscation configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CSharpObfuscateOptions {
    pub strings: bool,
    pub identifiers: bool,
    pub invisible: bool,
    pub unicode_case: CSharpUnicodeCase,
    pub comments: bool,
}

impl Default for CSharpObfuscateOptions {
    fn default() -> Self {
        Self {
            strings: true,
            identifiers: true,
            invisible: false,
            unicode_case: CSharpUnicodeCase::Mixed,
            comments: false,
        }
    }
}

impl CSharpObfuscateOptions {
    pub fn is_effective(&self) -> bool {
        self.strings || self.identifiers || self.invisible || self.comments
    }
}

const REPLACE_CHARS: &[char] = &['~', '_', '-', '!', '@', '#', '$', '%', '^', '&', '*'];

/// C# Unicode space separators verified to be accepted by .NET Framework csc
/// (U+205F is rejected by csc 4.x and therefore excluded).
const INVISIBLE_SPACES: &[char] = &[
    '\u{00A0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}',
    '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200A}', '\u{202F}', '\u{3000}',
];

const CSHARP_KEYWORDS: &[&str] = &[
    // Reserved keywords.
    "abstract",
    "as",
    "base",
    "bool",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "checked",
    "class",
    "const",
    "continue",
    "decimal",
    "default",
    "delegate",
    "do",
    "double",
    "else",
    "enum",
    "event",
    "explicit",
    "extern",
    "false",
    "finally",
    "fixed",
    "float",
    "for",
    "foreach",
    "goto",
    "if",
    "implicit",
    "in",
    "int",
    "interface",
    "internal",
    "is",
    "lock",
    "long",
    "namespace",
    "new",
    "null",
    "object",
    "operator",
    "out",
    "override",
    "params",
    "private",
    "protected",
    "public",
    "readonly",
    "ref",
    "return",
    "sbyte",
    "sealed",
    "short",
    "sizeof",
    "stackalloc",
    "static",
    "string",
    "struct",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "uint",
    "ulong",
    "unchecked",
    "unsafe",
    "ushort",
    "using",
    "virtual",
    "void",
    "volatile",
    "while",
    // Common contextual keywords (safe to leave alone).
    "add",
    "alias",
    "ascending",
    "async",
    "await",
    "by",
    "descending",
    "dynamic",
    "equals",
    "from",
    "get",
    "global",
    "group",
    "init",
    "into",
    "join",
    "let",
    "managed",
    "nameof",
    "not",
    "on",
    "or",
    "orderby",
    "partial",
    "record",
    "remove",
    "required",
    "scoped",
    "select",
    "set",
    "unmanaged",
    "value",
    "var",
    "when",
    "where",
    "with",
    "yield",
];

fn is_keyword(token: &str) -> bool {
    CSHARP_KEYWORDS.contains(&token)
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_part(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Obfuscate pure C# source (class members) according to `opts`.
pub fn obfuscate_csharp(source: &str, opts: &CSharpObfuscateOptions) -> String {
    if !opts.is_effective() {
        return source.to_string();
    }
    let chars: Vec<char> = source.chars().collect();
    let mut rng = rand::thread_rng();
    let mut out = String::with_capacity(source.len() * 2);
    let mut i = 0usize;
    let mut line_start = true;
    let mut comment_inserted = false;

    while i < chars.len() {
        let c = chars[i];

        // Line comment: copy through the newline untouched.
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            out.extend(&chars[start..i]);
            line_start = false;
            continue;
        }
        // Block comment: copy through `*/` untouched.
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            out.push(chars[i]);
            out.push(chars[i + 1]);
            i += 2;
            while i < chars.len() {
                if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    out.push('*');
                    out.push('/');
                    i += 2;
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            line_start = false;
            continue;
        }
        // Preprocessor directive: copy the whole line verbatim.
        if c == '#' && line_start {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            out.extend(&chars[start..i]);
            if i < chars.len() {
                out.push(chars[i]);
                i += 1;
            }
            line_start = true;
            continue;
        }
        // Verbatim string literal (`@"..."`): preserve verbatim.
        if c == '@' && i + 1 < chars.len() && chars[i + 1] == '"' {
            let end = scan_verbatim_string(&chars, i).unwrap_or(chars.len());
            out.extend(&chars[i..end]);
            i = end;
            line_start = false;
            continue;
        }
        // Interpolated string literal (`$"..."`): preserve verbatim to avoid touching braces.
        if c == '$' && i + 1 < chars.len() && chars[i + 1] == '"' {
            let end = scan_regular_string(&chars, i + 1)
                .map(|(end, _)| end)
                .unwrap_or(chars.len());
            out.extend(&chars[i..end]);
            i = end;
            line_start = false;
            continue;
        }
        // Regular string literal.
        if c == '"' {
            if let Some((end, value)) = scan_regular_string(&chars, i) {
                if opts.strings && !value.is_empty() {
                    out.push_str(&obfuscate_string_value(&value, &mut rng));
                } else {
                    out.extend(&chars[i..end]);
                }
                i = end;
                line_start = false;
                continue;
            }
            out.push(c);
            i += 1;
            line_start = false;
            continue;
        }
        // Char literal.
        if c == '\'' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == '\'' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.extend(&chars[start..i]);
            line_start = false;
            continue;
        }
        // Identifier.
        if is_ident_start(c) {
            let start = i;
            i += 1;
            while i < chars.len() && is_ident_part(chars[i]) {
                i += 1;
            }
            let token: String = chars[start..i].iter().collect();
            if opts.identifiers && !is_keyword(&token) {
                out.push_str(&escape_identifier(&token, opts.unicode_case, &mut rng));
            } else {
                out.push_str(&token);
            }
            line_start = false;
            continue;
        }
        // Numeric literal (keep hex/suffix letters together so they are not escaped).
        if c.is_ascii_digit() {
            let start = i;
            if c == '0' && i + 1 < chars.len() && (chars[i + 1] == 'x' || chars[i + 1] == 'X') {
                i += 2;
                while i < chars.len() && (chars[i].is_ascii_hexdigit() || chars[i] == '_') {
                    i += 1;
                }
            } else {
                while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                    i += 1;
                }
                if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                    i += 1;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                    let save = i;
                    i += 1;
                    if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                        i += 1;
                    }
                    if i < chars.len() && chars[i].is_ascii_digit() {
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                    } else {
                        i = save;
                    }
                }
            }
            // Numeric suffixes: u/U/l/L/f/F/d/D/m/M.
            while i < chars.len()
                && matches!(
                    chars[i],
                    'u' | 'U' | 'l' | 'L' | 'f' | 'F' | 'd' | 'D' | 'm' | 'M'
                )
            {
                i += 1;
            }
            out.extend(&chars[start..i]);
            line_start = false;
            continue;
        }
        // Whitespace runs: optional invisible Unicode spaces and random comments.
        if c.is_whitespace() {
            let start = i;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if opts.comments && rng.gen_bool(0.30) {
                let tag = rng.gen_range(0x1000u64..0xFFFF_FFFFu64);
                out.push_str(&format!("/*{tag:x}*/"));
                comment_inserted = true;
            }
            for &wc in &chars[start..i] {
                if wc == ' ' && opts.invisible {
                    let idx = rng.gen_range(0..INVISIBLE_SPACES.len());
                    out.push(INVISIBLE_SPACES[idx]);
                } else {
                    out.push(wc);
                }
            }
            if chars[start..i].contains(&'\n') {
                line_start = true;
            }
            continue;
        }
        out.push(c);
        i += 1;
        line_start = false;
    }
    // Guarantee at least one comment when comment obfuscation is enabled (the
    // per-whitespace roll is probabilistic and a short source may otherwise miss).
    if opts.comments && !comment_inserted {
        let tag = rng.gen_range(0x1000u64..0xFFFF_FFFFu64);
        out.insert_str(0, &format!("/*{tag:x}*/"));
    }
    out
}

fn scan_regular_string(chars: &[char], start: usize) -> Option<(usize, String)> {
    if chars.get(start) != Some(&'"') {
        return None;
    }
    let mut i = start + 1;
    let mut value = String::new();
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            return Some((i + 1, value));
        }
        if c == '\n' || c == '\r' {
            // Regular C# strings cannot span raw newlines.
            return None;
        }
        if c != '\\' {
            value.push(c);
            i += 1;
            continue;
        }
        i += 1;
        let esc = *chars.get(i)?;
        i += 1;
        match esc {
            '\'' => value.push('\''),
            '"' => value.push('"'),
            '\\' => value.push('\\'),
            '0' => value.push('\0'),
            'a' => value.push('\u{0007}'),
            'b' => value.push('\u{0008}'),
            'f' => value.push('\u{000C}'),
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            'v' => value.push('\u{000B}'),
            'u' => {
                let (ch, next) = read_hex_char(chars, i, 4, 4)?;
                value.push(ch);
                i = next;
            }
            'U' => {
                let (ch, next) = read_hex_char(chars, i, 8, 8)?;
                value.push(ch);
                i = next;
            }
            'x' => {
                let (ch, next) = read_hex_char(chars, i, 1, 4)?;
                value.push(ch);
                i = next;
            }
            other => value.push(other),
        }
    }
    None
}

fn read_hex_char(chars: &[char], start: usize, min: usize, max: usize) -> Option<(char, usize)> {
    let mut i = start;
    let mut digits = 0usize;
    while i < chars.len() && digits < max && chars[i].is_ascii_hexdigit() {
        i += 1;
        digits += 1;
    }
    if digits < min {
        return None;
    }
    let text: String = chars[start..i].iter().collect();
    let code = u32::from_str_radix(&text, 16).ok()?;
    char::from_u32(code).map(|ch| (ch, i))
}

fn scan_verbatim_string(chars: &[char], start: usize) -> Option<usize> {
    // start points at '@', followed by '"'.
    let mut i = start + 2;
    while i < chars.len() {
        if chars[i] == '"' {
            if i + 1 < chars.len() && chars[i + 1] == '"' {
                i += 2;
                continue;
            }
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

fn obfuscate_string_value(value: &str, rng: &mut impl Rng) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(value.as_bytes());
    if encoded.is_empty() {
        return "\"\"".to_string();
    }
    let mut enc = encoded;
    let mut replaces: Vec<(String, String)> = Vec::new();
    let rounds = rng.gen_range(1..=2usize);
    for _ in 0..rounds {
        let candidates: Vec<char> = enc.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        if candidates.is_empty() {
            break;
        }
        let src = candidates[rng.gen_range(0..candidates.len())];
        let available: Vec<char> = REPLACE_CHARS
            .iter()
            .copied()
            .filter(|d| !enc.contains(*d))
            .collect();
        if available.is_empty() {
            break;
        }
        let dst = available[rng.gen_range(0..available.len())];
        enc = enc.replace(src, &dst.to_string());
        replaces.push((dst.to_string(), src.to_string()));
    }
    let mut expr =
        String::from("System.Text.Encoding.UTF8.GetString(System.Convert.FromBase64String(\"");
    expr.push_str(&enc);
    expr.push('"');
    for (from, to) in replaces {
        expr.push_str(".Replace(\"");
        expr.push_str(&from);
        expr.push_str("\",\"");
        expr.push_str(&to);
        expr.push_str("\")");
    }
    expr.push_str("))");
    expr
}

fn escape_identifier(token: &str, case: CSharpUnicodeCase, rng: &mut impl Rng) -> String {
    let mut out = String::with_capacity(token.len() * 6);
    for ch in token.chars() {
        let code = ch as u32;
        if code <= 0xFFFF {
            out.push_str("\\u");
            let hex = match case {
                CSharpUnicodeCase::Upper => format!("{:04X}", code),
                CSharpUnicodeCase::Lower => format!("{:04x}", code),
                CSharpUnicodeCase::Mixed => mixed_hex(code, 4, rng),
            };
            out.push_str(&hex);
        } else {
            out.push_str("\\U");
            let hex = match case {
                CSharpUnicodeCase::Upper => format!("{:08X}", code),
                CSharpUnicodeCase::Lower => format!("{:08x}", code),
                CSharpUnicodeCase::Mixed => mixed_hex(code, 8, rng),
            };
            out.push_str(&hex);
        }
    }
    out
}

fn mixed_hex(code: u32, width: usize, rng: &mut impl Rng) -> String {
    let lower = format!("{:0width$x}", code, width = width);
    lower
        .chars()
        .map(|c| {
            if c.is_ascii_alphabetic() && rng.gen_bool(0.5) {
                c.to_ascii_uppercase()
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_literals_become_base64_runtime_decode() {
        let opts = CSharpObfuscateOptions {
            strings: true,
            identifiers: false,
            invisible: false,
            unicode_case: CSharpUnicodeCase::Mixed,
            comments: false,
        };
        let out = obfuscate_csharp("string s = \"Content-Type\"; char c = '\"';", &opts);
        assert!(!out.contains("\"Content-Type\""));
        assert!(
            out.contains("System.Text.Encoding.UTF8.GetString(System.Convert.FromBase64String(\"")
        );
        assert!(out.contains(".Replace(\""));
        assert!(out.contains("char c = '\"';"));
    }

    #[test]
    fn identifiers_are_unicode_escaped_but_keywords_kept() {
        let opts = CSharpObfuscateOptions {
            strings: false,
            identifiers: true,
            invisible: false,
            unicode_case: CSharpUnicodeCase::Upper,
            comments: false,
        };
        let out = obfuscate_csharp(
            "public static byte[] Foo(byte[] data){ int n = data.Length; return data; }",
            &opts,
        );
        assert!(out.contains(
            "public static byte[] \\u0046\\u006F\\u006F(byte[] \\u0064\\u0061\\u0074\\u0061)"
        ));
        assert!(out.contains("return \\u0064\\u0061\\u0074\\u0061;"));
        // String and char literal contents stay intact when strings disabled.
        let out2 = obfuscate_csharp("string s = \"Foo\";", &opts);
        assert!(out2.contains("\"Foo\""));
    }

    #[test]
    fn invisible_space_and_comments_are_inserted() {
        let opts = CSharpObfuscateOptions {
            strings: false,
            identifiers: false,
            invisible: true,
            unicode_case: CSharpUnicodeCase::Mixed,
            comments: true,
        };
        let src = "int a = 1;\nint b = a + 2;";
        let out = obfuscate_csharp(src, &opts);
        assert!(out.contains("/*"));
        assert!(out.chars().any(|c| INVISIBLE_SPACES.contains(&c)));
        // Core tokens remain intact.
        assert!(out.contains("int"));
        assert!(out.contains("a"));
        assert!(out.contains("1;"));
        assert!(out.contains("2;"));
    }

    #[test]
    fn unicode_case_controls_hex_letter_case() {
        let base = CSharpObfuscateOptions {
            strings: false,
            identifiers: true,
            invisible: false,
            unicode_case: CSharpUnicodeCase::Upper,
            comments: false,
        };
        let upper = obfuscate_csharp("foo", &base);
        assert_eq!(upper, "\\u0066\\u006F\\u006F");
        let lower = obfuscate_csharp(
            "foo",
            &CSharpObfuscateOptions {
                unicode_case: CSharpUnicodeCase::Lower,
                ..base
            },
        );
        assert_eq!(lower, "\\u0066\\u006f\\u006f");
    }
}
