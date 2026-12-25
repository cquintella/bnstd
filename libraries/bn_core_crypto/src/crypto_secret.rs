// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNCrypto.SecretKey` identity and RFC 3394 key wrapping.

use sha2::{Digest, Sha256};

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

/// An AES key-wrap instance (NIST SP 800-38F KW, the RFC 3394 algorithm) for
/// a 128, 192 or 256-bit KEK, from the `RustCrypto` `aes-kw` crate. Its
/// expanded AES key is erased on drop (`zeroize` feature).
enum KeyWrap {
    Aes128(aes_kw::KwAes128),
    Aes192(aes_kw::KwAes192),
    Aes256(aes_kw::KwAes256),
}

impl KeyWrap {
    fn new(kek: &[u8]) -> Result<Self, CryptoFailure> {
        use aes_kw::cipher::KeyInit;
        let wrap = match kek.len() {
            16 => aes_kw::KwAes128::new_from_slice(kek).ok().map(Self::Aes128),
            24 => aes_kw::KwAes192::new_from_slice(kek).ok().map(Self::Aes192),
            32 => aes_kw::KwAes256::new_from_slice(kek).ok().map(Self::Aes256),
            _ => None,
        };
        wrap.ok_or(CryptoFailure::KeyLength {
            expected: 32,
            actual: kek.len(),
        })
    }

    fn wrap<'a>(&self, key: &[u8], out: &'a mut [u8]) -> Result<&'a [u8], aes_kw::Error> {
        match self {
            Self::Aes128(kw) => kw.wrap_key(key, out),
            Self::Aes192(kw) => kw.wrap_key(key, out),
            Self::Aes256(kw) => kw.wrap_key(key, out),
        }
    }

    fn unwrap<'a>(&self, wrapped: &[u8], out: &'a mut [u8]) -> Result<&'a [u8], aes_kw::Error> {
        match self {
            Self::Aes128(kw) => kw.unwrap_key(wrapped, out),
            Self::Aes192(kw) => kw.unwrap_key(wrapped, out),
            Self::Aes256(kw) => kw.unwrap_key(wrapped, out),
        }
    }
}

/// Bytes of the RFC 3394 integrity block that wrapping prepends.
const KEY_WRAP_IV_LEN: usize = aes_kw::IV_LEN;

/// RFC 3394 AES Key Wrap of `key_data` (at least 16 bytes, a multiple of 8)
/// under `kek`.
///
/// # Errors
/// `KeyLength` for a KEK that is not 16, 24 or 32 bytes; `KeyWrapLength` for
/// key data of another length.
pub fn rfc3394_key_wrap(kek: &[u8], key_data: &[u8]) -> Result<Vec<u8>, CryptoFailure> {
    let wrap = KeyWrap::new(kek)?;
    if key_data.len() < 16 || !key_data.len().is_multiple_of(8) {
        return Err(CryptoFailure::KeyWrapLength);
    }
    let mut out = vec![0u8; key_data.len() + KEY_WRAP_IV_LEN];
    wrap.wrap(key_data, &mut out)
        .map_err(|_| CryptoFailure::KeyWrapLength)?;
    Ok(out)
}

/// RFC 3394 AES Key Unwrap of `wrapped` (at least 24 bytes, a multiple of 8)
/// under `kek`. The key comes back in a buffer erased on drop.
///
/// # Errors
/// `KeyLength` for a KEK that is not 16, 24 or 32 bytes; `KeyWrapLength` for
/// wrapped data of another length; `KeyUnwrapAuth` when the integrity check
/// fails (wrong KEK or altered data).
pub fn rfc3394_key_unwrap(
    kek: &[u8],
    wrapped: &[u8],
) -> Result<zeroize::Zeroizing<Vec<u8>>, CryptoFailure> {
    let wrap = KeyWrap::new(kek)?;
    if wrapped.len() < 24 || !wrapped.len().is_multiple_of(8) {
        return Err(CryptoFailure::KeyWrapLength);
    }
    let mut out = zeroize::Zeroizing::new(vec![0u8; wrapped.len() - KEY_WRAP_IV_LEN]);
    wrap.unwrap(wrapped, &mut out)
        .map_err(|error| match error {
            aes_kw::Error::IntegrityCheckFailed => CryptoFailure::KeyUnwrapAuth,
            aes_kw::Error::InvalidDataSize | aes_kw::Error::InvalidOutputSize { .. } => {
                CryptoFailure::KeyWrapLength
            }
        })?;
    Ok(out)
}

/// One `BNCrypto.SecretKey`: its material and what it is for.
pub struct SecretKeyEntry {
    pub material: crate::locked_memory::LockedSecret,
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
