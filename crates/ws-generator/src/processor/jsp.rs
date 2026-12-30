use ws_core::Result;

use super::{err, ShellProcessor};

pub struct JspNoneProcessor;

impl ShellProcessor for JspNoneProcessor {
    fn id(&self) -> &'static str {
        "jsp_none"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["jsp", "jspx"]
    }
    fn process(&self, input: &[u8], _extension: &str) -> Result<Vec<u8>> {
        Ok(input.to_vec())
    }
}

// ---------------------------------------------------------------------------
// JSP escapes (XML scriptlet/declaration form + numeric char references)
// ---------------------------------------------------------------------------

pub struct JspEscapesProcessor;

fn escape_xml_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 6);
    for ch in s.chars() {
        out.push_str(&format!("&#x{:x};", ch as u32));
    }
    out
}

fn process_jsp_escapes(content: &str) -> String {
    let mut out = String::with_capacity(content.len() * 2);
    out.push_str("<jsp:root xmlns:jsp=\"http://java.sun.com/JSP/Page\" version=\"1.2\">");
    let mut rest = content;
    while let Some(pos) = rest.find("<%") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 2..];
        if after.starts_with('@') {
            // JSP directive (`<%@ page ... %>`): keep verbatim.
            if let Some(end) = after.find("%>") {
                out.push_str(&rest[pos..pos + 2 + end + 2]);
                rest = &after[end + 2..];
                continue;
            }
            out.push_str(&rest[pos..]);
            rest = "";
            break;
        }
        let (is_decl, body_start) = match after.strip_prefix('!') {
            Some(_) => (true, 1),
            None => (false, 0),
        };
        if let Some(end) = after.find("%>") {
            let body = &after[body_start..end];
            let open = if is_decl {
                "<jsp:declaration>"
            } else {
                "<jsp:scriptlet>"
            };
            let close = if is_decl {
                "</jsp:declaration>"
            } else {
                "</jsp:scriptlet>"
            };
            out.push_str(open);
            out.push_str(&escape_xml_entities(body));
            out.push_str(close);
            rest = &after[end + 2..];
        } else {
            out.push_str(&rest[pos..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.push_str("</jsp:root>");
    out
}

impl ShellProcessor for JspEscapesProcessor {
    fn id(&self) -> &'static str {
        "jsp_escapes"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["jsp", "jspx"]
    }

    fn process(&self, input: &[u8], _extension: &str) -> Result<Vec<u8>> {
        let content =
            std::str::from_utf8(input).map_err(|_| err("jsp processor input is not UTF-8"))?;
        Ok(process_jsp_escapes(content).into_bytes())
    }
}
