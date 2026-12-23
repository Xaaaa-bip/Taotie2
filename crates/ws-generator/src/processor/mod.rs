//! Post-generation processors (obfuscation / escaping chain) for the self-developed JSP payload:
//! - `jsp_none` / `jsp_escapes`
//! - `jsp_unicode` / `jsp_escapes_*`

pub mod jsp;
pub mod jsp_obfuscate;

pub use jsp::{JspEscapesProcessor, JspNoneProcessor};
pub use jsp_obfuscate::{
    convert_jsp_to_jspx_plain, JspEscapesVariantProcessor, JspUnicodeProcessor,
};

use std::sync::{Arc, OnceLock};

use ws_core::{Result, WsError};

pub trait ShellProcessor: Send + Sync {
    fn id(&self) -> &'static str;
    /// File extensions this processor applies to (`*` = all).
    fn extensions(&self) -> &'static [&'static str];
    fn process(&self, input: &[u8], extension: &str) -> Result<Vec<u8>>;
}

pub(super) fn err(msg: impl Into<String>) -> WsError {
    WsError::Generator(msg.into())
}

// ---------------------------------------------------------------------------
// none / language-specific no-op
// ---------------------------------------------------------------------------

pub struct NoneProcessor;

impl ShellProcessor for NoneProcessor {
    fn id(&self) -> &'static str {
        "none"
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["*"]
    }
    fn process(&self, input: &[u8], _extension: &str) -> Result<Vec<u8>> {
        Ok(input.to_vec())
    }
}

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

fn all_processors() -> &'static [Arc<dyn ShellProcessor>] {
    static PROCESSORS: OnceLock<Vec<Arc<dyn ShellProcessor>>> = OnceLock::new();
    PROCESSORS.get_or_init(|| {
        vec![
            Arc::new(NoneProcessor),
            Arc::new(JspEscapesProcessor),
            Arc::new(JspNoneProcessor),
            Arc::new(JspUnicodeProcessor),
            Arc::new(JspEscapesVariantProcessor::unicode()),
            Arc::new(JspEscapesVariantProcessor::decimal()),
            Arc::new(JspEscapesVariantProcessor::hex()),
            Arc::new(JspEscapesVariantProcessor::xml_label()),
            Arc::new(JspEscapesVariantProcessor::random()),
            Arc::new(JspEscapesVariantProcessor::random_double()),
        ]
    })
}

pub fn processor_names() -> &'static [&'static str] {
    &[
        "none",
        "jsp_escapes",
        "jsp_none",
        "jsp_unicode",
        "jsp_escapes_unicode",
        "jsp_escapes_decimal",
        "jsp_escapes_hex",
        "jsp_escapes_xml_label",
        "jsp_escapes_random",
        "jsp_escapes_random_double",
    ]
}

fn matches_ext(p: &dyn ShellProcessor, ext: &str) -> bool {
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    p.extensions()
        .iter()
        .any(|e| *e == "*" || e.eq_ignore_ascii_case(&ext))
}

/// Resolve a processor by name; empty / `auto` / `none` resolves to `NoneProcessor`.
pub fn find_processor(name: &str, _extension: &str) -> Option<Arc<dyn ShellProcessor>> {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() || n == "auto" || n == "none" || n == "null" {
        return Some(Arc::new(NoneProcessor));
    }
    all_processors().iter().find(|p| p.id() == n).cloned()
}

/// All processors registered for a given file extension.
pub fn processors_for_extension(extension: &str) -> Vec<Arc<dyn ShellProcessor>> {
    all_processors()
        .iter()
        .filter(|p| matches_ext(p.as_ref(), extension))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_and_registry() {
        let p = find_processor("none", "jsp").unwrap();
        assert_eq!(p.id(), "none");
        for name in processor_names() {
            let p = find_processor(name, "jsp").unwrap();
            assert_eq!(p.id(), *name, "processor lookup mismatch for {name}");
        }
        assert!(find_processor("bogus", "jsp").is_none());
        let jsp = processors_for_extension("jsp");
        assert!(!jsp.is_empty());
        assert!(jsp.iter().all(|p| p.extensions().contains(&"jsp")
            || p.extensions().contains(&"jspx")
            || p.extensions().contains(&"*")));
    }
}
