// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Cryptographic hash functions and streaming (`language/0.7/bncrypto.md`).
//! Provides SHA-2, SHA-3, `BLAKE2b`, and `BLAKE3`, streaming `Hasher`, and file hashing.

use crate::catalog::generated::crypto as txt;
use std::io::Read;

use blake2::Blake2b512;
use sha2::Digest;
use sha2::{Sha256, Sha384, Sha512, Sha512_256};
use sha3::{Sha3_256, Sha3_512};

use crate::crypto_error::CryptoFailure;

pub const HASH_SHA256: i32 = 1;
pub const HASH_SHA384: i32 = 2;
pub const HASH_SHA512: i32 = 3;
pub const HASH_SHA512_256: i32 = 4;
pub const HASH_SHA3_256: i32 = 5;
pub const HASH_SHA3_512: i32 = 6;
pub const HASH_BLAKE2B: i32 = 7;
pub const HASH_BLAKE3: i32 = 8;
pub const HASH_MD5: i32 = 9;
pub const HASH_SHA1: i32 = 10;

/// Operation named in a hash algorithm failure.
const HASH: &str = txt::OP_HASH;

/// Standard algorithm IDs catalogued for `BNCrypto.Alg`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Alg;

impl Alg {
    pub const SHA256: i32 = HASH_SHA256;
    pub const SHA384: i32 = HASH_SHA384;
    pub const SHA512: i32 = HASH_SHA512;
    pub const SHA512_256: i32 = HASH_SHA512_256;
    pub const SHA3_256: i32 = HASH_SHA3_256;
    pub const SHA3_512: i32 = HASH_SHA3_512;
    pub const BLAKE2B: i32 = HASH_BLAKE2B;
    pub const BLAKE3: i32 = HASH_BLAKE3;
    pub const MD5: i32 = HASH_MD5;
    pub const SHA1: i32 = HASH_SHA1;
    pub const HMAC_SHA256: i32 = crate::crypto_mac::MAC_HMAC_SHA256;
    pub const HMAC_SHA384: i32 = crate::crypto_mac::MAC_HMAC_SHA384;
    pub const HMAC_SHA512: i32 = crate::crypto_mac::MAC_HMAC_SHA512;
    pub const BLAKE3_KEYED: i32 = crate::crypto_mac::MAC_BLAKE3_KEYED;
}

enum State {
    Sha256(Sha256),
    Sha384(Sha384),
    Sha512(Sha512),
    Sha512_256(Sha512_256),
    Sha3_256(Sha3_256),
    Sha3_512(Sha3_512),
    Blake2b(Blake2b512),
    Blake3(Box<blake3::Hasher>),
}

/// Incremental cryptographic hash state.
pub struct Hasher {
    state: State,
}

impl std::fmt::Debug for Hasher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hasher").finish_non_exhaustive()
    }
}

impl Hasher {
    /// Creates a new `Hasher` for the given algorithm ID.
    ///
    /// # Errors
    /// Returns `CryptoFailure::Algorithm` if the algorithm is legacy (MD5/SHA1)
    /// without legacy policy enabled, or unrecognized.
    pub fn new(alg: i32) -> Result<Self, CryptoFailure> {
        let state = match alg {
            HASH_SHA256 => State::Sha256(Sha256::new()),
            HASH_SHA384 => State::Sha384(Sha384::new()),
            HASH_SHA512 => State::Sha512(Sha512::new()),
            HASH_SHA512_256 => State::Sha512_256(Sha512_256::new()),
            HASH_SHA3_256 => State::Sha3_256(Sha3_256::new()),
            HASH_SHA3_512 => State::Sha3_512(Sha3_512::new()),
            HASH_BLAKE2B => State::Blake2b(Blake2b512::new()),
            HASH_BLAKE3 => State::Blake3(Box::new(blake3::Hasher::new())),
            HASH_MD5 | HASH_SHA1 => {
                return Err(CryptoFailure::LegacyDisabled { operation: HASH });
            }
            _ => return Err(CryptoFailure::UnsupportedAlgorithm { operation: HASH }),
        };
        Ok(Self { state })
    }

    /// Feeds input bytes into the running hash calculation.
    pub fn update(&mut self, data: &[u8]) {
        match &mut self.state {
            State::Sha256(h) => h.update(data),
            State::Sha384(h) => h.update(data),
            State::Sha512(h) => h.update(data),
            State::Sha512_256(h) => h.update(data),
            State::Sha3_256(h) => h.update(data),
            State::Sha3_512(h) => h.update(data),
            State::Blake2b(h) => h.update(data),
            State::Blake3(h) => {
                let _ = h.update(data);
            }
        }
    }

    /// Finalizes the hash and consumes the hasher, returning the raw digest bytes.
    #[must_use]
    pub fn finish(self) -> Vec<u8> {
        match self.state {
            State::Sha256(h) => h.finalize().to_vec(),
            State::Sha384(h) => h.finalize().to_vec(),
            State::Sha512(h) => h.finalize().to_vec(),
            State::Sha512_256(h) => h.finalize().to_vec(),
            State::Sha3_256(h) => h.finalize().to_vec(),
            State::Sha3_512(h) => h.finalize().to_vec(),
            State::Blake2b(h) => h.finalize().to_vec(),
            State::Blake3(h) => h.finalize().as_bytes().to_vec(),
        }
    }
}

/// Computes the one-shot hash of `data` using `alg`.
///
/// # Errors
/// Returns `CryptoFailure::Algorithm` if `alg` is invalid or unsupported.
pub fn bn_hash(data: &[u8], alg: i32) -> Result<Vec<u8>, CryptoFailure> {
    let mut hasher = Hasher::new(alg)?;
    hasher.update(data);
    Ok(hasher.finish())
}

/// Streams and hashes `file` in 64 KiB segments.
///
/// # Errors
/// Returns `CryptoFailure::FileIo` (`IO_ERROR`) on a read error, or the
/// algorithm failure of [`Hasher::new`].
pub fn bn_hash_file(file: &mut impl Read, alg: i32) -> Result<Vec<u8>, CryptoFailure> {
    let mut hasher = Hasher::new(alg)?;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read_bytes = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(CryptoFailure::FileIo(e.to_string())),
        };
        hasher.update(&buffer[..read_bytes]);
    }
    Ok(hasher.finish())
}
