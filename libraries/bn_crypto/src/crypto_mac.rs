// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Typed MAC algorithms and streaming (`language/0.6/bncrypto.md`).
//! Provides HMAC-SHA-256, HMAC-SHA-384, HMAC-SHA-512, and `BLAKE3_KEYED`,
//! constant-time verification, and streaming `MacStream`.

use std::ffi::{CStr, c_void};
use std::sync::{Mutex, PoisonError};

use hmac::{Mac, SimpleHmac};
use sha2::{Sha256, Sha384, Sha512};
use subtle::ConstantTimeEq;

use crate::crypto_error::CryptoFailure;

pub const MAC_HMAC_SHA256: i32 = 11;
pub const MAC_HMAC_SHA384: i32 = 12;
pub const MAC_HMAC_SHA512: i32 = 13;
pub const MAC_BLAKE3_KEYED: i32 = 14;

enum MacState {
    HmacSha256(SimpleHmac<Sha256>),
    HmacSha384(SimpleHmac<Sha384>),
    HmacSha512(SimpleHmac<Sha512>),
    Blake3(Box<blake3::Hasher>),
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
                let mac = SimpleHmac::<Sha256>::new_from_slice(key)
                    .map_err(|_| CryptoFailure::Key("invalid key for HMAC-SHA256"))?;
                MacState::HmacSha256(mac)
            }
            MAC_HMAC_SHA384 => {
                let mac = SimpleHmac::<Sha384>::new_from_slice(key)
                    .map_err(|_| CryptoFailure::Key("invalid key for HMAC-SHA384"))?;
                MacState::HmacSha384(mac)
            }
            MAC_HMAC_SHA512 => {
                let mac = SimpleHmac::<Sha512>::new_from_slice(key)
                    .map_err(|_| CryptoFailure::Key("invalid key for HMAC-SHA512"))?;
                MacState::HmacSha512(mac)
            }
            MAC_BLAKE3_KEYED => {
                let key_array: &[u8; 32] = key
                    .try_into()
                    .map_err(|_| CryptoFailure::Key("BLAKE3 keyed MAC requires a 32-byte key"))?;
                MacState::Blake3(Box::new(blake3::Hasher::new_keyed(key_array)))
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
        let computed = self.finish();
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
    let Ok(expected) = bn_mac(key, data, alg) else {
        return false;
    };
    if expected.len() != tag.len() {
        return false;
    }
    expected.ct_eq(tag).into()
}

const MAC_STREAM_ARC_CLASS: &CStr = c"BNCrypto.MacStream";

/// Destructor registered with the core ARC for `BNCrypto.MacStream` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::new(Some(stream))))`.
        drop(unsafe { Box::from_raw(payload.cast::<Mutex<Option<MacStream>>>()) });
    }
}

fn insert_mac_stream(ctx: *const bn_abi::bn_ctx, stream: MacStream) -> u64 {
    crate::arc_register(
        ctx,
        MAC_STREAM_ARC_CLASS,
        bn_rt_crypto_mac_stream_destroy,
        Mutex::new(Some(stream)),
    )
}

fn update_mac_stream(
    ctx: *const bn_abi::bn_ctx,
    handle: u64,
    data: &[u8],
) -> Result<(), CryptoFailure> {
    let mutex = crate::arc_resolve::<Mutex<Option<MacStream>>>(ctx, MAC_STREAM_ARC_CLASS, handle)
        .ok_or(CryptoFailure::Algorithm(0))?;
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let stream = guard.as_mut().ok_or(CryptoFailure::Algorithm(0))?;
    stream.update(data);
    Ok(())
}

fn finish_mac_stream(ctx: *const bn_abi::bn_ctx, handle: u64) -> Result<Vec<u8>, CryptoFailure> {
    let mutex = crate::arc_resolve::<Mutex<Option<MacStream>>>(ctx, MAC_STREAM_ARC_CLASS, handle)
        .ok_or(CryptoFailure::Algorithm(0))?;
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let stream = guard.take().ok_or(CryptoFailure::Algorithm(0))?;
    Ok(stream.finish())
}

fn verify_mac_stream(ctx: *const bn_abi::bn_ctx, handle: u64, tag: &[u8]) -> bool {
    let Some(mutex) =
        crate::arc_resolve::<Mutex<Option<MacStream>>>(ctx, MAC_STREAM_ARC_CLASS, handle)
    else {
        return false;
    };
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(stream) = guard.take() else {
        return false;
    };
    stream.verify(tag)
}

