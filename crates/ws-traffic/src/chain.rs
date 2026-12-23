//! Encryption / steganography chain steps shared by C2 profiles and built-in presets:
//! `raw`, `base64`, `hex`, `url`, `xor`, `rc4`, `aes128`, `aes256`, `gzip`, `json`,
//! `pngpixels`, `pngidat`, `gifdata`, `pdfstream`, `datauri`, `form`, `xml`.

use std::collections::HashMap;
use std::io::{Read, Write};

use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::{GzEncoder, ZlibEncoder};
use flate2::Compression;
use serde_json::Value;

use ws_core::blockcipher::{
    aes_cbc_decrypt, aes_cbc_encrypt, aes_ecb_decrypt, aes_ecb_encrypt, md5_hex,
};
use ws_core::encoding::{b64_decode, b64_encode, decode_text, take_base64_from};
use ws_core::model::TextEncoding;
use ws_core::{Result, WsError};

pub const DEFAULT_BIND_KEY: &str = "wsnext-bind-key!";
pub const DATA_URI_PNG_PREFIX: &str = "data:image/png;base64,";
const PNG_PIXEL_SUFFIX: [u8; 3] = [0xFF, 0x88, 0x00];
const PNG_PIXEL_WIDTH: usize = 64;

fn err(msg: impl Into<String>) -> WsError {
    WsError::Codec(msg.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainStep {
    Raw,
    Base64,
    Hex,
    Url,
    Xor,
    Rc4,
    Aes128,
    Aes256,
    Gzip,
    Json,
    PngPixels,
    PngIdat,
    GifData,
    PdfStream,
    DataUri,
    Form,
    Xml,
}

impl ChainStep {
    /// Canonical step name used in `a->b->c` chain specs.
    pub fn as_str(self) -> &'static str {
        match self {
            ChainStep::Raw => "raw",
            ChainStep::Base64 => "base64",
            ChainStep::Hex => "hex",
            ChainStep::Url => "url",
            ChainStep::Xor => "xor",
            ChainStep::Rc4 => "rc4",
            ChainStep::Aes128 => "aes128",
            ChainStep::Aes256 => "aes256",
            ChainStep::Gzip => "gzip",
            ChainStep::Json => "json",
            ChainStep::PngPixels => "pngpixels",
            ChainStep::PngIdat => "pngidat",
            ChainStep::GifData => "gifdata",
            ChainStep::PdfStream => "pdfstream",
            ChainStep::DataUri => "datauri",
            ChainStep::Form => "form",
            ChainStep::Xml => "xml",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "raw" | "none" => Some(ChainStep::Raw),
            "base64" => Some(ChainStep::Base64),
            "hex" => Some(ChainStep::Hex),
            "url" | "urlencode" => Some(ChainStep::Url),
            "xor" => Some(ChainStep::Xor),
            "rc4" => Some(ChainStep::Rc4),
            "aes128" => Some(ChainStep::Aes128),
            "aes256" => Some(ChainStep::Aes256),
            "gzip" | "gz" => Some(ChainStep::Gzip),
            "json" => Some(ChainStep::Json),
            "pngpixels" | "png_pixels" | "pngpixel" => Some(ChainStep::PngPixels),
            "pngidat" | "png_idat" | "png" => Some(ChainStep::PngIdat),
            "gifdata" | "gif" => Some(ChainStep::GifData),
            "pdfstream" | "pdf" => Some(ChainStep::PdfStream),
            "datauri" => Some(ChainStep::DataUri),
            "form" => Some(ChainStep::Form),
            "xml" => Some(ChainStep::Xml),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ChainKeys {
    /// Raw bytes from profile `staticVars.xorKey`.
    pub xor_key: Vec<u8>,
    /// Raw bytes from profile `staticVars.rc4Key` (falls back to `xor_key` when empty).
    pub rc4_key: Vec<u8>,
    /// Raw bytes from profile `staticVars.aes128Key` (16 bytes).
    pub aes128_key: Vec<u8>,
    /// Raw bytes from profile `staticVars.aes256Key` (16 or 32 bytes).
    pub aes256_key: Vec<u8>,
    /// Raw bytes from profile `staticVars.aes256IV` (16 bytes).
    pub aes256_iv: Vec<u8>,
    /// Parameter / JSON / XML bind key (defaults to `"wsnext-bind-key!"` when empty).
    pub bind_key: String,
}

fn effective_bind_key(keys: &ChainKeys) -> &str {
    if keys.bind_key.is_empty() {
        DEFAULT_BIND_KEY
    } else {
        &keys.bind_key
    }
}

/// Parse `"aes128->hex"` style chain specs. Empty/`raw` yields a single `Raw` step.
pub fn parse_chain(spec: &str) -> Result<Vec<ChainStep>> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Ok(vec![ChainStep::Raw]);
    }
    let mut steps = Vec::new();
    for part in spec.split("->") {
        let step =
            ChainStep::parse(part).ok_or_else(|| err(format!("unsupported chain step: {part}")))?;
        steps.push(step);
    }
    Ok(steps)
}

/// Format a slice of chain steps back into an `a->b->c` chain spec string.
pub fn format_chain(steps: &[ChainStep]) -> String {
    if steps.is_empty() {
        return "raw".to_string();
    }
    steps
        .iter()
        .map(|step| step.as_str())
        .collect::<Vec<_>>()
        .join("->")
}

/// Apply `steps` in forward order (encoding direction).
pub fn apply_encode(steps: &[ChainStep], keys: &ChainKeys, data: &[u8]) -> Result<Vec<u8>> {
    let mut cur = data.to_vec();
    for step in steps {
        cur = step_encode(*step, keys, &cur)?;
    }
    Ok(cur)
}

/// Apply `steps` in reverse order (decoding direction).
pub fn apply_decode(steps: &[ChainStep], keys: &ChainKeys, data: &[u8]) -> Result<Vec<u8>> {
    let mut cur = data.to_vec();
    for step in steps.iter().rev() {
        cur = step_decode(*step, keys, &cur)?;
    }
    Ok(cur)
}

fn step_encode(step: ChainStep, keys: &ChainKeys, data: &[u8]) -> Result<Vec<u8>> {
    match step {
        ChainStep::Raw => Ok(data.to_vec()),
        ChainStep::Base64 => Ok(b64_encode(data).into_bytes()),
        ChainStep::Hex => Ok(hex::encode(data).into_bytes()),
        ChainStep::Url => Ok(java_url_encode_bytes(data)),
        ChainStep::Xor => {
            if keys.xor_key.is_empty() {
                return Err(err("xor chain key is empty"));
            }
            Ok(xor_cycle(&keys.xor_key, data))
        }
        ChainStep::Rc4 => {
            let key = if keys.rc4_key.is_empty() {
                &keys.xor_key
            } else {
                &keys.rc4_key
            };
            rc4_apply(key, data)
        }
        ChainStep::Aes128 => aes_ecb_encrypt(&keys.aes128_key, data),
        ChainStep::Aes256 => aes_cbc_encrypt(&keys.aes256_key, &keys.aes256_iv, data),
        ChainStep::Gzip => gzip_compress(data),
        ChainStep::Json => {
            let text =
                std::str::from_utf8(data).map_err(|e| err(format!("json expects UTF-8: {e}")))?;
            json_wrap(effective_bind_key(keys), text)
        }
        ChainStep::PngPixels => pngpixels_encode(data, &keys.xor_key),
        ChainStep::PngIdat => pngidat_encode(data),
        ChainStep::GifData => gifdata_encode(data),
        ChainStep::PdfStream => pdfstream_encode(data),
        ChainStep::DataUri => {
            let mut out = Vec::with_capacity(DATA_URI_PNG_PREFIX.len() + data.len());
            out.extend_from_slice(DATA_URI_PNG_PREFIX.as_bytes());
            out.extend_from_slice(data);
            Ok(out)
        }
        ChainStep::Form => {
            let text =
                std::str::from_utf8(data).map_err(|e| err(format!("form expects UTF-8: {e}")))?;
            Ok(form_wrap(effective_bind_key(keys), text))
        }
        ChainStep::Xml => {
            let text =
                std::str::from_utf8(data).map_err(|e| err(format!("xml expects UTF-8: {e}")))?;
            Ok(xml_wrap(effective_bind_key(keys), text))
        }
    }
}

fn step_decode(step: ChainStep, keys: &ChainKeys, data: &[u8]) -> Result<Vec<u8>> {
    match step {
        ChainStep::Raw => Ok(data.to_vec()),
        ChainStep::Base64 => {
            let clean: String = String::from_utf8_lossy(data)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            b64_decode(&clean)
        }
        ChainStep::Hex => {
            let clean: String = String::from_utf8_lossy(data)
                .chars()
                .filter(|c| c.is_ascii_hexdigit())
                .collect();
            hex::decode(clean).map_err(|e| err(format!("invalid hex: {e}")))
        }
        ChainStep::Url => Ok(java_url_decode_bytes(data)),
        ChainStep::Xor => step_encode(ChainStep::Xor, keys, data),
        ChainStep::Rc4 => step_encode(ChainStep::Rc4, keys, data),
        ChainStep::Aes128 => aes_ecb_decrypt(&keys.aes128_key, data),
        ChainStep::Aes256 => aes_cbc_decrypt(&keys.aes256_key, &keys.aes256_iv, data),
        ChainStep::Gzip => gzip_decompress(data),
        ChainStep::Json => Ok(json_unwrap(effective_bind_key(keys), data)?.into_bytes()),
        ChainStep::PngPixels => pngpixels_decode(data, &keys.xor_key),
        ChainStep::PngIdat => pngidat_decode(data),
        ChainStep::GifData => gifdata_decode(data),
        ChainStep::PdfStream => pdfstream_decode(data),
        ChainStep::DataUri => Ok(data
            .strip_prefix(DATA_URI_PNG_PREFIX.as_bytes())
            .unwrap_or(data)
            .to_vec()),
        ChainStep::Form => Ok(form_unwrap(effective_bind_key(keys), data).into_bytes()),
        ChainStep::Xml => xml_unwrap(data),
    }
}

// ---------------------------------------------------------------------------
// XOR / RC4 / Gzip / Envelope helpers
// ---------------------------------------------------------------------------

/// Godzilla-compatible key derivation: short XOR keys are expanded to `md5_hex(key)` bytes.
pub fn normalize_xor_key(key: &[u8]) -> Vec<u8> {
    if !key.is_empty() && key.len() < 16 {
        md5_hex(key).into_bytes()
    } else {
        key.to_vec()
    }
}

/// Godzilla-compatible key derivation: non-16-byte AES-128 keys become the first 16
/// ASCII characters of `md5_hex(key)`.
pub fn normalize_aes128_key(key: &[u8]) -> Vec<u8> {
    if !key.is_empty() && key.len() != 16 {
        md5_hex(key).into_bytes()[..16].to_vec()
    } else {
        key.to_vec()
    }
}

/// Godzilla-compatible key derivation: non-32-byte AES-256 keys become `md5_hex(key)` bytes.
pub fn normalize_aes256_key(key: &[u8]) -> Vec<u8> {
    if !key.is_empty() && key.len() != 32 {
        md5_hex(key).into_bytes()
    } else {
        key.to_vec()
    }
}

/// Godzilla-compatible IV derivation: non-16-byte IVs become the first 16 ASCII
/// characters of `md5_hex(iv)`.
pub fn normalize_aes256_iv(iv: &[u8]) -> Vec<u8> {
    if !iv.is_empty() && iv.len() != 16 {
        md5_hex(iv).into_bytes()[..16].to_vec()
    } else {
        iv.to_vec()
    }
}

/// XOR `data` with `key` cycling over the key bytes.
///
/// Godzilla compatibility: the key index starts at 1 (`key[(i + 1) % len]`), matching
/// `data[i-1] ^= key[i % keyLen]` in Godzilla's JSP/client implementations.
pub fn xor_cycle(key: &[u8], data: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    data.iter()
        .enumerate()
        .map(|(i, b)| b ^ key[(i + 1) % key.len()])
        .collect()
}

/// Standard RC4 (KSA + PRGA). Symmetric for encrypt and decrypt.
pub fn rc4_apply(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if key.is_empty() {
        return Err(err("rc4 chain key is empty"));
    }
    let mut s = [0u8; 256];
    for (i, v) in s.iter_mut().enumerate() {
        *v = i as u8;
    }
    let mut j: u8 = 0;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let mut i: u8 = 0;
    j = 0;
    let mut out = Vec::with_capacity(data.len());
    for &b in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        let k = s[s[i as usize].wrapping_add(s[j as usize]) as usize];
        out.push(b ^ k);
    }
    Ok(out)
}

fn gzip_compress(data: &[u8]) -> Result<Vec<u8>> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data)
        .map_err(|e| err(format!("gzip compress failed: {e}")))?;
    enc.finish()
        .map_err(|e| err(format!("gzip compress failed: {e}")))
}

