// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Cryptographic hash functions and streaming (`language/0.6/bncrypto.md`).
//! Provides SHA-2, SHA-3, `BLAKE2b`, and `BLAKE3`, streaming `Hasher`, and file hashing.

use std::ffi::{CStr, c_void};
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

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
const HASH: &str = "BNCrypto.Hash";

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

/// Streams and hashes the contents of `path` in 64 KiB segments.
///
/// # Errors
/// Returns `CryptoFailure::FileIo` (`IO_ERROR`) on file access error, or the
/// algorithm failure of [`Hasher::new`].
pub fn bn_hash_file(fs: &crate::FsPolicy, path: &Path, alg: i32) -> Result<Vec<u8>, CryptoFailure> {
    let mut hasher = Hasher::new(alg)?;
    let mut file = fs
        .open(path, crate::secure_fs::OpenMode::Read)
        .map_err(|e| CryptoFailure::FileIo(e.to_string()))?;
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

const HASHER_ARC_CLASS: &CStr = c"BNCrypto.Hasher";

/// Destructor registered with the core ARC for `BNCrypto.Hasher` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hasher_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::new(Some(hasher))))`.
        drop(unsafe { Box::from_raw(payload.cast::<Mutex<Option<Hasher>>>()) });
    }
}

fn insert_hasher(ctx: *const bn_abi::bn_ctx, hasher: Hasher) -> u64 {
    crate::arc_register(
        ctx,
        HASHER_ARC_CLASS,
        bn_rt_crypto_hasher_destroy,
        Mutex::new(Some(hasher)),
    )
}

fn update_hasher(
    ctx: *const bn_abi::bn_ctx,
    handle: u64,
    data: &[u8],
) -> Result<(), CryptoFailure> {
    let mutex = crate::arc_resolve::<Mutex<Option<Hasher>>>(ctx, HASHER_ARC_CLASS, handle)
        .ok_or(CryptoFailure::Algorithm(0))?;
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let hasher = guard.as_mut().ok_or(CryptoFailure::Algorithm(0))?;
    hasher.update(data);
    Ok(())
}

fn finish_hasher(ctx: *const bn_abi::bn_ctx, handle: u64) -> Result<Vec<u8>, CryptoFailure> {
    let mutex = crate::arc_resolve::<Mutex<Option<Hasher>>>(ctx, HASHER_ARC_CLASS, handle)
        .ok_or(CryptoFailure::Algorithm(0))?;
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let hasher = guard.take().ok_or(CryptoFailure::Algorithm(0))?;
    Ok(hasher.finish())
}

// ---------------------------------------------------------------------------
// C ABI exports for hashes and streaming Hasher
// ---------------------------------------------------------------------------

use std::ffi::c_char;

use crate::crypto_abi::{BN_CRYPTO_INVALID_ARGUMENT, BN_CRYPTO_OK, failed, store};
use crate::{c_str, c_string};

/// C ABI: `Hash(data)` handle helper returning `Bytes` handle directly.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hash_handle(
    ctx: *const bn_abi::bn_ctx,
    data_handle: i64,
    alg: i32,
) -> i64 {
    let Ok(u_handle) = u64::try_from(data_handle) else {
        return 0;
    };
    let Some(bytes) = crate::crypto_bytes::bytes(ctx, u_handle) else {
        return 0;
    };
    match bn_hash(&bytes, alg) {
        Ok(digest) => i64::try_from(store(ctx, digest)).unwrap_or(0),
        Err(err) => {
            failed(ctx, &err);
            0
        }
    }
}

/// C ABI: `Hash(data)` using default SHA-256 algorithm.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hash(ctx: *const bn_abi::bn_ctx, data_handle: u64) -> u64 {
    let Some(bytes) = crate::crypto_bytes::bytes(ctx, data_handle) else {
        return 0;
    };
    match bn_hash(&bytes, 1) {
        Ok(digest) => store(ctx, digest),
        Err(err) => {
            failed(ctx, &err);
            0
        }
    }
}

