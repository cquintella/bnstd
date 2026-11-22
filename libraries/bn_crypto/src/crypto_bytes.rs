// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNCrypto.Bytes` ARC payload and accessors. Every `BNCrypto.Bytes` of both
//! backends and of `BNWeb` lives in the core ARC under `"BNCrypto.Bytes"` with
//! `Mutex<Vec<u8>>` payload.

use bn_abi::bn_ctx;
use std::ffi::{CStr, c_void};
use std::sync::{Mutex, PoisonError};
use zeroize::Zeroize;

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