fn gzip_decompress(data: &[u8]) -> Result<Vec<u8>> {
    let mut dec = GzDecoder::new(data);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)
        .map_err(|e| err(format!("gzip decompress failed: {e}")))?;
    Ok(out)
}

pub fn form_urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        let keep = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn form_urldecode(s: &str) -> String {
    // Keep '+' as-is: form_urlencode encodes '+' as %2B, and raw base64 payloads may contain '+'.
    String::from_utf8_lossy(&url_decode_bytes(s.as_bytes())).into_owned()
}

fn form_wrap(bind_key: &str, value: &str) -> Vec<u8> {
    form_urlencode(bind_key)
        .bytes()
        .chain(std::iter::once(b'='))
        .chain(form_urlencode(value).bytes())
        .collect()
}

fn form_unwrap(bind_key: &str, data: &[u8]) -> String {
    let text = decode_text(data, TextEncoding::Auto);
    let trimmed = text.trim();
    if let Some((k, v)) = trimmed.split_once('=') {
        if form_urldecode(k) == bind_key {
            return form_urldecode(v);
        }
        // Avoid splitting raw un-encoded data URIs or base64 strings on trailing '=' padding.
        if !trimmed.starts_with("data:")
            && !k.contains(':')
            && !k.contains(',')
            && !v.is_empty()
            && !v.starts_with('=')
        {
            return form_urldecode(v);
        }
    }
    form_urldecode(trimmed)
}

