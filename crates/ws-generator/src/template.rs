//! Placeholder rendering for text templates.
//!
//! Supported syntax: `{{name}}` placeholders (e.g. `{{key}}`, `{{pass}}`, `{{globalCode}}`).

use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct Vars {
    map: HashMap<String, String>,
}

impl Vars {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.map.insert(key.into(), value.into());
        self
    }

    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.map.insert(key.into(), value.into());
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }

    pub fn with_core_keys(key: &str, pass: &str, runtime_key: &str) -> Self {
        Self::new()
            .set("key", key)
            .set("crypto_key", key)
            .set("pass", pass)
            .set("bind_key", pass)
            .set("runtimekey", runtime_key)
            .set("runtime_key", runtime_key)
    }
}

/// Render `{{name}}` placeholders in `template`.
///
/// Unknown placeholders are left untouched so the caller can detect leftovers.
pub fn render_template(template: &str, vars: &Vars) -> String {
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        // `{{name}}`
        if bytes[i..].starts_with(b"{{") {
            if let Some(rel_end) = template[i + 2..].find("}}") {
                let name = template[i + 2..i + 2 + rel_end].trim();
                if let Some(v) = vars.get(name) {
                    out.push_str(v);
                } else {
                    out.push_str(&template[i..i + 2 + rel_end + 2]);
                }
                i = i + 2 + rel_end + 2;
                continue;
            }
        }
        // Advance one UTF-8 char.
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Find leftover `{{...}}` placeholders for validation.
pub fn find_unresolved_placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            let name = after[..end].trim();
            if !name.is_empty() && !name.contains('\n') {
                found.push(format!("{{{{{name}}}}}"));
            }
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_braces_placeholders() {
        let vars = Vars::with_core_keys("KEYKEYKEYKEYKEYK", "PASSPASSPASSPASS", "RTKEY")
            .set("bind_key", "BINDBINDBINDBIND")
            .set("globalCode", "// global");
        let tpl = "k={{key}} b={{bind_key}} r={{runtimekey}} g={{globalCode}}";
        let out = render_template(tpl, &vars);
        assert_eq!(
            out,
            "k=KEYKEYKEYKEYKEYK b=BINDBINDBINDBIND r=RTKEY g=// global"
        );
        assert!(find_unresolved_placeholders(&out).is_empty());
    }

    #[test]
    fn unknown_placeholders_are_left_alone() {
        let vars = Vars::new().set("key", "K");
        assert_eq!(render_template("{{key}} {{other}}", &vars), "K {{other}}");
        assert_eq!(
            find_unresolved_placeholders("K {{other}}"),
            vec!["{{other}}"]
        );
    }

    #[test]
    fn utf8_boundary_safe() {
        let vars = Vars::new().set("k", "值");
        assert_eq!(render_template("中文{{k}}尾", &vars), "中文值尾");
    }
}
