// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Typed MAC algorithms and streaming (`language/0.7/bncrypto.md`).
//! Provides HMAC-SHA-256, HMAC-SHA-384, HMAC-SHA-512, and `BLAKE3_KEYED`,
//! constant-time verification, and streaming `MacStream`.

use crate::catalog::generated::crypto as txt;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Sha256, Sha384, Sha512};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::crypto_error::CryptoFailure;

pub const MAC_HMAC_SHA256: i32 = 11;
pub const MAC_HMAC_SHA384: i32 = 12;
pub const MAC_HMAC_SHA512: i32 = 13;
pub const MAC_BLAKE3_KEYED: i32 = 14;

/// The `RustCrypto` HMAC (RFC 2104): it keeps only the SHA-2 states keyed with
/// `key ^ ipad` and `key ^ opad`, which the `zeroize` feature of `sha2` erases
/// on drop. (`SimpleHmac` would keep `key ^ opad` in a plain array.)
type MacHmacSha256 = Hmac<Sha256>;
type MacHmacSha384 = Hmac<Sha384>;
type MacHmacSha512 = Hmac<Sha512>;
/// A keyed BLAKE3 holds the key; `Zeroizing` erases it on drop.
type KeyedBlake3 = Zeroizing<blake3::Hasher>;

enum MacState {
    HmacSha256(MacHmacSha256),
    HmacSha384(MacHmacSha384),
    HmacSha512(MacHmacSha512),
    Blake3(Box<KeyedBlake3>),
}

/// Incremental Message Authentication Code (MAC) state.
pub struct MacStream {
    state: MacState,
}

impl std::fmt::Debug for MacStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacStream").finish_non_exhaustive()
    }
}

impl MacStream {
    /// Creates a new `MacStream` for the given key and algorithm.
    ///
    /// # Errors
    /// Returns `CryptoFailure::Algorithm` if `alg` is unrecognized,
    /// or `CryptoFailure::Key` if the key is invalid for the algorithm.
    pub fn new(key: &[u8], alg: i32) -> Result<Self, CryptoFailure> {
        let state = match alg {
            MAC_HMAC_SHA256 => {
                let mac = MacHmacSha256::new_from_slice(key)
                    .map_err(|_| CryptoFailure::Key(txt::MSG_INVALID_KEY_FOR_HMAC_SHA256))?;
                MacState::HmacSha256(mac)
            }
            MAC_HMAC_SHA384 => {
                let mac = MacHmacSha384::new_from_slice(key)
                    .map_err(|_| CryptoFailure::Key(txt::MSG_INVALID_KEY_FOR_HMAC_SHA384))?;
                MacState::HmacSha384(mac)
            }
            MAC_HMAC_SHA512 => {
                let mac = MacHmacSha512::new_from_slice(key)
                    .map_err(|_| CryptoFailure::Key(txt::MSG_INVALID_KEY_FOR_HMAC_SHA512))?;
                MacState::HmacSha512(mac)
            }
            MAC_BLAKE3_KEYED => {
                let key_array: &[u8; 32] = key.try_into().map_err(|_| {
                    CryptoFailure::Key(txt::MSG_BLAKE3_KEYED_MAC_REQUIRES_A_32_BYTE_KEY)
                })?;
                MacState::Blake3(Box::new(Zeroizing::new(blake3::Hasher::new_keyed(
                    key_array,
                ))))
            }
            _ => return Err(CryptoFailure::Algorithm(alg)),
        };
        Ok(Self { state })
    }

    /// Feeds input bytes into the running MAC calculation.
    pub fn update(&mut self, data: &[u8]) {
        match &mut self.state {
            MacState::HmacSha256(m) => m.update(data),
            MacState::HmacSha384(m) => m.update(data),
            MacState::HmacSha512(m) => m.update(data),
            MacState::Blake3(b) => {
                let _ = b.update(data);
            }
        }
    }

    /// Finalizes the MAC and returns the tag bytes.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        match self.state {
            MacState::HmacSha256(m) => m.finalize().into_bytes().to_vec(),
            MacState::HmacSha384(m) => m.finalize().into_bytes().to_vec(),
            MacState::HmacSha512(m) => m.finalize().into_bytes().to_vec(),
            MacState::Blake3(b) => b.finalize().as_bytes().to_vec(),
        }
    }

    /// Finalizes and verifies the tag in constant time.
    #[must_use]
    pub fn verify(self, tag: &[u8]) -> bool {
        let computed = Zeroizing::new(self.finish());
        if computed.len() != tag.len() {
            return false;
        }
        computed.ct_eq(tag).into()
    }
}

/// Computes the one-shot MAC of `data` under `key` using `alg`.
///
/// # Errors
/// Returns `CryptoFailure::Algorithm` if `alg` is invalid or unsupported,
/// or `CryptoFailure::Key` if `key` is invalid for the algorithm.
pub fn bn_mac(key: &[u8], data: &[u8], alg: i32) -> Result<Vec<u8>, CryptoFailure> {
    let mut stream = MacStream::new(key, alg)?;
    stream.update(data);
    Ok(stream.finish())
}

/// Verifies `tag` against `data` and `key` in constant time.
#[must_use]
pub fn bn_mac_verify(key: &[u8], data: &[u8], tag: &[u8], alg: i32) -> bool {
    let Ok(expected) = bn_mac(key, data, alg).map(Zeroizing::new) else {
        return false;
    };
    if expected.len() != tag.len() {
        return false;
    }
    expected.ct_eq(tag).into()
}

#[cfg(test)]
mod tests {
    use hmac::EagerHash;

    use sha2::{Sha256, Sha384, Sha512};

    use super::KeyedBlake3;

    /// Compiles only when dropping a `T` erases its memory.
    fn erased_on_drop<T: zeroize::ZeroizeOnDrop>() {}

    /// An HMAC holds the SHA-2 states keyed with `key ^ ipad` and `key ^ opad`,
    /// key-equivalent material; a keyed BLAKE3 holds the key itself. Each is
    /// erased when the `MacStream` that owns it goes.
    #[test]
    fn keyed_mac_state_is_erased_on_drop() {
        erased_on_drop::<<Sha256 as EagerHash>::Core>();
        erased_on_drop::<<Sha384 as EagerHash>::Core>();
        erased_on_drop::<<Sha512 as EagerHash>::Core>();
        erased_on_drop::<KeyedBlake3>();
    }
}
