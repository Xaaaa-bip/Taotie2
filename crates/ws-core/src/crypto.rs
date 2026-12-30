//! Cryptographic primitives shared by the tool:
//! HKDF-SHA256 (RFC 5869), AES-256-GCM envelopes (`nonce || ciphertext || tag`),
//! machine-code derivation and a small sealed secret box for local storage.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use rand::RngCore;
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{Result, WsError};

pub const NONCE_LEN: usize = 12;
pub const TAG_LEN: usize = 16;
pub const KEY_LEN: usize = 32;
pub const MIN_ENVELOPE_LEN: usize = NONCE_LEN + TAG_LEN;

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    let d = h.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&d);
    out
}

/// HKDF-SHA256 extract + expand.
pub fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8], len: usize) -> Result<Vec<u8>> {
    if len == 0 || len > 255 * 32 {
        return Err(WsError::Crypto(format!("invalid hkdf length: {len}")));
    }
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut okm = vec![0u8; len];
    hk.expand(info, &mut okm)
        .map_err(|_| WsError::Crypto("hkdf expand failed".into()))?;
    Ok(okm)
}

fn hkdf_key32(ikm: &[u8], salt: &[u8], info: &[u8]) -> Result<[u8; KEY_LEN]> {
    let v = hkdf_sha256(ikm, salt, info, KEY_LEN)?;
    let mut k = [0u8; KEY_LEN];
    k.copy_from_slice(&v);
    Ok(k)
}

fn random_nonce() -> [u8; NONCE_LEN] {
    let mut n = [0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut n);
    n
}

/// AES-256-GCM encrypt with an explicit nonce. Returns `nonce || ciphertext || tag`.
pub fn aes256_gcm_seal_with_nonce(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| WsError::Crypto(format!("{e:?}")))?;
    let ct = cipher
        .encrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| WsError::Crypto("aes-256-gcm encrypt failed".into()))?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// AES-256-GCM encrypt, random nonce. Returns `nonce || ciphertext || tag`.
pub fn aes256_gcm_seal(key: &[u8; KEY_LEN], plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let nonce = random_nonce();
    aes256_gcm_seal_with_nonce(key, &nonce, plaintext, aad)
}

/// AES-256-GCM decrypt. Accepts `nonce || ciphertext || tag`.
pub fn aes256_gcm_open(key: &[u8; KEY_LEN], blob: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    if blob.len() < MIN_ENVELOPE_LEN {
        return Err(WsError::Crypto(format!(
            "aes-256-gcm data too short (need at least {MIN_ENVELOPE_LEN} bytes, got {})",
            blob.len()
        )));
    }
    let (nonce, rest) = blob.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| WsError::Crypto(format!("{e:?}")))?;
    cipher
        .decrypt(Nonce::from_slice(nonce), Payload { msg: rest, aad })
        .map_err(|_| WsError::Crypto("aes-256-gcm authentication failed".into()))
}

// ---------------------------------------------------------------------------
// Machine code
// ---------------------------------------------------------------------------

/// `hex(sha256(stable machine label || joined)[..16])`
pub fn machine_code_from_joined(joined: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"glutton-machine-v1");
    h.update(joined.as_bytes());
    let d = h.finalize();
    hex::encode(&d[..16])
}

pub fn machine_code_from_parts(uuid: &str, mac: &str) -> String {
    machine_code_from_joined(&format!("{}|{}", uuid.trim(), mac.trim()))
}

pub fn parse_wmic_uuid(output: &str) -> Option<String> {
    for line in output.lines() {
        let t = line.trim();
        if t.len() >= 32 && t.contains('-') && t.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        {
            return Some(t.to_string());
        }
    }
    None
}

pub fn parse_getmac_output(output: &str) -> Option<String> {
    for line in output.lines() {
        let first = line
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim();
        if first.is_empty() || first.eq_ignore_ascii_case("N/A") {
            continue;
        }
        return Some(first.to_string());
    }
    None
}

