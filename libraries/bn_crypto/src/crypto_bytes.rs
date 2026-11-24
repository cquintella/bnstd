// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNCrypto.Bytes` ARC payload, accessors, and C ABI entry points. Every
//! `BNCrypto.Bytes` of both backends and of `BNWeb` lives in the core ARC
//! under `"BNCrypto.Bytes"` with `Mutex<Vec<u8>>` payload.

use bn_abi::bn_ctx;
use std::ffi::{CStr, c_char, c_void};
use std::sync::{Mutex, PoisonError};
use zeroize::Zeroize;

use crate::crypto::{constant_time_equals, decode_hex, encode_hex};
use crate::crypto_abi::{
    BN_CRYPTO_INVALID_ARGUMENT, BN_CRYPTO_INVALID_HANDLE, BN_CRYPTO_OK, failed,
};
use crate::{c_str, c_string};

pub const CRYPTO_BYTES_ARC_CLASS: &CStr = c"BNCrypto.Bytes";

/// Destructor registered with the core ARC for `BNCrypto.Bytes` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::new(bytes)))`.
        let boxed = unsafe { Box::from_raw(payload.cast::<Mutex<Vec<u8>>>()) };
        if let Ok(mut guard) = boxed.into_inner() {
            guard.zeroize();
        }
    }
}

pub fn store(ctx: *const bn_ctx, bytes: Vec<u8>) -> u64 {
    crate::arc_register(
        ctx,
        CRYPTO_BYTES_ARC_CLASS,
        bn_rt_crypto_bytes_destroy,
        Mutex::new(bytes),
    )
}

pub fn with_bytes<T>(
    ctx: *const bn_ctx,
    handle: u64,
    operation: impl FnOnce(&Vec<u8>) -> T,
) -> Option<T> {
    let mutex = crate::arc_resolve::<Mutex<Vec<u8>>>(ctx, CRYPTO_BYTES_ARC_CLASS, handle)?;
    let guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    Some(operation(&guard))
}

/// A copy of the bytes behind `handle`, or `None` when it is unknown or
/// released.
#[must_use]
pub fn bytes(ctx: *const bn_ctx, handle: u64) -> Option<Vec<u8>> {
    with_bytes(ctx, handle, Clone::clone)
}

/// The length of the bytes behind `handle`, or `None` when it is unknown.
#[must_use]
pub fn bytes_len(ctx: *const bn_ctx, handle: u64) -> Option<usize> {
    with_bytes(ctx, handle, Vec::len)
}

/// Overwrites the bytes behind `handle` with zeros, keeping its length;
/// `false` when it is unknown.
#[must_use]
pub fn zeroize_bytes(ctx: *const bn_ctx, handle: u64) -> bool {
    let Some(mutex) = crate::arc_resolve::<Mutex<Vec<u8>>>(ctx, CRYPTO_BYTES_ARC_CLASS, handle)
    else {
        return false;
    };
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    guard.as_mut_slice().zeroize();
    true
}

/// Stores the UTF-8 bytes of `text` and returns the handle. A null pointer or
/// an argument that is not a BN STRING is refused and returns no
/// handle (0), so a later use of it is `USE_AFTER_RELEASE`.
#[allow(unsafe_code)] // C ABI: STRING in, opaque handle out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_from_text(ctx: *const bn_ctx, text: *const c_char) -> u64 {
    match c_str(text) {
        Some(text) => store(ctx, text.as_bytes().to_vec()),
        None => 0,
    }
}

/// Decodes `text` as hex into a new buffer. Writes the handle through `out` and
/// returns [`BN_CRYPTO_OK`], or leaves `out` untouched and returns
/// [`BN_CRYPTO_INVALID_ARGUMENT`] when the string is not even-length hex.
#[allow(unsafe_code)] // C ABI: STRING in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_from_hex(
    ctx: *const bn_ctx,
    text: *const c_char,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(text) = c_str(text) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Utf8);
    };
    let Some(decoded) = decode_hex(text) else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Hex(text.to_owned()),
        );
    };
    let handle = store(ctx, decoded);
    if handle == 0 {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Byte length of `handle`, or `-1` when the handle is unknown.
#[allow(unsafe_code)] // C ABI: opaque handle in, length out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_length(ctx: *const bn_ctx, handle: u64) -> i64 {
    bytes_len(ctx, handle)
        .and_then(|len| i64::try_from(len).ok())
        .unwrap_or(-1)
}

/// Lowercase hex of `handle` as a freshly allocated NUL-terminated string,
/// owned by the caller. An unknown handle yields `""`.
#[allow(unsafe_code)] // C ABI: owned UTF-8 STRING.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_to_hex(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    let hex = with_bytes(ctx, handle, |buf| encode_hex(buf));
    c_string(&hex.unwrap_or_default())
}

/// Explicitly zeroizes the buffer memory in `handle`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_zeroize(ctx: *const bn_ctx, handle: u64) -> i32 {
    if zeroize_bytes(ctx, handle) {
        BN_CRYPTO_OK
    } else {
        BN_CRYPTO_INVALID_HANDLE
    }
}

/// Compares two `Bytes` buffers in constant time without short-circuiting.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_constant_time_equals(
    ctx: *const bn_ctx,
    a: u64,
    b: u64,
) -> i32 {
    match (bytes(ctx, a), bytes(ctx, b)) {
        (Some(a_buf), Some(b_buf)) => i32::from(constant_time_equals(&a_buf, &b_buf)),
        _ => 0,
    }
}

/// A sub-range of a buffer. Out-of-range is rejected rather than clamped, so a
/// bad offset can never yield a short buffer that looks like a key.
#[allow(unsafe_code)] // C ABI: opaque handle in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_slice(
    ctx: *const bn_ctx,
    data: u64,
    start: i64,
    length: i64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(data) = bytes(ctx, data) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    let range = usize::try_from(start)
        .ok()
        .zip(usize::try_from(length).ok())
        .and_then(|(from, count)| Some((from, from.checked_add(count)?)))
        .filter(|(_, end)| *end <= data.len());
    let Some((start, end)) = range else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Slice {
                start,
                length,
                size: data.len(),
            },
        );
    };
    let handle = store(ctx, data[start..end].to_vec());
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}