/// `HashWith` after the options are read: hashes the live buffer `data_handle`
/// and writes the digest handle. A released buffer is `USE_AFTER_RELEASE`.
#[allow(unsafe_code)]
fn hash_handle_status(
    ctx: *const bn_abi::bn_ctx,
    data_handle: u64,
    alg: i32,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let bytes = crate::crypto_bytes::bytes(ctx, data_handle)
        .unwrap_or_else(|| crate::arc_abi::abort_use_after_release());
    match bn_hash(&bytes, alg) {
        Ok(digest) => {
            let handle = store(ctx, digest);
            // SAFETY: `out_handle` was checked non-null at entry; it is the caller's slot.
            unsafe { *out_handle = handle };
            BN_CRYPTO_OK
        }
        Err(err) => failed(ctx, &err),
    }
}

const HASH_OPTS_ALG_OFFSET: usize = 16;

/// C ABI: `HashWith(data, opts)` reading `alg` from `HashOptions` struct pointer.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hash_with(
    ctx: *const bn_abi::bn_ctx,
    data_handle: u64,
    opts_ptr: *const u8,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    if opts_ptr.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    // SAFETY: `opts_ptr` was checked non-null and is the `HashOptions` record the
    // backend laid out; `alg` is its `INT32` at `HASH_OPTS_ALG_OFFSET`.
    let alg = unsafe { crate::crypto_policy::read_option_i32(opts_ptr, HASH_OPTS_ALG_OFFSET) };
    // SAFETY: `opts_ptr` was checked non-null and is the `HashOptions` record the
    // backend laid out.
    let policy = unsafe {
        crate::crypto_policy::read_policy(opts_ptr, crate::crypto_policy::HASH_OPTS_POLICY_OFFSET)
    };
    if let Err(failure) = policy.admits_hash(alg) {
        return failed(ctx, &failure);
    }
    hash_handle_status(ctx, data_handle, alg, out_handle)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hash_with_fields(
    ctx: *const bn_abi::bn_ctx,
    data_handle: u64,
    alg: i64,
    allow_legacy: i32,
    fips_only: i32,
    out_handle: *mut u64,
) -> i32 {
    let Ok(alg) = i32::try_from(alg) else {
        return failed(
            ctx,
            &CryptoFailure::UnsupportedAlgorithm {
                operation: "BNCrypto.HashWith",
            },
        );
    };
    let policy = crate::crypto_policy::CryptoPolicy {
        allow_legacy: allow_legacy != 0,
        fips_only: fips_only != 0,
    };
    if let Err(failure) = policy.admits_hash(alg) {
        return failed(ctx, &failure);
    }
    hash_handle_status(ctx, data_handle, alg, out_handle)
}

/// C ABI: `HashText(text)`. Computes default SHA-256 hex string and returns STRING.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hash_text(
    _ctx: *const bn_abi::bn_ctx,
    text: *const c_char,
) -> *mut c_char {
    let Some(input_str) = c_str(text) else {
        return c_string("");
    };
    let hex = crate::crypto::sha256_hex(input_str.as_bytes());
    c_string(&hex)
}

/// C ABI: `HashFile(path) -> Bytes OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hash_file_default(
    ctx: *const bn_abi::bn_ctx,
    path_ptr: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    bn_rt_crypto_hash_file(ctx, path_ptr, HASH_SHA256, out_handle)
}

/// C ABI: `HashFile(path, alg)`. Streams file and writes `Bytes` handle to `*out_handle`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hash_file(
    ctx: *const bn_abi::bn_ctx,
    path_ptr: *const c_char,
    alg: i32,
    out_handle: *mut u64,
) -> i32 {
    if path_ptr.is_null() || out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(path_str) = c_str(path_ptr) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    match crate::policy::with_fs(|fs| bn_hash_file(fs, Path::new(path_str), alg)) {
        Ok(digest) => {
            let handle = store(ctx, digest);
            // SAFETY: `out_handle` was checked non-null at entry; it is the caller's slot.
            unsafe { *out_handle = handle };
            BN_CRYPTO_OK
        }
        Err(err) => failed(ctx, &err),
    }
}

