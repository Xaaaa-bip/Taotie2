//! Self-developed JSP obfuscation processors for the ws-next payload:
//! `JSPUnicode` plus the `JspEscapesProcessor` variants (unicode / decimal / hex /
//! XML label / random mix / random + double confusion) and plain JSPX conversion.

use ws_core::Result;

use super::{err, ShellProcessor};

#[derive(Debug, Clone)]
enum JspPart {
    Directive(String),
    Declaration(String),
    Scriptlet(String),
    Expression(String),
    Text(String),
}

fn parse_jsp_parts(content: &str) -> Vec<JspPart> {
    let mut parts = Vec::new();
    let mut pos = 0usize;
    while pos < content.len() {
        let Some(rel) = content[pos..].find("<%") else {
            if pos < content.len() {
                parts.push(JspPart::Text(content[pos..].to_string()));
            }
            break;
        };
        let start = pos + rel;
        if start > pos {
            parts.push(JspPart::Text(content[pos..start].to_string()));
        }
        let rest = &content[start..];
        let kind_char = rest.as_bytes().get(2).copied();
        if kind_char == Some(b'@') {
            if let Some(end) = rest.find("%>") {
                parts.push(JspPart::Directive(rest[3..end].to_string()));
                pos = start + end + 2;
                continue;
            }
            parts.push(JspPart::Text(rest.to_string()));
            break;
        }
        if let Some(end) = rest.find("%>") {
            match kind_char {
                Some(b'!') => parts.push(JspPart::Declaration(rest[3..end].to_string())),
                Some(b'=') => parts.push(JspPart::Expression(rest[3..end].to_string())),
                _ => parts.push(JspPart::Scriptlet(rest[2..end].to_string())),
            }
            pos = start + end + 2;
        } else {
            parts.push(JspPart::Text(rest.to_string()));
            break;
        }
    }
    parts
}

fn xml_directive(attrs: &str) -> String {
    let trimmed = attrs.trim();
    let body = trimmed.strip_prefix("page").unwrap_or(trimmed).trim();
    format!("<jsp:directive.page {body}/>")
}

fn xml_text_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn cdata(s: &str) -> String {
    format!("<![CDATA[{}]]>", s.replace("]]>", "]]]]><![CDATA[>"))
}

fn wrap_xml_document<F: Fn(&str) -> String>(parts: &[JspPart], escape: F) -> String {
    let mut out =
        String::from("<jsp:root xmlns:jsp=\"http://java.sun.com/JSP/Page\" version=\"1.2\">");
    for part in parts {
        match part {
            JspPart::Directive(attrs) => out.push_str(&xml_directive(attrs)),
            JspPart::Declaration(body) => {
                out.push_str("<jsp:declaration>");
                out.push_str(&escape(body));
                out.push_str("</jsp:declaration>");
            }
            JspPart::Scriptlet(body) => {
                out.push_str("<jsp:scriptlet>");
                out.push_str(&escape(body));
                out.push_str("</jsp:scriptlet>");
            }
            JspPart::Expression(body) => {
                out.push_str("<jsp:expression>");
                out.push_str(&escape(body));
                out.push_str("</jsp:expression>");
            }
            JspPart::Text(text) => {
                if !text.trim().is_empty() {
                    out.push_str(&xml_text_escape(text));
                }
            }
        }
    }
    out.push_str("</jsp:root>");
    out
}

/// Convert standard scriptlet JSP into an XML JSP document (`.jspx`) with the
/// declaration/scriptlet bodies wrapped in CDATA.
pub fn convert_jsp_to_jspx_plain(input: &[u8]) -> Result<Vec<u8>> {
    let content =
        std::str::from_utf8(input).map_err(|_| err("jsp processor input is not UTF-8"))?;
    let parts = parse_jsp_parts(content);
    let out = wrap_xml_document(&parts, cdata);
    Ok(out.into_bytes())
}

fn wrap_scriptlet_jsp<F: Fn(&str) -> String>(parts: &[JspPart], escape: F) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            JspPart::Directive(attrs) => {
                out.push_str("<%@");
                out.push_str(attrs);
                out.push_str("%>");
            }
            JspPart::Declaration(body) => {
                out.push_str("<%!");
                out.push_str(&escape(body));
                out.push_str("%>");
            }
            JspPart::Scriptlet(body) => {
                out.push_str("<%");
                out.push_str(&escape(body));
                out.push_str("%>");
            }
            JspPart::Expression(body) => {
                out.push_str("<%=");
                out.push_str(&escape(body));
                out.push_str("%>");
            }
            JspPart::Text(text) => out.push_str(text),
        }
    }
    out
}

fn utf16_units(content: &str) -> Vec<u16> {
    content.encode_utf16().collect()
}

fn escape_unicode_plain(content: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(content.len() * 6);
    for unit in utf16_units(content) {
        let _ = write!(out, "\\u{unit:04x}");
    }
    out
}