fn json_wrap(bind_key: &str, value: &str) -> Result<Vec<u8>> {
    let mut map = serde_json::Map::new();
    map.insert(bind_key.to_string(), Value::String(value.to_string()));
    Ok(serde_json::to_vec(&Value::Object(map))?)
}

fn json_unwrap(bind_key: &str, data: &[u8]) -> Result<String> {
    let v: Value =
        serde_json::from_slice(data).map_err(|e| err(format!("json decode failed: {e}")))?;
    let s = v
        .get(bind_key)
        .and_then(|x| x.as_str())
        .ok_or_else(|| err(format!("json target key not found: {bind_key}")))?;
    Ok(s.to_string())
}

fn xml_wrap(bind_key: &str, text: &str) -> Vec<u8> {
    let b64 = text.strip_prefix(DATA_URI_PNG_PREFIX).unwrap_or(text);
    // Keep an empty first `<bind></bind>` element so legacy loaders matching the second tag work.
    format!(
        "<soap:Envelope xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" \
         xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\">\n  \
         <soap:Body>\n    \
         <{bind_key} xmlns=\"http://tempuri.org/\">\n    \
         <{bind_key}></{bind_key}>\n      \
         <{bind_key}>{DATA_URI_PNG_PREFIX}{b64}</{bind_key}>\n  \
         </soap:Body>\n</soap:Envelope>"
    )
    .into_bytes()
}

