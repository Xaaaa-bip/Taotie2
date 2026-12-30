//! Text encoding helpers (UTF-8 / GBK / GB2312 / auto) and base64 wrappers.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;

use crate::model::TextEncoding;
use crate::{Result, WsError};

pub fn b64_encode(data: &[u8]) -> String {
    STANDARD.encode(data)
}

pub fn b64_decode(text: &str) -> Result<Vec<u8>> {
    STANDARD
        .decode(text.trim())
        .map_err(|e| WsError::Encoding(format!("invalid base64: {e}")))
}

pub fn b64_url_encode(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

/// Parse a base64 alphabet prefix out of an arbitrary text, e.g. a data URI or XML body.
pub fn take_base64_from(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut end = 0usize;
    for (i, b) in bytes.iter().enumerate() {
        let ok = b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'-' | b'_');
        if ok {
            end = i + 1;
        } else if end > 0 {
            break;
        }
    }
    &text[..end]
}

/// Strip a UTF-8 BOM if present.
pub fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

/// Decode bytes into text according to the requested encoding.
/// `Auto`: BOM detection -> strict UTF-8 -> GBK fallback.
pub fn decode_text(bytes: &[u8], encoding: TextEncoding) -> String {
    match encoding {
        TextEncoding::Utf8 => String::from_utf8_lossy(strip_utf8_bom(bytes)).into_owned(),
        TextEncoding::Gbk | TextEncoding::Gb2312 => {
            let (cow, _, _) = encoding_rs::GBK.decode(bytes);
            cow.into_owned()
        }
        TextEncoding::Auto => {
            if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
                return String::from_utf8_lossy(&bytes[3..]).into_owned();
            }
            if bytes.starts_with(&[0xFF, 0xFE]) {
                let (cow, _, _) = encoding_rs::UTF_16LE.decode(&bytes[2..]);
                return cow.into_owned();
            }
            if bytes.starts_with(&[0xFE, 0xFF]) {
                let (cow, _, _) = encoding_rs::UTF_16BE.decode(&bytes[2..]);
                return cow.into_owned();
            }
            match std::str::from_utf8(bytes) {
                Ok(s) => s.to_string(),
                Err(_) => {
                    let (cow, _, _) = encoding_rs::GBK.decode(bytes);
                    cow.into_owned()
                }
            }
        }
    }
}

/// Decide whether raw file bytes look like text, and which concrete encoding fits.
/// Returns `None` for binary data (NUL bytes / excessive control characters /
/// invalid GBK when `Auto` is requested).
pub fn sniff_text_encoding(bytes: &[u8], preferred: TextEncoding) -> Option<TextEncoding> {
    if bytes.is_empty() {
        return Some(if preferred == TextEncoding::Auto {
            TextEncoding::Utf8
        } else {
            preferred
        });
    }
    // UTF-16 BOM text contains NUL bytes for ASCII characters; detect it before the
    // binary NUL/control-char heuristics. `decode_text(Auto)` already strips the BOM.
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, had_errors) = if bytes.starts_with(&[0xFF, 0xFE]) {
            encoding_rs::UTF_16LE.decode(&bytes[2..])
        } else {
            encoding_rs::UTF_16BE.decode(&bytes[2..])
        };
        let text = cow.into_owned();
        let total = text.chars().count();
        let ctrl = text
            .chars()
            .filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            .count();
        if !had_errors && !text.contains('\u{FFFD}') && (total == 0 || ctrl * 100 <= total) {
            return Some(TextEncoding::Auto);
        }
        return None;
    }
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.contains(&0) {
        return None;
    }
    let ctrl = sample
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c))
        .count();
    if ctrl * 100 > sample.len() {
        return None;
    }
    match preferred {
        TextEncoding::Utf8 => {
            if std::str::from_utf8(strip_utf8_bom(bytes)).is_ok() {
                Some(TextEncoding::Utf8)
            } else {
                None
            }
        }
        TextEncoding::Gbk | TextEncoding::Gb2312 => Some(preferred),
        TextEncoding::Auto => {
            if std::str::from_utf8(bytes).is_ok() {
                Some(TextEncoding::Utf8)
            } else {
                let (cow, _, had_errors) = encoding_rs::GBK.decode(bytes);
                if !had_errors && !cow.contains('\u{FFFD}') {
                    Some(TextEncoding::Gbk)
                } else {
                    None
                }
            }
        }
    }
}

/// Encode text into bytes using the requested encoding (`Auto` = UTF-8).
pub fn encode_text(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 | TextEncoding::Auto => text.as_bytes().to_vec(),
        TextEncoding::Gbk | TextEncoding::Gb2312 => {
            let (cow, _, _) = encoding_rs::GBK.encode(text);
            cow.into_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip() {
        let data = b"\x00\x01\x02hello\xff";
        let enc = b64_encode(data);
        assert_eq!(b64_decode(&enc).unwrap(), data);
        assert!(b64_decode("!!!not-base64!!!").is_err());
    }

    #[test]
    fn take_base64_stops_at_delimiter() {
        assert_eq!(take_base64_from("QUJD</x>"), "QUJD");
        assert_eq!(take_base64_from("YWJjZA==</x>"), "YWJjZA==");
        assert_eq!(take_base64_from("data:xxx"), "data");
    }

    #[test]
    fn utf16_bom_text_is_not_binary() {
        let text = "hello 中文\r\nline2";
        let mut le = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(
            sniff_text_encoding(&le, TextEncoding::Auto),
            Some(TextEncoding::Auto)
        );
        assert_eq!(decode_text(&le, TextEncoding::Auto), text);
        let mut be = vec![0xFE, 0xFF];
        for u in text.encode_utf16() {
            be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(
            sniff_text_encoding(&be, TextEncoding::Auto),
            Some(TextEncoding::Auto)
        );
        assert_eq!(decode_text(&be, TextEncoding::Auto), text);
        // Genuine binary data is still rejected.
        assert!(sniff_text_encoding(&[0x4d, 0x5a, 0x00, 0x01, 0x02], TextEncoding::Auto).is_none());
    }

    #[test]
    fn gbk_roundtrip() {
        let s = "中文测试";
        let bytes = encode_text(s, TextEncoding::Gbk);
        assert_ne!(bytes, s.as_bytes());
        assert_eq!(decode_text(&bytes, TextEncoding::Gbk), s);
        assert_eq!(decode_text(&bytes, TextEncoding::Auto), s);
    }

    #[test]
    fn utf8_bom() {
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend_from_slice("abc".as_bytes());
        assert_eq!(decode_text(&b, TextEncoding::Auto), "abc");
        assert_eq!(strip_utf8_bom(&b), b"abc");
    }
}