#[cfg(windows)]
fn run_capture(program: &str, args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Collect hardware identifiers and derive the machine code.
///
/// Uses `wmic csproduct get uuid` (with a PowerShell CIM fallback) and
/// `getmac /fo csv /nh` on Windows. Returns `None` when the identifiers
/// cannot be collected (e.g. non-Windows hosts or missing tools).
pub fn collect_machine_code() -> Option<String> {
    #[cfg(windows)]
    {
        let uuid_out = run_capture("wmic", &["csproduct", "get", "uuid"]).or_else(|| {
            run_capture(
                "powershell",
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "(Get-CimInstance Win32_ComputerSystemProduct).UUID",
                ],
            )
        })?;
        let uuid = parse_wmic_uuid(&uuid_out)?;
        let mac_out = run_capture("getmac", &["/fo", "csv", "/nh"])?;
        let mac = parse_getmac_output(&mac_out)?;
        Some(machine_code_from_parts(&uuid, &mac))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

// ---------------------------------------------------------------------------
// Local secret box
// ---------------------------------------------------------------------------

const VAULT_KEY_SALT_LABEL: &[u8] = b"ws-next-vault-v1";
const VAULT_KEY_INFO: &[u8] = b"ws-next-secret-store";

#[derive(Clone)]
pub struct SecretBox {
    key: [u8; KEY_LEN],
}

impl SecretBox {
    pub fn new(key: [u8; KEY_LEN]) -> Self {
        Self { key }
    }

    /// Derive a vault key bound to the hardware machine code.
    pub fn from_machine_code(machine_code: &str) -> Result<Self> {
        let salt = sha256(VAULT_KEY_SALT_LABEL);
        let key = hkdf_key32(machine_code.as_bytes(), &salt, VAULT_KEY_INFO)?;
        Ok(Self { key })
    }

    /// Derive a vault key from a user passphrase (for portable exports).
    pub fn from_passphrase(passphrase: &[u8], salt: &[u8]) -> Result<Self> {
        if passphrase.is_empty() {
            return Err(WsError::Crypto("empty passphrase".into()));
        }
        let key = hkdf_key32(passphrase, salt, VAULT_KEY_INFO)?;
        Ok(Self { key })
    }

    pub fn seal(&self, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        aes256_gcm_seal(&self.key, plaintext, aad)
    }

    pub fn open(&self, blob: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
        aes256_gcm_open(&self.key, blob, aad)
    }

    pub fn seal_json<T: Serialize>(&self, value: &T, aad: &[u8]) -> Result<Vec<u8>> {
        let data = serde_json::to_vec(value)?;
        self.seal(&data, aad)
    }

    pub fn open_json<T: DeserializeOwned>(&self, blob: &[u8], aad: &[u8]) -> Result<T> {
        let data = self.open(blob, aad)?;
        Ok(serde_json::from_slice(&data)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hkdf_matches_rfc5869_case1() {
        // RFC 5869 test case 1
        let ikm = hex::decode("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b").unwrap();
        let salt = hex::decode("000102030405060708090a0b0c").unwrap();
        let info = hex::decode("f0f1f2f3f4f5f6f7f8f9").unwrap();
        let okm = hkdf_sha256(&ikm, &salt, &info, 42).unwrap();
        assert_eq!(
            hex::encode(okm),
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"
        );
    }

    #[test]
    fn aes_gcm_roundtrip_and_tamper() {
        let key = [7u8; 32];
        let blob = aes256_gcm_seal(&key, b"hello world", b"aad").unwrap();
        assert_eq!(blob.len(), 12 + 11 + 16);
        assert_eq!(
            aes256_gcm_open(&key, &blob, b"aad").unwrap(),
            b"hello world"
        );
        assert!(aes256_gcm_open(&key, &blob, b"other").is_err());
        let mut bad = blob.clone();
        bad[15] ^= 1;
        assert!(aes256_gcm_open(&key, &bad, b"aad").is_err());
        assert!(aes256_gcm_open(&key, b"short", b"aad").is_err());
    }

    #[test]
    fn machine_code_parsers() {
        let uuid_out = "UUID\n12345678-1234-1234-1234-123456789abc\n";
        assert_eq!(
            parse_wmic_uuid(uuid_out).unwrap(),
            "12345678-1234-1234-1234-123456789abc"
        );
        let mac_out = "\"N/A\",\"N/A\",\"N/A\"\n\"00-11-22-33-44-55\",\"\\Device\\Tcpip_{x}\",\"00-11-22-33-44-55\"\n";
        assert_eq!(parse_getmac_output(mac_out).unwrap(), "00-11-22-33-44-55");
        let mc =
            machine_code_from_parts("12345678-1234-1234-1234-123456789abc", "00-11-22-33-44-55");
        assert_eq!(mc.len(), 32);
        assert!(mc.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn secret_box_roundtrip() {
        let sb = SecretBox::from_machine_code("68aabe04c2f547951c778ff27af524a7").unwrap();
        let sealed = sb
            .seal_json(&serde_json::json!({"password":"p@ss"}), b"s1")
            .unwrap();
        let opened: serde_json::Value = sb.open_json(&sealed, b"s1").unwrap();
        assert_eq!(opened["password"], "p@ss");
        assert!(sb.open_json::<serde_json::Value>(&sealed, b"s2").is_err());
    }
}