// ---------------------------------------------------------------------------
// C ABI exports for MAC and streaming MacStream
// ---------------------------------------------------------------------------

use crate::crypto_abi::{BN_CRYPTO_INVALID_ARGUMENT, BN_CRYPTO_OK, failed, store};

/// C ABI: `VerifyMac(key, data, tag)` handle helper.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_verify_handle(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    data_handle: u64,
    tag_handle: u64,
) -> i32 {
    let Ok(key_bytes) =
        crate::crypto_abi::any_key_material(ctx, key_handle, crate::catalog::text("op.verify_mac"))
    else {
        // A zeroized or unknown key authenticates nothing (fail-closed).
        return 0;
    };
    let Some(data_bytes) = crate::crypto_bytes::bytes(ctx, data_handle) else {
        return 0;
    };
    let Some(tag_bytes) = crate::crypto_bytes::bytes(ctx, tag_handle) else {
        return 0;
    };
    i32::from(bn_mac_verify(
        &key_bytes,
        &data_bytes,
        &tag_bytes,
        MAC_HMAC_SHA256,
    ))
}

const MAC_OPTS_ALG_OFFSET: usize = 16;

/// C ABI: `Mac(key, data) -> Bytes OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_default(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    data_handle: u64,
    out_handle: *mut u64,
) -> i32 {
    bn_rt_crypto_mac_with(ctx, key_handle, data_handle, std::ptr::null(), out_handle)
}

/// C ABI: `MacWith(key, data, opts)`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_with(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    data_handle: u64,
    opts_ptr: *const u8,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let operation = crate::catalog::text("op.mac");
    let key_bytes = match crate::crypto_abi::any_key_material(ctx, key_handle, operation) {
        Ok(material) => material,
        Err(failure) => return failed(ctx, &failure),
    };
    let Some(data_bytes) = crate::crypto_bytes::bytes(ctx, data_handle) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    let alg = if opts_ptr.is_null() {
        MAC_HMAC_SHA256
    } else {
        // SAFETY: `opts_ptr` is the non-null `MacOptions` record the backend laid
        // out; `alg` is its `INT32` at `MAC_OPTS_ALG_OFFSET`.
        unsafe { crate::crypto_policy::read_option_i32(opts_ptr, MAC_OPTS_ALG_OFFSET) }
    };
    // SAFETY: `opts_ptr` is null or the `MacOptions` record the backend laid out.
    let policy = unsafe {
        crate::crypto_policy::read_policy(opts_ptr, crate::crypto_policy::MAC_OPTS_POLICY_OFFSET)
    };
    if let Err(failure) = policy.admits_mac(alg) {
        return failed(ctx, &failure);
    }
    match bn_mac(&key_bytes, &data_bytes, alg) {
        Ok(tag) => {
            let handle = store(ctx, tag);
            // SAFETY: `out_handle` was checked non-null at entry; it is the caller's slot.
            unsafe { *out_handle = handle };
            BN_CRYPTO_OK
        }
        Err(err) => failed(ctx, &err),
    }
}

