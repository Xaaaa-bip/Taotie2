//! ws-traffic: traffic encoding layer (`TrafficCodec` trait + composable chain primitives),
//! built-in chain presets, and C2 profile envelopes.

pub mod c2profile;
pub mod chain;
pub mod chain_codec;
pub mod context;
pub mod registry;

pub mod traffic {
    pub use crate::chain::{pngpixels_decode, pngpixels_encode, xor_cycle};
    pub use crate::chain_codec::ChainCodec;
    pub use crate::context::{CodecContext, TrafficCodec};
    pub use crate::registry::{
        codec_chain_spec, codec_names, find_codec, java_chain_preset_names, normalize_codec_name,
    };
}

pub use c2profile::{
    C2Profile, C2ProfileContext, C2RequestParts, ProfileCodec, RequestCarrier, RequestCarrierKind,
    ResolvedChainKeys, ResponseChannelKind,
};
pub use chain::{
    apply_decode, apply_encode, format_chain, java_url_decode_bytes, java_url_encode_bytes,
    normalize_aes128_key, normalize_aes256_iv, normalize_aes256_key, normalize_xor_key,
    parse_chain, pngpixels_decode, pngpixels_encode, rc4_apply, xor_cycle, ChainKeys, ChainStep,
};
pub use chain_codec::ChainCodec;
pub use context::{CodecContext, TrafficCodec};
pub use registry::{
    codec_chain_spec, codec_names, find_codec, java_chain_preset_names, normalize_codec_name,
};

/// Per-payload 4-byte WSNP frame magic derived from the resolved bind key.
/// Payload loaders compare against these bytes instead of a fixed "WSN1" marker.
pub fn payload_frame_magic(bind_key: &str) -> [u8; 4] {
    let key = if bind_key.is_empty() {
        "wsnext-bind-key!"
    } else {
        bind_key
    };
    let mut h: u32 = 2_166_136_261;
    for b in key.as_bytes() {
        h ^= *b as u32;
        h = h.wrapping_mul(16_777_619);
    }
    h ^= h >> 16;
    if h == 0 {
        h = 0x5A17_C3E9;
    }
    h.to_be_bytes()
}

/// Derive a valid C# WebMethod identifier from a bind key for ASMX/SOAP payloads.
/// Keeps ASCII letters/digits/underscore, replaces other characters with `_`,
/// prefixes `_` if it starts with a digit, and falls back to `wsnext`.
/// Identifiers that would expose a product signature (`wsnext`) are replaced with a
/// deterministic hash-based name so the payload carries no signature string.
pub fn soap_method_name(bind_key: &str) -> String {
    let mut out = String::new();
    for ch in bind_key.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    while out.ends_with('_') && out.len() > 1 {
        out.pop();
    }
    if out.is_empty() {
        return "wsnext".to_string();
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    if out.to_ascii_lowercase().contains("wsnext") {
        let digest = ws_core::blockcipher::md5_hex(bind_key.trim().as_bytes());
        return format!("op_{}", &digest[..10]);
    }
    const RESERVED: &[&str] = &[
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
        "Serve",
        "ServeSoap",
        "Core",
        "Dispatch",
    ];
    if RESERVED.contains(&out.as_str()) {
        out.push_str("_op");
    }
    out
}
