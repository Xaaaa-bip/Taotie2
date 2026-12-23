use std::sync::{Arc, OnceLock};

use crate::chain::parse_chain;
use crate::chain_codec::ChainCodec;
use crate::context::TrafficCodec;

const PRESETS: &[(&str, &str)] = &[
    ("json", "xor->gzip->base64->json"),
    ("xor", "xor"),
    ("xor_png", "pngpixels"),
    ("xor_png_json", "pngpixels->base64->datauri->json"),
    ("xor_png_raw", "pngpixels->base64->datauri->form"),
    ("xor_png_xml", "pngpixels->base64->datauri->xml"),
    ("base64", "base64"),
    ("hex", "hex"),
    ("url", "url"),
    ("gzip", "gzip"),
    ("rc4", "rc4"),
    ("aes128", "aes128"),
    ("aes256", "aes256"),
    ("pngidat", "pngidat"),
    ("gifdata", "gifdata"),
    ("pdfstream", "pdfstream"),
];

const CODEC_NAMES: &[&str] = &[
    "json",
    "xor",
    "xor_png",
    "xor_png_json",
    "xor_png_raw",
    "xor_png_xml",
    "base64",
    "hex",
    "url",
    "gzip",
    "rc4",
    "aes128",
    "aes256",
    "pngidat",
    "gifdata",
    "pdfstream",
];

pub fn normalize_codec_name(name: &str) -> String {
    name.trim()
        .to_ascii_lowercase()
        .replace(['-', ' '], "_")
        .trim_matches('_')
        .to_string()
}

fn all_codecs() -> &'static [Arc<dyn TrafficCodec>] {
    static CODECS: OnceLock<Vec<Arc<dyn TrafficCodec>>> = OnceLock::new();
    CODECS.get_or_init(|| {
        PRESETS
            .iter()
            .map(|&(id, spec)| {
                let steps =
                    parse_chain(spec).unwrap_or_else(|e| panic!("invalid preset {id}: {e}"));
                let codec: Arc<dyn TrafficCodec> = Arc::new(ChainCodec::new(id, steps));
                codec
            })
            .collect()
    })
}

fn canonical_name(normalized: &str) -> Option<&'static str> {
    match normalized {
        "json" => Some("json"),
        "xor" => Some("xor"),
        "xor_png" | "xorpng" => Some("xor_png"),
        "xor_png_json" | "xorpngjson" => Some("xor_png_json"),
        "xor_png_raw" | "xorpngraw" => Some("xor_png_raw"),
        "xor_png_xml" | "xorpngxml" | "soap" => Some("xor_png_xml"),
        "base64" => Some("base64"),
        "hex" => Some("hex"),
        "url" | "urlencode" => Some("url"),
        "gzip" | "gz" => Some("gzip"),
        "rc4" => Some("rc4"),
        "aes128" => Some("aes128"),
        "aes256" => Some("aes256"),
        "pngidat" | "png_idat" | "png" => Some("pngidat"),
        "gifdata" | "gif" => Some("gifdata"),
        "pdfstream" | "pdf" => Some("pdfstream"),
        _ => None,
    }
}

/// Find a built-in chain preset codec by name (case-insensitive, `-`/`_` tolerant with aliases).
pub fn find_codec(name: &str) -> Option<Arc<dyn TrafficCodec>> {
    let n = normalize_codec_name(name);
    let want = canonical_name(&n)?;
    all_codecs().iter().find(|c| c.id() == want).cloned()
}

/// Resolve a built-in preset codec name (or alias) to its chain-spec string,
/// e.g. `json` -> `xor->gzip->base64->json`, `xor` -> `xor`.
pub fn codec_chain_spec(name: &str) -> Option<&'static str> {
    let n = normalize_codec_name(name);
    let want = canonical_name(&n)?;
    PRESETS
        .iter()
        .find(|(id, _)| *id == want)
        .map(|(_, spec)| *spec)
}

/// Built-in preset names whose steps are supported by the self-developed Java
/// payload generator (`wsnext_c2` inline snippets). Image/PDF container primitives (`pngpixels`,
/// `pngidat`, `gifdata`, `pdfstream`) are intentionally excluded.
pub fn java_chain_preset_names() -> &'static [&'static str] {
    &[
        "xor", "json", "base64", "hex", "url", "gzip", "rc4", "aes128", "aes256",
    ]
}