/// C ABI: `Hasher.NewWith(opts)`: the algorithm and the policy come from the
/// `HashOptions` record.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hasher_new_with(
    ctx: *const bn_abi::bn_ctx,
    opts_ptr: *const u8,
    out_handle: *mut u64,
) -> i32 {
    if opts_ptr.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    // SAFETY: `opts_ptr` was checked non-null and is the `HashOptions` record
    // the backend laid out; `alg` is its `INT32` at `HASH_OPTS_ALG_OFFSET`.
    let alg = unsafe { crate::crypto_policy::read_option_i32(opts_ptr, HASH_OPTS_ALG_OFFSET) };
    // SAFETY: as above; `policy` is at `HASH_OPTS_POLICY_OFFSET`.
    let policy = unsafe {
        crate::crypto_policy::read_policy(opts_ptr, crate::crypto_policy::HASH_OPTS_POLICY_OFFSET)
    };
    if let Err(failure) = policy.admits_hash(alg) {
        return failed(ctx, &failure);
    }
    bn_rt_crypto_hasher_new(ctx, i64::from(alg), out_handle)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hasher_new_fields(
    ctx: *const bn_abi::bn_ctx,
    alg: i64,
    allow_legacy: i32,
    fips_only: i32,
    out_handle: *mut u64,
) -> i32 {
    let Ok(alg_i32) = i32::try_from(alg) else {
        return failed(
            ctx,
            &CryptoFailure::UnsupportedAlgorithm {
                operation: "BNCrypto.Hasher.NewWith",
            },
        );
    };
    let policy = crate::crypto_policy::CryptoPolicy {
        allow_legacy: allow_legacy != 0,
        fips_only: fips_only != 0,
    };
    if let Err(failure) = policy.admits_hash(alg_i32) {
        return failed(ctx, &failure);
    }
    bn_rt_crypto_hasher_new(ctx, alg, out_handle)
}

/// C ABI: `Hasher.New(alg)`. Creates a new Hasher handle.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hasher_new(
    ctx: *const bn_abi::bn_ctx,
    alg: i64,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Ok(alg) = i32::try_from(alg) else {
        return failed(
            ctx,
            &CryptoFailure::UnsupportedAlgorithm {
                operation: "BNCrypto.Hasher.New",
            },
        );
    };
    match Hasher::new(alg) {
        Ok(hasher) => {
            let handle = insert_hasher(ctx, hasher);
            if handle == 0 {
                return BN_CRYPTO_INVALID_ARGUMENT;
            }
            // SAFETY: `out_handle` was checked non-null at entry; it is the caller's slot.
            unsafe { *out_handle = handle };
            BN_CRYPTO_OK
        }
        Err(err) => failed(ctx, &err),
    }
}

/// C ABI: `hasher.Update(data)` using `Bytes` handle.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hasher_update_handle(
    ctx: *const bn_abi::bn_ctx,
    hasher_handle: u64,
    data_handle: u64,
) -> i32 {
    let Some(bytes) = crate::crypto_bytes::bytes(ctx, data_handle) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    match update_hasher(ctx, hasher_handle, &bytes) {
        Ok(()) => BN_CRYPTO_OK,
        Err(err) => failed(ctx, &err),
    }
}

/// C ABI: `hasher.Finish() -> Bytes`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hasher_finish_handle(
    ctx: *const bn_abi::bn_ctx,
    hasher_handle: u64,
) -> u64 {
    let mut out = 0u64;
    let rc = bn_rt_crypto_hasher_finish(ctx, hasher_handle, &raw mut out);
    if rc == 0 { out } else { 0 }
}

/// C ABI: `hasher.Finish()`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hasher_finish(
    ctx: *const bn_abi::bn_ctx,
    hasher_handle: u64,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    match finish_hasher(ctx, hasher_handle) {
        Ok(digest) => {
            let handle = store(ctx, digest);
            if handle == 0 {
                return BN_CRYPTO_INVALID_ARGUMENT;
            }
            // SAFETY: `out_handle` was checked non-null at entry; it is the caller's slot.
            unsafe { *out_handle = handle };
            BN_CRYPTO_OK
        }
        Err(err) => failed(ctx, &err),
    }
}