/// JSP Unicode escape with optional padding `u`s before 4 hex digits.
fn escape_unicode_padded(content: &str) -> String {
    use rand::Rng as _;
    use std::fmt::Write as _;
    let mut rng = rand::thread_rng();
    let mut out = String::with_capacity(content.len() * 10);
    for unit in utf16_units(content) {
        out.push_str("\\u");
        let extra = rng.gen_range(3..=10);
        for _ in 0..extra {
            out.push('u');
        }
        let _ = write!(out, "{unit:04x}");
    }
    out
}

fn escape_decimal(content: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(content.len() * 8);
    for unit in utf16_units(content) {
        let _ = write!(out, "&#{unit};");
    }
    out
}

fn escape_hex(content: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(content.len() * 9);
    for unit in utf16_units(content) {
        let _ = write!(out, "&#x{unit:x};");
    }
    out
}

fn escape_xml_label(content: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(content.len() * 16);
    for unit in utf16_units(content) {
        if unit == b' ' as u16 {
            let _ = write!(out, "\\u{unit:04x}");
        } else if let Some(ch) = char::from_u32(unit as u32) {
            out.push_str("<![CDATA[");
            out.push(ch);
            out.push_str("]]>");
        }
    }
    out
}

fn push_random_escaped(
    out: &mut String,
    unit: u16,
    allow_unicode: bool,
    prev_is_space: bool,
    rng: &mut impl rand::Rng,
) {
    use std::fmt::Write as _;
    let mut style = if allow_unicode {
        rng.gen_range(0..4u8)
    } else {
        rng.gen_range(1..4u8)
    };
    if style == 3 && prev_is_space {
        style = 2;
    }
    match style {
        0 => {
            let _ = write!(out, "\\u{unit:04x}");
        }
        1 => {
            let _ = write!(out, "&#{unit};");
        }
        3 => {
            if unit == b' ' as u16 {
                let _ = write!(out, "\\u{unit:04x}");
            } else {
                match char::from_u32(unit as u32) {
                    Some(ch) => {
                        out.push_str("<![CDATA[");
                        out.push(ch);
                        out.push_str("]]>");
                    }
                    None => {
                        let _ = write!(out, "&#{unit};");
                    }
                }
            }
        }
        _ => {
            let _ = write!(out, "&#x{unit:x};");
        }
    }
}

fn escape_random(content: &str, allow_unicode: bool) -> String {
    let mut rng = rand::thread_rng();
    let mut out = String::with_capacity(content.len() * 10);
    let mut prev_is_space = false;
    for unit in utf16_units(content) {
        push_random_escaped(&mut out, unit, allow_unicode, prev_is_space, &mut rng);
        prev_is_space = unit == b' ' as u16;
    }
    out
}

fn escape_random_double(content: &str) -> String {
    let once = escape_unicode_plain(content);
    let mut rng = rand::thread_rng();
    let mut out = String::with_capacity(once.len() * 10);
    let mut prev_is_space = false;
    for unit in utf16_units(&once) {
        push_random_escaped(&mut out, unit, false, prev_is_space, &mut rng);
        prev_is_space = unit == b' ' as u16;
    }
    out
}

#[derive(Debug, Clone, Copy)]
enum JspEscapeStyle {
    Unicode,
    Decimal,
    Hex,
    XmlLabel,
    Random,
    RandomDouble,
}

/// JSP escape variants. Each variant emits an XML JSP
/// document (`<jsp:root>` + `<jsp:declaration>` / `<jsp:scriptlet>`) whose code
/// bodies are escaped with the selected character-reference style.
pub struct JspEscapesVariantProcessor {
    id: &'static str,
    style: JspEscapeStyle,
}

impl JspEscapesVariantProcessor {
    pub fn unicode() -> Self {
        Self {
            id: "jsp_escapes_unicode",
            style: JspEscapeStyle::Unicode,
        }
    }
    pub fn decimal() -> Self {
        Self {
            id: "jsp_escapes_decimal",
            style: JspEscapeStyle::Decimal,
        }
    }
    pub fn hex() -> Self {
        Self {
            id: "jsp_escapes_hex",
            style: JspEscapeStyle::Hex,
        }
    }
    pub fn xml_label() -> Self {
        Self {
            id: "jsp_escapes_xml_label",
            style: JspEscapeStyle::XmlLabel,
        }
    }
    pub fn random() -> Self {
        Self {
            id: "jsp_escapes_random",
            style: JspEscapeStyle::Random,
        }
    }
    pub fn random_double() -> Self {
        Self {
            id: "jsp_escapes_random_double",
            style: JspEscapeStyle::RandomDouble,
        }
    }
}