pub fn codec_names() -> &'static [&'static str] {
    CODEC_NAMES
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use ws_core::encoding::b64_encode;

    use crate::chain::pngpixels_encode;
    use crate::context::CodecContext;

    fn ctx() -> CodecContext {
        CodecContext::new(b"689d8c242be5f6f0".to_vec(), "689d8c242be5f6f0")
    }

    fn sample() -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..257u32 {
            v.push((i * 37 % 251) as u8);
        }
        v
    }

    #[test]
    fn xor_codec_roundtrip() {
        let c = find_codec("xor").unwrap();
        let data = sample();
        let enc = c.encode(&ctx(), &data).unwrap();
        assert_ne!(enc, data);
        assert_eq!(c.decode(&ctx(), &enc).unwrap(), data);
        // Short keys are md5-expanded (Godzilla rule) and the XOR schedule starts at key[1].
        let one = CodecContext::new(b"k".to_vec(), "");
        let key = crate::chain::normalize_xor_key(b"k");
        let expected: Vec<u8> = [0x00u8, 0x01]
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ key[(i + 1) % key.len()])
            .collect();
        assert_eq!(c.encode(&one, &[0x00, 0x01]).unwrap(), expected);
    }

    #[test]
    fn empty_key_fails() {
        let bad = CodecContext::new(Vec::<u8>::new(), "bind");
        for name in ["xor", "json", "rc4", "aes128", "aes256", "xor_png"] {
            let c = find_codec(name).unwrap();
            assert!(
                c.encode(&bad, b"x").is_err(),
                "{name} should reject empty key"
            );
        }
    }

    #[test]
    fn xor_png_roundtrip() {
        let c = find_codec("xor_png").unwrap();
        for data in [b"".to_vec(), b"a".to_vec(), sample()] {
            let enc = c.encode(&ctx(), &data).unwrap();
            assert_eq!(&enc[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(c.decode(&ctx(), &enc).unwrap(), data);
        }
    }

    #[test]
    fn json_codec_roundtrip_and_shape() {
        let c = find_codec("json").unwrap();
        let data = sample();
        let enc = c.encode(&ctx(), &data).unwrap();
        let v: Value = serde_json::from_slice(&enc).unwrap();
        let s = v["689d8c242be5f6f0"].as_str().unwrap();
        assert!(s.len() > 100);
        assert_eq!(c.decode(&ctx(), &enc).unwrap(), data);
    }

    #[test]
    fn xor_png_json_roundtrip() {
        let c = find_codec("xor_png_json").unwrap();
        let data = sample();
        let enc = c.encode(&ctx(), &data).unwrap();
        let v: Value = serde_json::from_slice(&enc).unwrap();
        assert!(v["689d8c242be5f6f0"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert_eq!(c.decode(&ctx(), &enc).unwrap(), data);
    }

    #[test]
    fn xor_png_raw_roundtrip() {
        let c = find_codec("xor_png_raw").unwrap();
        let data = sample();
        let enc = c.encode(&ctx(), &data).unwrap();
        let text = String::from_utf8(enc.clone()).unwrap();
        assert!(text.starts_with("689d8c242be5f6f0=data%3Aimage%2Fpng%3Bbase64%2C"));
        assert_eq!(c.decode(&ctx(), &enc).unwrap(), data);
        // Raw (not form-encoded) response should also decode.
        let raw = format!(
            "data:image/png;base64,{}",
            b64_encode(&pngpixels_encode(&data, &ctx().key).unwrap())
        );
        assert_eq!(c.decode(&ctx(), raw.as_bytes()).unwrap(), data);
    }

    #[test]
    fn xor_png_xml_roundtrip() {
        let c = find_codec("soap").unwrap();
        assert_eq!(c.id(), "xor_png_xml");
        let data = sample();
        let enc = c.encode(&ctx(), &data).unwrap();
        let text = String::from_utf8(enc.clone()).unwrap();
        assert!(text.contains("<689d8c242be5f6f0></689d8c242be5f6f0>"));
        assert!(text.contains("data:image/png;base64,"));
        assert_eq!(text.matches("data:image/png;base64,").count(), 1);
        assert_eq!(c.decode(&ctx(), &enc).unwrap(), data);
    }

    #[test]
    fn all_presets_roundtrip() {
        let c = ctx();
        let data = sample();
        for name in codec_names() {
            let codec = find_codec(name).unwrap_or_else(|| panic!("missing codec {name}"));
            let enc = codec.encode(&c, &data).unwrap();
            let dec = codec.decode(&c, &enc).unwrap();
            assert_eq!(dec, data, "preset {name} roundtrip failed");
        }
    }

    #[test]
    fn registry_names_and_removed_legacy_codecs() {
        assert_eq!(codec_names().len(), PRESETS.len());
        for name in codec_names() {
            assert!(find_codec(name).is_some(), "missing codec {name}");
        }
        assert!(find_codec("nope").is_none());
        assert!(find_codec("java_aes_base64").is_none());
        assert!(find_codec("php_xor_base64").is_none());
        assert_eq!(find_codec("XOR-PNG").unwrap().id(), "xor_png");
        assert_eq!(find_codec("xorpngjson").unwrap().id(), "xor_png_json");
        assert_eq!(find_codec("xorpngraw").unwrap().id(), "xor_png_raw");
        assert_eq!(find_codec("gz").unwrap().id(), "gzip");
    }
}