fn xml_unwrap(data: &[u8]) -> Result<Vec<u8>> {
    let text = decode_text(data, TextEncoding::Auto);
    let start = text
        .find(DATA_URI_PNG_PREFIX)
        .ok_or_else(|| err("xml missing data uri prefix"))?
        + DATA_URI_PNG_PREFIX.len();
    Ok(take_base64_from(&text[start..]).as_bytes().to_vec())
}

// ---------------------------------------------------------------------------
// PNG pixel steganography (RGB pixels with XORed FF 88 00 suffix)
// ---------------------------------------------------------------------------

/// Encode payload bytes as RGB pixels of a PNG:
/// `XOR(key, data || FF 88 00 || pad-to-3 || pixel-fill)`.
pub fn pngpixels_encode(data: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    if key.is_empty() {
        return Err(err("pngpixels key is empty"));
    }
    let mut buf = data.to_vec();
    buf.extend_from_slice(&PNG_PIXEL_SUFFIX);
    while !buf.len().is_multiple_of(3) {
        buf.push(0);
    }
    let pixels_needed = buf.len() / 3;
    let width = PNG_PIXEL_WIDTH.min(pixels_needed.max(1));
    let height = pixels_needed.div_ceil(width).max(1);
    let total = width * height;
    buf.resize(total * 3, 0);
    let pixels = xor_cycle(key, &buf);

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| err(format!("png header failed: {e}")))?;
        writer
            .write_image_data(&pixels)
            .map_err(|e| err(format!("png write failed: {e}")))?;
    }
    Ok(out)
}

/// Decode a PNG produced by [`pngpixels_encode`] (or a server-side equivalent).
pub fn pngpixels_decode(png_bytes: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    if key.is_empty() {
        return Err(err("pngpixels key is empty"));
    }
    let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|e| err(format!("invalid png: {e}")))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| err(format!("invalid png frame: {e}")))?;
    let bytes = &buf[..info.buffer_size()];
    if info.bit_depth != png::BitDepth::Eight {
        return Err(err(format!(
            "unsupported png bit depth: {:?}",
            info.bit_depth
        )));
    }
    let rgb: Vec<u8> = match info.color_type {
        png::ColorType::Rgb => bytes.to_vec(),
        png::ColorType::Rgba => {
            let mut v = Vec::with_capacity(bytes.len() / 4 * 3);
            for px in bytes.as_chunks::<4>().0 {
                v.extend_from_slice(&px[..3]);
            }
            v
        }
        other => return Err(err(format!("unsupported png color type: {other:?}"))),
    };
    let decoded = xor_cycle(key, &rgb);
    let mut i = decoded.len().saturating_sub(1);
    loop {
        if i < 2 {
            return Err(err("pngpixels suffix not found"));
        }
        if decoded[i] == 0x00 && decoded[i - 1] == 0x88 && decoded[i - 2] == 0xFF {
            return Ok(decoded[..i - 2].to_vec());
        }
        i -= 1;
    }
}

// ---------------------------------------------------------------------------
// URL encoding / decoding (percent-encoding)
// ---------------------------------------------------------------------------

pub fn url_encode_bytes(data: &[u8]) -> Vec<u8> {
    let mut out = String::with_capacity(data.len() * 3);
    for &b in data {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out.into_bytes()
}

pub fn url_decode_bytes(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'%' && i + 2 < data.len() {
            let h = (hex_val(data[i + 1]), hex_val(data[i + 2]));
            if let (Some(a), Some(b)) = h {
                out.push((a << 4) | b);
                i += 3;
                continue;
            }
        }
        out.push(data[i]);
        i += 1;
    }
    out
}

/// Java `URLEncoder.encode` byte semantics: keep `a-zA-Z0-9.-*_`, space becomes `+`,
/// every other byte becomes `%XX`.
pub fn java_url_encode_bytes(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() * 2);
    for &b in data {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'*' | b'_') {
            out.push(b);
        } else if b == b' ' {
            out.push(b'+');
        } else {
            out.extend_from_slice(format!("%{:02X}", b).as_bytes());
        }
    }
    out
}

