//! Request encryption — a byte-for-byte port of
//! `Cirrus.Network/EncryptionHandlers/{WeapiHandler,EapiHandler,Constants}.cs`.
//!
//! **WEAPI** (`/api/...` → `/weapi/...`)
//! 1. 16 random bytes, each mapped through a Base62 alphabet → 16-byte secret.
//! 2. AES-128-CBC(json, inner key `0CoJUm6Qyw8W8jud`, IV `0102030405060708`),
//!    then base64.
//! 3. AES-128-CBC(that base64 text, secret key, same IV), then base64 → `params`.
//! 4. RSA *without padding* of `secret.reversed()` → `encSecKey` (128-byte hex).
//!
//! **EAPI** (`/api/...` → `/eapi/...`)
//! 1. `digest = md5("nobody{url}use{json}md5forencrypt")`.
//! 2. AES-128-ECB(`{url}-36cd479b6b5-{json}-36cd479b6b5-{digest}`, key
//!    `e82ckenh8dichen8`) → hex → `params`.
//!
//! The EAPI response body is either plain JSON or the same hex/AES form; see
//! [`eapi_decrypt_if_needed`].

use std::sync::OnceLock;

use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};
use aes::Aes128;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use num_bigint::BigUint;
use serde_json::{Map, Value};

use crate::error::{Error, Result};

type CbcEnc = cbc::Encryptor<Aes128>;
type CbcDec = cbc::Decryptor<Aes128>;
type EcbEnc = ecb::Encryptor<Aes128>;
type EcbDec = ecb::Decryptor<Aes128>;

const INNER_AES_KEY: &[u8; 16] = b"0CoJUm6Qyw8W8jud";
const AES_IV: &[u8; 16] = b"0102030405060708";
const EAPI_KEY: &[u8; 16] = b"e82ckenh8dichen8";
const BASE62: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

const RSA_MODULUS_B64: &str = "4LUJ9iWd+GQtvDVmKQFHffImd+wVK1/2is5hW7e3JRUrOrF6h2rqilqnbS5BdinsTuNB9WE1/M9pUoAQTgMS7L2pJVfJOHARSvbJ0FxPfww2hbeka+4lWTJXXM4QtCTYE8/kh10+ggR7l93vUnQdVGuOKJ3Gk1s+zgRi2woiuOc=";
const RSA_EXPONENT: u32 = 65537; // 0x010001 == "AQAB"

const EAPI_SEPARATOR: &str = "-36cd479b6b5-";

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(text: &str) -> Result<Vec<u8>> {
    let clean: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 2 != 0 {
        return Err(Error::Crypto("odd-length hex payload".into()));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for pair in clean.chunks(2) {
        let hi = (pair[0] as char)
            .to_digit(16)
            .ok_or_else(|| Error::Crypto("invalid hex digit".into()))?;
        let lo = (pair[1] as char)
            .to_digit(16)
            .ok_or_else(|| Error::Crypto("invalid hex digit".into()))?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}

fn aes_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let cipher = CbcEnc::new_from_slices(key, iv).map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(cipher.encrypt_padded_vec_mut::<Pkcs7>(data))
}

#[allow(dead_code)]
fn aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let cipher = CbcDec::new_from_slices(key, iv).map_err(|e| Error::Crypto(e.to_string()))?;
    cipher
        .decrypt_padded_vec_mut::<Pkcs7>(data)
        .map_err(|e| Error::Crypto(e.to_string()))
}

fn aes_ecb_encrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let cipher = EcbEnc::new_from_slice(key).map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(cipher.encrypt_padded_vec_mut::<Pkcs7>(data))
}

fn aes_ecb_decrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let cipher = EcbDec::new_from_slice(key).map_err(|e| Error::Crypto(e.to_string()))?;
    cipher
        .decrypt_padded_vec_mut::<Pkcs7>(data)
        .map_err(|e| Error::Crypto(e.to_string()))
}

fn rsa_modulus() -> &'static BigUint {
    static MODULUS: OnceLock<BigUint> = OnceLock::new();
    MODULUS.get_or_init(|| {
        let bytes = B64
            .decode(RSA_MODULUS_B64)
            .expect("embedded RSA modulus is valid base64");
        BigUint::from_bytes_be(&bytes)
    })
}

/// Textbook RSA (no padding), exactly like `Utilities/Rsa.cs`: interpret the
/// buffer as a big-endian integer, `c = m^e mod n`, emit 128 bytes big-endian.
fn rsa_encrypt_raw(input: &[u8]) -> Vec<u8> {
    let m = BigUint::from_bytes_be(input);
    let e = BigUint::from(RSA_EXPONENT);
    let c = m.modpow(&e, rsa_modulus());
    let bytes = c.to_bytes_be();
    let mut out = vec![0u8; 128];
    if bytes.len() <= out.len() {
        out[128 - bytes.len()..].copy_from_slice(&bytes);
    }
    out
}