impl ShellProcessor for JspEscapesVariantProcessor {
    fn id(&self) -> &'static str {
        self.id
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["jsp", "jspx"]
    }
    fn process(&self, input: &[u8], _extension: &str) -> Result<Vec<u8>> {
        let content =
            std::str::from_utf8(input).map_err(|_| err("jsp processor input is not UTF-8"))?;
        let parts = parse_jsp_parts(content);
        let out = match self.style {
            JspEscapeStyle::Unicode => wrap_xml_document(&parts, escape_unicode_plain),
            JspEscapeStyle::Decimal => wrap_xml_document(&parts, escape_decimal),
            JspEscapeStyle::Hex => wrap_xml_document(&parts, escape_hex),
            JspEscapeStyle::XmlLabel => wrap_xml_document(&parts, escape_xml_label),
            JspEscapeStyle::Random => wrap_xml_document(&parts, |body| escape_random(body, true)),
            JspEscapeStyle::RandomDouble => wrap_xml_document(&parts, escape_random_double),
        };
        Ok(out.into_bytes())
    }
}

/// JSP Unicode processor: escape declaration/scriptlet bodies with
/// `\u`-prefixed Java Unicode escapes (with random padding `u`s).
pub struct JspUnicodeProcessor;

impl ShellProcessor for JspUnicodeProcessor {
    fn id(&self) -> &'static str {
        "jsp_unicode"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["jsp", "jspx"]
    }
    fn process(&self, input: &[u8], extension: &str) -> Result<Vec<u8>> {
        let content =
            std::str::from_utf8(input).map_err(|_| err("jsp processor input is not UTF-8"))?;
        let parts = parse_jsp_parts(content);
        let out = if extension.eq_ignore_ascii_case("jspx") {
            wrap_xml_document(&parts, escape_unicode_padded)
        } else {
            wrap_scriptlet_jsp(&parts, escape_unicode_padded)
        };
        Ok(out.into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processor::find_processor;

    const SAMPLE: &[u8] = b"<%@ page trimDirectiveWhitespaces=\"true\" import=\"java.util.*\" %><%!\nprivate static final String K = \"x\";\n%><%\ntry { byte[] d = null; if (d != null && d.length > 0) { } } catch (Throwable e) { }\n%>";

    #[test]
    fn jspx_plain_conversion_wraps_scriptlets_in_cdata() {
        let out = convert_jsp_to_jspx_plain(SAMPLE).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("<jsp:root"));
        assert!(text.contains("<jsp:directive.page trimDirectiveWhitespaces=\"true\""));
        assert!(text.contains("<jsp:declaration><![CDATA["));
        assert!(text.contains("<jsp:scriptlet><![CDATA["));
        assert!(text.ends_with("]]></jsp:scriptlet></jsp:root>"));
    }

    #[test]
    fn escape_variants_are_xml_safe_and_registered() {
        for id in [
            "jsp_unicode",
            "jsp_escapes_unicode",
            "jsp_escapes_decimal",
            "jsp_escapes_hex",
            "jsp_escapes_xml_label",
            "jsp_escapes_random",
            "jsp_escapes_random_double",
        ] {
            let p = find_processor(id, "jspx").unwrap();
            let out = p.process(SAMPLE, "jspx").unwrap();
            let text = String::from_utf8(out).unwrap();
            assert!(text.contains("<jsp:root"), "{id}: {text}");
            assert!(text.contains("<jsp:declaration>"), "{id}");
            assert!(text.contains("<jsp:scriptlet>"), "{id}");
            assert!(text.ends_with("</jsp:root>"), "{id}");
            // Raw `<`/`&` from Java code must not leak into XML text outside CDATA.
            let decl_start = text.find("<jsp:declaration>").unwrap() + 17;
            let decl_end = text.find("</jsp:declaration>").unwrap();
            let body = &text[decl_start..decl_end];
            if !body.contains("<![CDATA[") {
                assert!(!body.contains("if (d != null && d.length > 0)"), "{id}");
            }
        }
        let uni = find_processor("jsp_escapes_unicode", "jsp")
            .unwrap()
            .process(SAMPLE, "jsp")
            .unwrap();
        assert!(String::from_utf8(uni)
            .unwrap()
            .contains("\\u0070\\u0072\\u0069\\u0076\\u0061\\u0074\\u0065"));
        let dec = find_processor("jsp_escapes_decimal", "jsp")
            .unwrap()
            .process(SAMPLE, "jsp")
            .unwrap();
        assert!(String::from_utf8(dec)
            .unwrap()
            .contains("&#112;&#114;&#105;&#118;&#97;&#116;&#101;"));
    }

    #[test]
    fn jsp_unicode_keeps_scriptlet_tags_for_jsp_and_xml_for_jspx() {
        let p = find_processor("jsp_unicode", "jsp").unwrap();
        let jsp = String::from_utf8(p.process(SAMPLE, "jsp").unwrap()).unwrap();
        assert!(jsp.contains("<%!"));
        assert!(!jsp.contains("<jsp:root"));
        assert!(jsp.contains("\\u"));
        let jspx = String::from_utf8(p.process(SAMPLE, "jspx").unwrap()).unwrap();
        assert!(jspx.contains("<jsp:root"));
        assert!(jspx.contains("<jsp:declaration>"));
    }
}