/// Java `URLDecoder.decode` byte semantics: `+` becomes space, `%XX` becomes a byte.
pub fn java_url_decode_bytes(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        match data[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < data.len() => match (hex_val(data[i + 1]), hex_val(data[i + 2])) {
                (Some(a), Some(b)) => {
                    out.push((a << 4) | b);
                    i += 3;
                }
                _ => {
                    out.push(data[i]);
                    i += 1;
                }
            },
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// zlib helpers
// ---------------------------------------------------------------------------

fn zlib_compress(data: &[u8], level: u32) -> Result<Vec<u8>> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::new(level.min(9)));
    enc.write_all(data)
        .map_err(|e| err(format!("zlib compress failed: {e}")))?;
    enc.finish()
        .map_err(|e| err(format!("zlib compress failed: {e}")))
}

fn zlib_decompress(data: &[u8]) -> Result<Vec<u8>> {
    let mut dec = ZlibDecoder::new(data);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)
        .map_err(|e| err(format!("zlib decompress failed: {e}")))?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// pngidat: full valid PNG whose IDAT chunks contain zlib(data)
// ---------------------------------------------------------------------------

const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut h = crc32fast::Hasher::new();
    h.update(kind);
    h.update(data);
    out.extend_from_slice(&h.finalize().to_be_bytes());
}

pub fn pngidat_encode(data: &[u8]) -> Result<Vec<u8>> {
    let z = zlib_compress(data, 6)?;
    let pixels = (data.len() / 4).max(1);
    let w = ((pixels as f64).sqrt() as u32 + 1).max(1);
    let h = ((pixels as u32).div_ceil(w)).max(1);
    let mut out = Vec::with_capacity(z.len() + 64);
    out.extend_from_slice(PNG_SIG);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    png_chunk(&mut out, b"IHDR", &ihdr);
    // Split IDAT into 1-3 chunks.
    let chunks = 1 + (data.len() % 3);
    let part = z.len().div_ceil(chunks).max(1);
    for c in z.chunks(part) {
        png_chunk(&mut out, b"IDAT", c);
    }
    png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

pub fn pngidat_decode(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 8 || &data[..8] != PNG_SIG {
        return Err(err("invalid png signature"));
    }
    let mut pos = 8usize;
    let mut idat = Vec::new();
    while pos + 8 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let kind = &data[pos + 4..pos + 8];
        let start = pos + 8;
        let end = start
            .checked_add(len)
            .ok_or_else(|| err("png chunk length overflow"))?;
        if end + 4 > data.len() {
            return Err(err("truncated png chunk"));
        }
        if kind == b"IDAT" {
            idat.extend_from_slice(&data[start..end]);
        } else if kind == b"IEND" {
            break;
        }
        pos = end + 4;
    }
    if idat.is_empty() {
        return Err(err("no IDAT chunk in png"));
    }
    zlib_decompress(&idat)
}

// ---------------------------------------------------------------------------
// gifdata: GIF89a with LZW raster = data (1 byte per pixel, 256-entry gray palette)
// ---------------------------------------------------------------------------

fn gif_lzw_encode(data: &[u8]) -> Vec<u8> {
    let mut bits: Vec<u8> = Vec::new();
    let mut cur: u32 = 0;
    let mut nbits: u32 = 0;
    let emit = |code: u16, size: u32, bits: &mut Vec<u8>, cur: &mut u32, nbits: &mut u32| {
        *cur |= (code as u32) << *nbits;
        *nbits += size;
        while *nbits >= 8 {
            bits.push((*cur & 0xFF) as u8);
            *cur >>= 8;
            *nbits -= 8;
        }
    };
    let clear: u16 = 256;
    let eoi: u16 = 257;
    let mut next: u32 = 258;
    let mut size: u32 = 9;
    let mut dict: HashMap<(u16, u8), u16> = HashMap::new();

    emit(clear, size, &mut bits, &mut cur, &mut nbits);
    if !data.is_empty() {
        let mut w = data[0] as u16;
        for &k in &data[1..] {
            if let Some(&c) = dict.get(&(w, k)) {
                w = c;
            } else {
                emit(w, size, &mut bits, &mut cur, &mut nbits);
                if next < 4096 {
                    dict.insert((w, k), next as u16);
                    next += 1;
                    if next == (1u32 << size) + 1 && size < 12 {
                        size += 1;
                    }
                } else {
                    emit(clear, size, &mut bits, &mut cur, &mut nbits);
                    dict.clear();
                    next = 258;
                    size = 9;
                }
                w = k as u16;
            }
        }
        emit(w, size, &mut bits, &mut cur, &mut nbits);
    }
    emit(eoi, size, &mut bits, &mut cur, &mut nbits);
    if nbits > 0 {
        bits.push((cur & 0xFF) as u8);
    }
    bits
}

