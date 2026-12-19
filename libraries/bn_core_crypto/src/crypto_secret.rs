// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNCrypto.SecretKey` identity and RFC 3394 key wrapping.

use aes_gcm::aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt};
use aes_gcm::aes::{Aes128, Aes192, Aes256};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::crypto_error::CryptoFailure;

/// `KeyId` for `SecretKey`: SHA-256 of `("BNC-KEYID\0" || raw_bytes)` formatted as 64-character lowercase hex.
#[must_use]
pub fn compute_secret_key_id(material: &[u8]) -> String {
    crate::crypto::encode_hex(&secret_key_id_bytes(material))
}

/// The 32 bytes of a `SecretKey`'s `KeyId` (the digest `Id()` writes as hex):
/// what the KEYID section of a `BNC1` envelope holds.
#[must_use]
pub fn secret_key_id_bytes(material: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"BNC-KEYID\0");
    hasher.update(material);
    hasher.finalize().into()
}

const RFC3394_IV: [u8; 8] = [0xA6, 0xA6, 0xA6, 0xA6, 0xA6, 0xA6, 0xA6, 0xA6];

enum AesCipher {
    Aes128(Aes128),
    Aes192(Aes192),
    Aes256(Aes256),
}

impl AesCipher {
    fn new(kek: &[u8]) -> Option<Self> {
        use aes_gcm::aes::cipher::KeyInit;
        match kek.len() {
            16 => Aes128::new_from_slice(kek).ok().map(AesCipher::Aes128),
            24 => Aes192::new_from_slice(kek).ok().map(AesCipher::Aes192),
            32 => Aes256::new_from_slice(kek).ok().map(AesCipher::Aes256),
            _ => None,
        }
    }

    fn encrypt_block(&self, block: &mut [u8; 16]) {
        let b: &mut aes_gcm::aes::cipher::Array<u8, _> = block.into();
        match self {
            AesCipher::Aes128(c) => c.encrypt_block(b),
            AesCipher::Aes192(c) => c.encrypt_block(b),
            AesCipher::Aes256(c) => c.encrypt_block(b),
        }
    }

    fn decrypt_block(&self, block: &mut [u8; 16]) {
        let b: &mut aes_gcm::aes::cipher::Array<u8, _> = block.into();
        match self {
            AesCipher::Aes128(c) => c.decrypt_block(b),
            AesCipher::Aes192(c) => c.decrypt_block(b),
            AesCipher::Aes256(c) => c.decrypt_block(b),
        }
    }
}

/// RFC 3394 AES Key Wrap.
#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn rfc3394_key_wrap(kek: &[u8], key_data: &[u8]) -> Result<Vec<u8>, CryptoFailure> {
    let cipher = AesCipher::new(kek).ok_or(CryptoFailure::KeyLength {
        expected: 32,
        actual: kek.len(),
    })?;
    if key_data.len() < 16 || !key_data.len().is_multiple_of(8) {
        return Err(CryptoFailure::KeyWrapLength);
    }
    let n = key_data.len() / 8;
    let mut a = RFC3394_IV;
    let mut r: Vec<[u8; 8]> = Vec::with_capacity(n);
    for chunk in key_data.chunks_exact(8) {
        let mut block = [0u8; 8];
        block.copy_from_slice(chunk);
        r.push(block);
    }

    let mut buf = [0u8; 16];
    for j in 0..6 {
        for i in 1..=n {
            buf[..8].copy_from_slice(&a);
            buf[8..].copy_from_slice(&r[i - 1]);
            cipher.encrypt_block(&mut buf);
            let t = (n * j + i) as u64;
            let mut msb = [0u8; 8];
            msb.copy_from_slice(&buf[..8]);
            let msb_int = u64::from_be_bytes(msb) ^ t;
            a = msb_int.to_be_bytes();
            r[i - 1].copy_from_slice(&buf[8..]);
        }
    }

    let mut out = Vec::with_capacity((n + 1) * 8);
    out.extend_from_slice(&a);
    for block in r {
        out.extend_from_slice(&block);
    }
    Ok(out)
}

/// RFC 3394 AES Key Unwrap.
#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn rfc3394_key_unwrap(kek: &[u8], wrapped: &[u8]) -> Result<Vec<u8>, CryptoFailure> {
    let cipher = AesCipher::new(kek).ok_or(CryptoFailure::KeyLength {
        expected: 32,
        actual: kek.len(),
    })?;
    if wrapped.len() < 24 || !wrapped.len().is_multiple_of(8) {
        return Err(CryptoFailure::KeyWrapLength);
    }
    let n = (wrapped.len() / 8) - 1;
    let mut a = [0u8; 8];
    a.copy_from_slice(&wrapped[..8]);
    let mut r: Vec<[u8; 8]> = Vec::with_capacity(n);
    for chunk in wrapped[8..].chunks_exact(8) {
        let mut block = [0u8; 8];
        block.copy_from_slice(chunk);
        r.push(block);
    }

    let mut buf = [0u8; 16];
    for j in (0..6).rev() {
        for i in (1..=n).rev() {
            let t = (n * j + i) as u64;
            let a_int = u64::from_be_bytes(a) ^ t;
            buf[..8].copy_from_slice(&a_int.to_be_bytes());
            buf[8..].copy_from_slice(&r[i - 1]);
            cipher.decrypt_block(&mut buf);
            a.copy_from_slice(&buf[..8]);
            r[i - 1].copy_from_slice(&buf[8..]);
        }
    }

    if a.as_slice().ct_eq(&RFC3394_IV).into() {
        let mut out = zeroize::Zeroizing::new(Vec::with_capacity(n * 8));
        for block in r {
            out.extend_from_slice(&block);
        }
        Ok(out.to_vec())
    } else {
        Err(CryptoFailure::KeyUnwrapAuth)
    }
}

/// One `BNCrypto.SecretKey`: its material and what it is for.
pub struct SecretKeyEntry {
    pub material: zeroize::Zeroizing<Vec<u8>>,
    pub bits: usize,
    pub purpose: String,
    pub alg: String,
    pub zeroized: bool,
}

/// The material is redacted: a formatted entry never shows secret bytes.
impl std::fmt::Debug for SecretKeyEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretKeyEntry")
            .field("bits", &self.bits)
            .field("purpose", &self.purpose)
            .field("alg", &self.alg)
            .field("zeroized", &self.zeroized)
            .finish_non_exhaustive()
    }
}