/// C ABI: `MacStream.NewWith(key, opts)`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_new_with(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    opts_ptr: *const u8,
    out_handle: *mut u64,
) -> i32 {
    let alg = if opts_ptr.is_null() {
        MAC_HMAC_SHA256
    } else {
        // SAFETY: `opts_ptr` is the non-null `MacOptions` record the backend laid
        // out; `alg` is its `INT32` at `MAC_OPTS_ALG_OFFSET`.
        unsafe { crate::crypto_policy::read_option_i32(opts_ptr, MAC_OPTS_ALG_OFFSET) }
    };
    // SAFETY: `opts_ptr` is null or the `MacOptions` record the backend laid out.
    let policy = unsafe {
        crate::crypto_policy::read_policy(opts_ptr, crate::crypto_policy::MAC_OPTS_POLICY_OFFSET)
    };
    if let Err(failure) = policy.admits_mac(alg) {
        return failed(ctx, &failure);
    }
    bn_rt_crypto_mac_stream_new(ctx, key_handle, alg, out_handle)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_with_fields(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    data_handle: u64,
    alg: i64,
    allow_legacy: i32,
    fips_only: i32,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Ok(alg) = i32::try_from(alg) else {
        return failed(
            ctx,
            &CryptoFailure::UnsupportedAlgorithm {
                operation: "BNCrypto.MacWith",
            },
        );
    };
    let policy = crate::crypto_policy::CryptoPolicy {
        allow_legacy: allow_legacy != 0,
        fips_only: fips_only != 0,
    };
    if let Err(failure) = policy.admits_mac(alg) {
        return failed(ctx, &failure);
    }
    let operation = crate::catalog::text("op.mac");
    let key_bytes = match crate::crypto_abi::any_key_material(ctx, key_handle, operation) {
        Ok(material) => material,
        Err(failure) => return failed(ctx, &failure),
    };
    let Some(data_bytes) = crate::crypto_bytes::bytes(ctx, data_handle) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    match bn_mac(&key_bytes, &data_bytes, alg) {
        Ok(tag) => {
            let handle = store(ctx, tag);
            // SAFETY: `out_handle` was checked non-null at entry; it is the caller's slot.
            unsafe { *out_handle = handle };
            BN_CRYPTO_OK
        }
        Err(err) => failed(ctx, &err),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_new_fields(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    alg: i64,
    allow_legacy: i32,
    fips_only: i32,
    out_handle: *mut u64,
) -> i32 {
    let Ok(alg) = i32::try_from(alg) else {
        return failed(
            ctx,
            &CryptoFailure::UnsupportedAlgorithm {
                operation: "BNCrypto.MacStream.NewWith",
            },
        );
    };
    let policy = crate::crypto_policy::CryptoPolicy {
        allow_legacy: allow_legacy != 0,
        fips_only: fips_only != 0,
    };
    if let Err(failure) = policy.admits_mac(alg) {
        return failed(ctx, &failure);
    }
    bn_rt_crypto_mac_stream_new(ctx, key_handle, alg, out_handle)
}

/// C ABI: `MacStream.New(key) -> MacStream OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_new_default(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    out_handle: *mut u64,
) -> i32 {
    bn_rt_crypto_mac_stream_new(ctx, key_handle, MAC_HMAC_SHA256, out_handle)
}

/// C ABI: `MacStream.New(key, alg)`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_new(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    alg: i32,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let key_bytes = match crate::crypto_abi::any_key_material(
        ctx,
        key_handle,
        crate::catalog::text("op.mac_stream_new"),
    ) {
        Ok(material) => material,
        Err(failure) => return failed(ctx, &failure),
    };
    match MacStream::new(&key_bytes, alg) {
        Ok(stream) => {
            let handle = insert_mac_stream(ctx, stream);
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

/// C ABI: `MacStream.Update(data_handle)`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_update_handle(
    ctx: *const bn_abi::bn_ctx,
    stream_handle: u64,
    data_handle: u64,
) -> i32 {
    let Some(data_bytes) = crate::crypto_bytes::bytes(ctx, data_handle) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    match update_mac_stream(ctx, stream_handle, &data_bytes) {
        Ok(()) => BN_CRYPTO_OK,
        Err(err) => failed(ctx, &err),
    }
}

/// C ABI: `MacStream.Finish() -> Bytes`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_finish_handle(
    ctx: *const bn_abi::bn_ctx,
    stream_handle: u64,
) -> u64 {
    let mut out = 0u64;
    let rc = bn_rt_crypto_mac_stream_finish(ctx, stream_handle, &raw mut out);
    if rc == 0 { out } else { 0 }
}

/// C ABI: `MacStream.Finish()`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_finish(
    ctx: *const bn_abi::bn_ctx,
    stream_handle: u64,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    match finish_mac_stream(ctx, stream_handle) {
        Ok(tag) => {
            let handle = store(ctx, tag);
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

/// C ABI: `MacStream.Verify(tag_handle)`. Returns 1 for match, 0 for mismatch/error.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_mac_stream_verify(
    ctx: *const bn_abi::bn_ctx,
    stream_handle: u64,
    tag_handle: u64,
) -> i32 {
    let Some(tag_bytes) = crate::crypto_bytes::bytes(ctx, tag_handle) else {
        return 0;
    };
    i32::from(verify_mac_stream(ctx, stream_handle, &tag_bytes))
}
