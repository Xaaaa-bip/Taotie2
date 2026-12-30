//! Classic block-cipher helpers:
//! MD5 (hex), AES-ECB (PKCS#7), AES-CBC (PKCS#7).

use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};
use md5::{Digest, Md5};

use crate::{Result, WsError};

/// Lowercase hex MD5 digest.
pub fn md5_hex(data: &[u8]) -> String {
    let mut h = Md5::new();
    h.update(data);
    let d = h.finalize();
    hex::encode(d)
}

/// MD5 of the UTF-8 text, lowercase hex.
pub fn md5_hex_str(text: &str) -> String {
    md5_hex(text.as_bytes())
}

fn pkcs7_pad(data: &[u8]) -> Vec<u8> {
    let pad = 16 - (data.len() % 16);
    let mut out = Vec::with_capacity(data.len() + pad);
    out.extend_from_slice(data);
    out.extend(std::iter::repeat_n(pad as u8, pad));
    out
}

fn pkcs7_unpad(data: &[u8]) -> Result<Vec<u8>> {
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return Err(WsError::Crypto("invalid padded block length".into()));
    }
    let pad = *data.last().unwrap() as usize;
    if pad == 0 || pad > 16 || pad > data.len() {
        return Err(WsError::Crypto("invalid pkcs7 padding".into()));
    }
    if !data[data.len() - pad..].iter().all(|&b| b as usize == pad) {
        return Err(WsError::Crypto("invalid pkcs7 padding bytes".into()));
    }
    Ok(data[..data.len() - pad].to_vec())
}

enum BlockCipher {
    A128(Box<Aes128>),
    A192(Box<Aes192>),
    A256(Box<Aes256>),
}

impl BlockCipher {
    fn new(key: &[u8]) -> Result<Self> {
        match key.len() {
            16 => Ok(BlockCipher::A128(Box::new(
                Aes128::new_from_slice(key).map_err(|e| WsError::Crypto(format!("{e:?}")))?,
            ))),
            24 => Ok(BlockCipher::A192(Box::new(
                Aes192::new_from_slice(key).map_err(|e| WsError::Crypto(format!("{e:?}")))?,
            ))),
            32 => Ok(BlockCipher::A256(Box::new(
                Aes256::new_from_slice(key).map_err(|e| WsError::Crypto(format!("{e:?}")))?,
            ))),
            n => Err(WsError::Crypto(format!(
                "unsupported AES key length: {n} (need 16, 24 or 32)"
            ))),
        }
    }

    fn encrypt_block(&self, block: &mut [u8; 16]) {
        let ga = GenericArray::from_mut_slice(block);
        match self {
            BlockCipher::A128(c) => c.encrypt_block(ga),
            BlockCipher::A192(c) => c.encrypt_block(ga),
            BlockCipher::A256(c) => c.encrypt_block(ga),
        }
    }

    fn decrypt_block(&self, block: &mut [u8; 16]) {
        let ga = GenericArray::from_mut_slice(block);
        match self {
            BlockCipher::A128(c) => c.decrypt_block(ga),
            BlockCipher::A192(c) => c.decrypt_block(ga),
            BlockCipher::A256(c) => c.decrypt_block(ga),
        }
    }
}

/// AES-ECB with PKCS#7 padding.
pub fn aes_ecb_encrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let cipher = BlockCipher::new(key)?;
    let mut out = pkcs7_pad(data);
    for blk in out.as_chunks_mut::<16>().0 {
        let mut b = *blk;
        cipher.encrypt_block(&mut b);
        *blk = b;
    }
    Ok(out)
}

/// AES-ECB decrypt (PKCS#7).
pub fn aes_ecb_decrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let cipher = BlockCipher::new(key)?;
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return Err(WsError::Crypto("aes-ecb data not block aligned".into()));
    }
    let mut out = data.to_vec();
    for blk in out.as_chunks_mut::<16>().0 {
        let mut b = *blk;
        cipher.decrypt_block(&mut b);
        *blk = b;
    }
    pkcs7_unpad(&out)
}

/// AES-CBC with PKCS#7 padding.
pub fn aes_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if iv.len() != 16 {
        return Err(WsError::Crypto(format!(
            "invalid AES IV length: {}",
            iv.len()
        )));
    }
    let cipher = BlockCipher::new(key)?;
    let padded = pkcs7_pad(data);
    let mut out = Vec::with_capacity(padded.len());
    let mut prev = [0u8; 16];
    prev.copy_from_slice(iv);
    for blk in padded.as_chunks::<16>().0 {
        let mut b = [0u8; 16];
        for i in 0..16 {
            b[i] = blk[i] ^ prev[i];
        }
        cipher.encrypt_block(&mut b);
        out.extend_from_slice(&b);
        prev = b;
    }
    Ok(out)
}

/// AES-CBC decrypt (PKCS#7).
pub fn aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    if iv.len() != 16 {
        return Err(WsError::Crypto(format!(
            "invalid AES IV length: {}",
            iv.len()
        )));
    }
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return Err(WsError::Crypto("aes-cbc data not block aligned".into()));
    }
    let cipher = BlockCipher::new(key)?;
    let mut out = Vec::with_capacity(data.len());
    let mut prev = [0u8; 16];
    prev.copy_from_slice(iv);
    for blk in data.as_chunks::<16>().0 {
        let mut b = *blk;
        cipher.decrypt_block(&mut b);
        for i in 0..16 {
            b[i] ^= prev[i];
        }
        out.extend_from_slice(&b);
        prev = *blk;
    }
    pkcs7_unpad(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_known_vectors() {
        assert_eq!(md5_hex_str(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex_str("abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    #[test]
    fn aes_ecb_nist_vector() {
        // FIPS-197 AES-128 ECB single block (key 000102..0f, pt 00112233..ff)
        let key = hex::decode("000102030405060708090a0b0c0d0e0f").unwrap();
        let pt = hex::decode("00112233445566778899aabbccddeeff").unwrap();
        let ct = aes_ecb_encrypt(&key, &pt).unwrap();
        assert_eq!(
            &ct[..16],
            &hex::decode("69c4e0d86a7b0430d8cdb78070b4c55a").unwrap()[..]
        );
        assert_eq!(aes_ecb_decrypt(&key, &ct).unwrap(), pt);
    }

    #[test]
    fn aes_cbc_roundtrip_and_padding() {
        let key = b"0123456789abcdef";
        for len in [0usize, 1, 15, 16, 17, 63, 100] {
            let data: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
            let ct = aes_cbc_encrypt(key, key, &data).unwrap();
            assert_eq!(ct.len(), (len / 16 + 1) * 16);
            assert_eq!(aes_cbc_decrypt(key, key, &ct).unwrap(), data);
        }
        assert!(aes_cbc_decrypt(key, key, &[0u8; 15]).is_err());
        assert!(aes_ecb_decrypt(key, &[0u8; 16]).is_err());
    }
}