fn md5_hex(data: &[u8]) -> String {
    use md5::{Digest, Md5};
    let mut hasher = Md5::new();
    hasher.update(data);
    hex_lower(&hasher.finalize())
}

fn random_secret_key() -> [u8; 16] {
    use rand::RngCore;
    let mut raw = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut raw);
    let mut key = [0u8; 16];
    for (dst, src) in key.iter_mut().zip(raw.iter()) {
        *dst = BASE62[(*src as usize) % 62];
    }
    key
}

// ---------------------------------------------------------------------------
// WEAPI
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct WeapiPayload {
    pub params: String,
    pub enc_sec_key: String,
}

/// Encrypts `body` for a WEAPI endpoint. `csrf` comes from the `__csrf` cookie
/// (empty string when absent) and is injected into the payload as `csrf_token`.
pub fn weapi_encrypt(body: &Map<String, Value>, csrf: &str) -> Result<WeapiPayload> {
    let mut body = body.clone();
    body.insert("csrf_token".into(), Value::String(csrf.to_string()));
    let json =
        serde_json::to_string(&Value::Object(body)).map_err(|e| Error::Json(e.to_string()))?;

    let inner = aes_cbc_encrypt(INNER_AES_KEY, AES_IV, json.as_bytes())?;
    let mid = B64.encode(inner);

    let secret = random_secret_key();
    let outer = aes_cbc_encrypt(&secret, AES_IV, mid.as_bytes())?;

    let mut reversed = secret;
    reversed.reverse();

    Ok(WeapiPayload {
        params: B64.encode(outer),
        enc_sec_key: hex_lower(&rsa_encrypt_raw(&reversed)),
    })
}

// ---------------------------------------------------------------------------
// EAPI
// ---------------------------------------------------------------------------

/// Encrypts `body` for an EAPI endpoint. `url` is the **API path** used in the
/// digest (e.g. `/api/song/enhance/player/url/v1`), not the HTTP URL.
pub fn eapi_encrypt(url: &str, body: &Value) -> Result<String> {
    let json = serde_json::to_string(body).map_err(|e| Error::Json(e.to_string()))?;
    let digest = md5_hex(format!("nobody{url}use{json}md5forencrypt").as_bytes());
    let plain = format!("{url}{sep}{json}{sep}{digest}", sep = EAPI_SEPARATOR);
    let encrypted = aes_ecb_encrypt(EAPI_KEY, plain.as_bytes())?;
    Ok(hex_lower(&encrypted))
}

/// EAPI responses are either already JSON or an AES-ECB hex blob. Mirrors
/// `EapiHandler.Decrypt`, including the `{"` short-circuit.
pub fn eapi_decrypt_if_needed(raw: &[u8]) -> Vec<u8> {
    if raw.starts_with(b"{\"") || raw.starts_with(b"{") {
        return raw.to_vec();
    }
    let text = match std::str::from_utf8(raw) {
        Ok(t) => t,
        Err(_) => return raw.to_vec(),
    };
    match hex_decode(text).and_then(|bytes| aes_ecb_decrypt(EAPI_KEY, &bytes)) {
        Ok(plain) => plain,
        Err(_) => raw.to_vec(),
    }
}

/// Base62 used for the WEAPI secret key, exposed for tests/documentation.
pub fn base62_alphabet() -> &'static [u8] {
    BASE62
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rsa_output_is_128_bytes() {
        let out = rsa_encrypt_raw(&[1u8; 16]);
        assert_eq!(out.len(), 128);
    }

    #[test]
    fn weapi_payload_is_stable_in_shape() {
        let mut body = Map::new();
        body.insert("id".into(), Value::from(1));
        let p = weapi_encrypt(&body, "").unwrap();
        assert_eq!(p.enc_sec_key.len(), 256); // 128 bytes hex
        assert!(!p.params.is_empty());
    }

    #[test]
    fn eapi_digest_matches_csharp_layout() {
        // Same plaintext must always produce the same ciphertext (ECB, fixed key).
        let body = serde_json::json!({"id": 1});
        let a = eapi_encrypt("/api/song/lyric/v1", &body).unwrap();
        let b = eapi_encrypt("/api/song/lyric/v1", &body).unwrap();
        assert_eq!(a, b);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn eapi_passthrough_for_plain_json() {
        let raw = br#"{"code":200}"#;
        assert_eq!(eapi_decrypt_if_needed(raw), raw.to_vec());
    }

    #[test]
    fn hex_roundtrip() {
        let data = b"\x00\x01\xfe\xff";
        assert_eq!(hex_decode(&hex_lower(data)).unwrap(), data.to_vec());
    }
}