fn gif_lzw_decode(min_code_size: u8, data: &[u8]) -> Result<Vec<u8>> {
    if !(2..=11).contains(&min_code_size) {
        return Err(err(format!(
            "unsupported gif lzw min code size: {min_code_size}"
        )));
    }
    let clear = 1u16 << min_code_size;
    let eoi = clear + 1;
    let base_len = (clear + 2) as usize;
    let mut dict: Vec<Vec<u8>> = (0..=255u16).map(|i| vec![i as u8]).collect();
    // Reserve slots for the clear (base_len-2) and EOI (base_len-1) codes so that
    // newly added entries land at index `next_code`.
    dict.push(Vec::new());
    dict.push(Vec::new());
    let mut code_size = min_code_size as u32 + 1;
    let mut next_code = eoi + 1;
    let mut bitpos: usize = 0;
    let mut prev: Option<Vec<u8>> = None;
    let mut out: Vec<u8> = Vec::new();

    let read_code = |bitpos: &mut usize, size: u32| -> Option<u16> {
        if *bitpos + size as usize > data.len() * 8 {
            return None;
        }
        let mut v: u32 = 0;
        for i in 0..size as usize {
            let p = *bitpos + i;
            let bit = (data[p / 8] >> (p % 8)) & 1;
            v |= (bit as u32) << i;
        }
        *bitpos += size as usize;
        Some(v as u16)
    };

    while let Some(code) = read_code(&mut bitpos, code_size) {
        if code == clear {
            dict.truncate(base_len);
            code_size = min_code_size as u32 + 1;
            next_code = eoi + 1;
            prev = None;
            continue;
        }
        if code == eoi {
            break;
        }
        let entry: Vec<u8> = if (code as usize) < dict.len() {
            dict[code as usize].clone()
        } else if code == next_code {
            let p = prev
                .as_ref()
                .ok_or_else(|| err("invalid gif lzw code before first entry"))?;
            let mut e = p.clone();
            e.push(p[0]);
            e
        } else {
            return Err(err(format!("invalid gif lzw code: {code}")));
        };
        out.extend_from_slice(&entry);
        if let Some(p) = &prev {
            if (next_code as usize) < 4096 {
                let mut new_entry = p.clone();
                new_entry.push(entry[0]);
                dict.push(new_entry);
                next_code += 1;
                if next_code as u32 == (1u32 << code_size) && code_size < 12 {
                    code_size += 1;
                }
            }
        }
        prev = Some(entry);
        if out.len() > 64 * 1024 * 1024 {
            return Err(err("gif lzw output too large"));
        }
    }
    Ok(out)
}

pub fn gifdata_encode(data: &[u8]) -> Result<Vec<u8>> {
    let len = data.len().max(1);
    let w = ((len as f64).sqrt() as usize + 1).max(1);
    let h = len.div_ceil(w).max(1);
    let mut raster = vec![0u8; w * h];
    raster[..data.len()].copy_from_slice(data);

    let lzw = gif_lzw_encode(&raster);
    let mut out = Vec::with_capacity(lzw.len() + 64 + 768);
    out.extend_from_slice(b"GIF89a");
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.extend_from_slice(&[0xF7, 0, 0]); // GCT flag, 256 entries
    for i in 0..256u16 {
        out.push(i as u8);
        out.push(i as u8);
        out.push(i as u8);
    }
    out.push(0x2C);
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(w as u16).to_le_bytes());
    out.extend_from_slice(&(h as u16).to_le_bytes());
    out.push(0x00);
    out.push(8); // LZW minimum code size
    for chunk in lzw.chunks(255) {
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
    out.push(0x00);
    out.push(0x3B);
    Ok(out)
}

pub fn gifdata_decode(gif: &[u8]) -> Result<Vec<u8>> {
    if gif.len() < 13 || &gif[..6] != b"GIF89a" {
        return Err(err("invalid gif header"));
    }
    let mut p = 6usize;
    let flags = gif[p + 4];
    p += 7;
    if flags & 0x80 != 0 {
        p += 3 * (1usize << ((flags & 7) + 1));
    }
    loop {
        let Some(&intro) = gif.get(p) else {
            return Err(err("no image descriptor in gif"));
        };
        match intro {
            0x21 => {
                // extension: label + sub-blocks
                p += 2;
                while let Some(&n) = gif.get(p) {
                    if n == 0 {
                        p += 1;
                        break;
                    }
                    p += 1 + n as usize;
                }
            }
            0x2C => {
                if p + 10 > gif.len() {
                    return Err(err("truncated gif image descriptor"));
                }
                let packed = gif[p + 9];
                p += 10;
                if packed & 0x80 != 0 {
                    p += 3 * (1usize << ((packed & 7) + 1));
                }
                let min_code_size = *gif.get(p).ok_or_else(|| err("truncated gif lzw"))?;
                p += 1;
                let mut lzw = Vec::new();
                while let Some(&n) = gif.get(p) {
                    if n == 0 {
                        break;
                    }
                    let end = p + 1 + n as usize;
                    if end > gif.len() {
                        return Err(err("truncated gif sub-block"));
                    }
                    lzw.extend_from_slice(&gif[p + 1..end]);
                    p = end;
                }
                let raster = gif_lzw_decode(min_code_size, &lzw)?;
                let mut end = raster.len();
                while end > 0 && raster[end - 1] == 0 {
                    end -= 1;
                }
                return Ok(raster[..end].to_vec());
            }
            0x3B => return Err(err("gif ended without image data")),
            other => return Err(err(format!("unexpected gif block: {other:#x}"))),
        }
    }
}

// ---------------------------------------------------------------------------
// pdfstream: minimal PDF with the ciphertext in a FlateDecode image stream
// ---------------------------------------------------------------------------

