//! Binary placeholder patching for self-developed templates:
//! - Java `.class`: parse the Constant Pool and replace Utf8 entries in place.
//! - Text templates: plain UTF-8 replacement.

pub mod java;

pub use java::{patch_java_class_utf8, patch_java_class_utf8_resize};

use ws_core::WsError;

pub(super) fn err(msg: impl Into<String>) -> WsError {
    WsError::Generator(msg.into())
}

/// Patch arbitrary text-like bytes (UTF-8); non-UTF-8 input is returned unchanged.
pub fn patch_text_bytes(buf: &[u8], replacements: &[(&str, &str)]) -> Result<Vec<u8>, WsError> {
    match std::str::from_utf8(buf) {
        Ok(text) => Ok(patch_text(text, replacements).into_bytes()),
        Err(_) => Ok(buf.to_vec()),
    }
}

fn patch_text(text: &str, replacements: &[(&str, &str)]) -> String {
    let mut out = text.to_string();
    for (placeholder, replacement) in replacements {
        if placeholder.is_empty() {
            continue;
        }
        out = out.replace(placeholder, replacement);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_class(utf8_entries: &[&str]) -> Vec<u8> {
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 0x34];
        let cp_count = (utf8_entries.len() + 1) as u16;
        out.extend_from_slice(&cp_count.to_be_bytes());
        for e in utf8_entries {
            out.push(1u8);
            out.extend_from_slice(&(e.len() as u16).to_be_bytes());
            out.extend_from_slice(e.as_bytes());
        }
        out
    }

    #[test]
    fn java_patch_replaces_exact_and_substring() {
        let mut cls = build_class(&[
            "wsnext-bind-key!",
            "hello wsnext-bind-key!!",
            "689d8c242be5f6f0",
        ]);
        let n = patch_java_class_utf8(
            &mut cls,
            &[
                ("wsnext-bind-key!", "0123456789abcdef"),
                ("689d8c242be5f6f0", "fedcba9876543210"),
            ],
        )
        .unwrap();
        assert_eq!(n, 3);
        assert!(cls.windows(16).any(|w| w == b"0123456789abcdef"));
        assert!(cls.windows(16).any(|w| w == b"fedcba9876543210"));
        assert!(!cls.windows(16).any(|w| w == b"wsnext-bind-key!"));
    }

    #[test]
    fn java_patch_rejects_too_long_and_pads_short() {
        let mut cls = build_class(&["wsnext-bind-key!"]);
        assert!(
            patch_java_class_utf8(&mut cls, &[("wsnext-bind-key!", "0123456789abcdefX")]).is_err()
        );

        let mut cls = build_class(&["wsnext-bind-key!"]);
        assert_eq!(
            patch_java_class_utf8(&mut cls, &[("wsnext-bind-key!", "short")]).unwrap(),
            1
        );
        let tail = &cls[cls.len() - 16..];
        assert_eq!(&tail[..5], b"short");
        assert_eq!(&tail[5..], b"           ");
    }

    #[test]
    fn java_patch_resize_grows_and_shrinks_utf8_entries() {
        let cls = build_class(&[
            "placeholder-a",
            "keep",
            "glutton-runtime-key",
            "placeholder-b",
        ]);
        let (out, n) = patch_java_class_utf8_resize(
            &cls,
            &[
                ("placeholder-a", "a-much-longer-replacement-value"),
                ("glutton-runtime-key", "rk"),
            ],
        )
        .unwrap();
        assert_eq!(n, 2);
        assert!(out.starts_with(&[0xCA, 0xFE, 0xBA, 0xBE]));
        let tail = &out[out.len() - 13..];
        assert_eq!(tail, b"placeholder-b");
        assert!(out
            .windows(31)
            .any(|w| w == b"a-much-longer-replacement-value"));
        assert!(!out.windows(19).any(|w| w == b"glutton-runtime-key"));
        assert!(out.windows(2).any(|w| w == b"rk"));
    }

    #[test]
    fn java_patch_rejects_non_class() {
        let mut bad = b"MZ\x90\x00".to_vec();
        assert!(patch_java_class_utf8(&mut bad, &[("a", "b")]).is_err());
    }
}