pub fn pdfstream_encode(data: &[u8]) -> Result<Vec<u8>> {
    let z = zlib_compress(data, 6)?;
    let w = 64usize;
    let h = data.len().div_ceil(w).max(1);
    let mut out: Vec<u8> = Vec::with_capacity(z.len() + 1024);
    out.extend_from_slice(b"%PDF-1.4\n%demo\n");
    // object 1: image xobject with the compressed stream
    out.extend_from_slice(
        format!(
            "1 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            z.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(&z);
    out.extend_from_slice(b"\nendstream\nendobj\n");
    out.extend_from_slice(b"%%EOF");
    Ok(out)
}

pub fn pdfstream_decode(pdf: &[u8]) -> Result<Vec<u8>> {
    let mut pos = 0usize;
    while let Some(rel) = find_subslice(&pdf[pos..], b"stream") {
        let s = pos + rel;
        let mut start = s + b"stream".len();
        if pdf.get(start) == Some(&b'\r') {
            start += 1;
        }
        if pdf.get(start) == Some(&b'\n') {
            start += 1;
        }
        let Some(rel_end) = find_subslice(&pdf[start..], b"endstream") else {
            return Err(err("no endstream in pdf"));
        };
        let mut end = start + rel_end;
        while end > start && matches!(pdf[end - 1], b'\n' | b'\r') {
            end -= 1;
        }
        if end > start {
            if let Ok(plain) = zlib_decompress(&pdf[start..end]) {
                return Ok(plain);
            }
        }
        pos = start + rel_end + b"endstream".len();
        if pos >= pdf.len() {
            break;
        }
    }
    Err(err("no data stream in pdf"))
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> ChainKeys {
        ChainKeys {
            xor_key: b"xor-key-01234567".to_vec(),
            rc4_key: b"rc4-key-01234567".to_vec(),
            aes128_key: b"0123456789abcdef".to_vec(),
            aes256_key: b"0123456789abcdef0123456789abcdef".to_vec(),
            aes256_iv: b"fedcba9876543210".to_vec(),
            bind_key: "bind-k".to_string(),
        }
    }

    fn sample() -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..300u32 {
            v.push((i * 53 % 251) as u8);
        }
        v
    }

    #[test]
    fn parse_chain_specs() {
        assert_eq!(parse_chain("").unwrap(), vec![ChainStep::Raw]);
        assert_eq!(
            parse_chain("aes128->hex").unwrap(),
            vec![ChainStep::Aes128, ChainStep::Hex]
        );
        assert_eq!(
            parse_chain("base64->pngidat").unwrap(),
            vec![ChainStep::Base64, ChainStep::PngIdat]
        );
        assert_eq!(
            parse_chain("png_pixels->gz->datauri->xml").unwrap(),
            vec![
                ChainStep::PngPixels,
                ChainStep::Gzip,
                ChainStep::DataUri,
                ChainStep::Xml
            ]
        );
        assert_eq!(ChainStep::parse("pngpixel"), Some(ChainStep::PngPixels));
        assert_eq!(ChainStep::parse("png_idat"), Some(ChainStep::PngIdat));
        assert_eq!(ChainStep::parse("rc4"), Some(ChainStep::Rc4));
        assert_eq!(ChainStep::parse("form"), Some(ChainStep::Form));
        assert_eq!(ChainStep::parse("json"), Some(ChainStep::Json));
        assert!(parse_chain("aes128->bogus").is_err());
    }

    #[test]
    fn godzilla_style_xor_key_schedule_and_key_derivation() {
        // Key index starts at 1: key[(i + 1) % len].
        let enc = xor_cycle(b"abc", b"xyz");
        assert_eq!(enc, vec![b'x' ^ b'b', b'y' ^ b'c', b'z' ^ b'a']);
        // Short xor keys (<16) are expanded to md5_hex(key) ASCII bytes.
        let short = normalize_xor_key(b"prof-xor");
        assert_eq!(short.len(), 32);
        assert_eq!(
            short,
            ws_core::blockcipher::md5_hex(b"prof-xor").into_bytes()
        );
        assert_eq!(normalize_xor_key(b"0123456789abcdef"), b"0123456789abcdef");
        // AES-128 keys must be 16 bytes, otherwise md5_hex(key)[..16].
        assert_eq!(normalize_aes128_key(b"0123456789abcdef").len(), 16);
        assert_eq!(
            normalize_aes128_key(b"short"),
            ws_core::blockcipher::md5_hex(b"short").into_bytes()[..16].to_vec()
        );
        // AES-256 keys must be 32 bytes; IV must be 16 bytes.
        assert_eq!(normalize_aes256_key(b"short").len(), 32);
        assert_eq!(normalize_aes256_iv(b"short").len(), 16);
    }

    #[test]
    fn java_url_step_semantics() {
        // URLEncoder: keep alnum . - * _, space -> '+', '~' -> %7E.
        assert_eq!(java_url_encode_bytes(b"a b*c~d"), b"a+b*c%7Ed".to_vec());
        assert_eq!(java_url_decode_bytes(b"a+b*c%7Ed"), b"a b*c~d".to_vec());
        let enc = apply_encode(&[ChainStep::Url], &keys(), b"a b+c*").unwrap();
        assert_eq!(enc, b"a+b%2Bc*".to_vec());
        assert_eq!(
            apply_decode(&[ChainStep::Url], &keys(), &enc).unwrap(),
            b"a b+c*".to_vec()
        );
    }

    #[test]
    fn simple_steps_roundtrip() {
        let k = keys();
        let data = sample();
        for step in [
            ChainStep::Raw,
            ChainStep::Base64,
            ChainStep::Hex,
            ChainStep::Url,
            ChainStep::Xor,
            ChainStep::Rc4,
            ChainStep::Aes128,
            ChainStep::Aes256,
            ChainStep::Gzip,
            ChainStep::PngPixels,
            ChainStep::PngIdat,
            ChainStep::GifData,
            ChainStep::PdfStream,
            ChainStep::DataUri,
        ] {
            let enc = apply_encode(&[step], &k, &data).unwrap();
            let dec = apply_decode(&[step], &k, &enc).unwrap();
            assert_eq!(dec, data, "chain step {step:?} roundtrip failed");
        }
        // Text-expecting envelope steps.
        let text = b"hello=world+1/2==".to_vec();
        for step in [ChainStep::Json, ChainStep::Form, ChainStep::DataUri] {
            let enc = apply_encode(&[step], &k, &text).unwrap();
            let dec = apply_decode(&[step], &k, &enc).unwrap();
            assert_eq!(dec, text, "text chain step {step:?} roundtrip failed");
        }
        // Default bind key fallback when empty.
        let default_keys = ChainKeys::default();
        let enc = apply_encode(&[ChainStep::Json], &default_keys, b"abc").unwrap();
        let v: Value = serde_json::from_slice(&enc).unwrap();
        assert_eq!(v[DEFAULT_BIND_KEY], "abc");
        assert_eq!(
            apply_decode(&[ChainStep::Json], &default_keys, &enc).unwrap(),
            b"abc"
        );
        // Form decode preserves raw data URI with trailing base64 '=' padding.
        let raw_uri = b"data:image/png;base64,AAAA==";
        assert_eq!(
            apply_decode(&[ChainStep::Form], &default_keys, raw_uri).unwrap(),
            raw_uri
        );
        // RC4 falls back to xor_key when rc4_key is empty.
        let rc4_fallback = ChainKeys {
            xor_key: b"Key".to_vec(),
            ..ChainKeys::default()
        };
        let ct = apply_encode(&[ChainStep::Rc4], &rc4_fallback, b"Plaintext").unwrap();
        assert_eq!(ct, hex::decode("bbf316e8d940af0ad3").unwrap());
        assert_eq!(
            apply_decode(&[ChainStep::Rc4], &rc4_fallback, &ct).unwrap(),
            b"Plaintext"
        );
    }

    #[test]
    fn combined_chain_roundtrip() {
        let k = keys();
        let data = sample();
        for spec in [
            "aes128->hex",
            "aes256->base64->pngidat",
            "xor->base64->gifdata",
            "raw->pdfstream",
            "xor->gzip->base64->json",
            "pngpixels->base64->datauri->json",
            "pngpixels->base64->datauri->form",
            "pngpixels->base64->datauri->xml",
            "pngpixels->base64->xml",
            "rc4->gzip->hex",
        ] {
            let steps = parse_chain(spec).unwrap();
            let enc = apply_encode(&steps, &k, &data).unwrap();
            let dec = apply_decode(&steps, &k, &enc).unwrap();
            assert_eq!(dec, data, "chain {spec} failed");
            assert_ne!(enc, data);
        }
    }

    #[test]
    fn pngidat_output_is_valid_png() {
        let enc = pngidat_encode(b"hello png").unwrap();
        assert_eq!(&enc[..8], PNG_SIG);
        let decoder = png::Decoder::new(std::io::Cursor::new(&enc));
        // The PNG struct is well-formed (IHDR/IDAT/IEND + CRC).
        let reader = decoder.read_info().unwrap();
        assert!(reader.info().width > 0);
    }

    #[test]
    fn gif_lzw_roundtrip_directly() {
        for len in [0usize, 1, 10, 300, 5000] {
            let data: Vec<u8> = (0..len).map(|i| (i * 13 % 256) as u8).collect();
            let lzw = gif_lzw_encode(&data);
            let back = gif_lzw_decode(8, &lzw).unwrap();
            assert_eq!(back, data, "lzw length {len}");
        }
    }

    #[test]
    fn gif_output_readable_by_parser() {
        let enc = gifdata_encode(b"gif payload data").unwrap();
        assert_eq!(&enc[..6], b"GIF89a");
        let dec = gifdata_decode(&enc).unwrap();
        assert_eq!(dec, b"gif payload data");
    }

    #[test]
    fn pdf_roundtrip() {
        let enc = pdfstream_encode(b"pdf payload").unwrap();
        assert!(enc.starts_with(b"%PDF-1.4"));
        assert_eq!(pdfstream_decode(&enc).unwrap(), b"pdf payload");
    }
}
