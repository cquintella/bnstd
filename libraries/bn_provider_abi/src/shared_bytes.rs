// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Cross-provider C-ABI payload for `BNCrypto.Bytes` (`HOST.NativeHandle`).
//!
//! Multiple isolated providers (`bn_crypto`, `bn_web`) create and read
//! `BNCrypto.Bytes` handles across `cdylib` boundaries. Storing a `#[repr(C)]`
//! header + vtable ensures Rust-repr types (`Mutex`, `Vec`) and CRT allocators
//! never cross a dynamic library boundary.

use crate::catalog::generated::provider as txt;
use std::ffi::{CStr, c_void};
use std::sync::Mutex;
use std::sync::atomic::{Ordering, compiler_fence};

use crate::abi_types::bn_ctx;
use crate::host::{destroy_arc_payload, register_arc_payload, resolve_arc_ref};

/// Host ARC class name for `BNCrypto.Bytes`.
pub const CRYPTO_BYTES_ARC_CLASS: &CStr = crate::c_text!(txt::CLASS_BYTES);

/// Magic tag identifying a valid [`SharedBytesHeader`] (`"BNBYTES1"`).
const SHARED_BYTES_MAGIC: u64 = 0x424E_4259_5445_5331;

/// C-ABI vtable for `BNCrypto.Bytes` operations executed inside the defining
/// provider's binary.
#[derive(Debug)]
#[repr(C)]
pub struct SharedBytesVtable {
    /// Returns the current byte length, or `usize::MAX` if invalid/poisoned.
    pub len: unsafe extern "C" fn(payload: *const c_void) -> usize,
    /// Invokes `sink(ptr, len, user_data)` once while holding the buffer lock.
    /// Returns `0` on success, `-1` if invalid/poisoned.
    pub with_slice: unsafe extern "C" fn(
        payload: *const c_void,
        user_data: *mut c_void,
        sink: unsafe extern "C" fn(ptr: *const u8, len: usize, user_data: *mut c_void),
    ) -> i32,
    /// Zeroizes and clears the buffer in place. Returns `0` on success, `-1` if
    /// invalid/poisoned.
    pub zeroize: unsafe extern "C" fn(payload: *const c_void) -> i32,
}

/// `#[repr(C)]` header placed at offset 0 of every `BNCrypto.Bytes` ARC payload.
#[derive(Debug)]
#[repr(C)]
pub struct SharedBytesHeader {
    magic: u64,
    vtable: *const SharedBytesVtable,
}

#[repr(C)]
struct SharedBytesPayload {
    header: SharedBytesHeader,
    data: Mutex<Vec<u8>>,
}

#[allow(
    unsafe_code,
    reason = "volatile zeroization prevents dead-store elimination of key/secret bytes"
)]
fn wipe_bytes(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        // SAFETY: `byte` is a valid mutable reference inside `buf`.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

impl Drop for SharedBytesPayload {
    fn drop(&mut self) {
        if let Ok(buf) = self.data.get_mut() {
            wipe_bytes(buf);
        }
    }
}

#[allow(
    unsafe_code,
    reason = "C ABI vtable method validating payload pointer before dereferencing"
)]
unsafe extern "C" fn vtable_len(payload: *const c_void) -> usize {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let typed = payload.cast::<SharedBytesPayload>();
        if typed.is_null() || !typed.is_aligned() {
            return usize::MAX;
        }
        // SAFETY: `typed` was allocated by `publish_shared_bytes` in this binary,
        // is non-null and aligned, and stays alive for the duration of the call.
        let inner = unsafe { &*typed };
        inner.data.lock().map_or(usize::MAX, |guard| guard.len())
    }))
    .unwrap_or(usize::MAX)
}

#[allow(
    unsafe_code,
    reason = "C ABI vtable method exposing locked slice to caller-provided sink"
)]
unsafe extern "C" fn vtable_with_slice(
    payload: *const c_void,
    user_data: *mut c_void,
    sink: unsafe extern "C" fn(ptr: *const u8, len: usize, user_data: *mut c_void),
) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let typed = payload.cast::<SharedBytesPayload>();
        if typed.is_null() || !typed.is_aligned() {
            return -1;
        }
        // SAFETY: `typed` was allocated by `publish_shared_bytes` in this binary,
        // is non-null and aligned, and stays alive for the duration of the call.
        let inner = unsafe { &*typed };
        let Ok(guard) = inner.data.lock() else {
            return -1;
        };
        let ptr = if guard.is_empty() {
            std::ptr::null()
        } else {
            guard.as_ptr()
        };
        // SAFETY: `sink` is supplied by `read_shared_bytes` and borrows `ptr..ptr+len`
        // strictly for the duration of this call while `guard` is held.
        unsafe { sink(ptr, guard.len(), user_data) };
        0
    }))
    .unwrap_or(-1)
}

#[allow(
    unsafe_code,
    reason = "C ABI vtable method zeroizing payload buffer in place"
)]
unsafe extern "C" fn vtable_zeroize(payload: *const c_void) -> i32 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let typed = payload.cast::<SharedBytesPayload>();
        if typed.is_null() || !typed.is_aligned() {
            return -1;
        }
        // SAFETY: `typed` was allocated by `publish_shared_bytes` in this binary,
        // is non-null and aligned, and stays alive for the duration of the call.
        let inner = unsafe { &*typed };
        let Ok(mut guard) = inner.data.lock() else {
            return -1;
        };
        wipe_bytes(&mut guard);
        0
    }))
    .unwrap_or(-1)
}

static SHARED_BYTES_VTABLE: SharedBytesVtable = SharedBytesVtable {
    len: vtable_len,
    with_slice: vtable_with_slice,
    zeroize: vtable_zeroize,
};

/// Panic-safe ARC destructor for [`SharedBytesPayload`].
///
/// Intentionally not `#[no_mangle]` so multiple statically linked providers
/// can each register their own destructor symbol without link collisions, and
/// dynamically linked providers always free on their own allocator.
pub extern "C" fn destroy_shared_bytes(payload: *mut c_void) {
    std::panic::catch_unwind(|| {
        destroy_arc_payload::<SharedBytesPayload>(payload);
    })
    .unwrap_or_default();
}

/// Registers a new `BNCrypto.Bytes` host ARC handle backed by `data`.
#[must_use]
pub fn publish_shared_bytes(ctx: &bn_ctx, data: Vec<u8>) -> Option<u64> {
    let payload = SharedBytesPayload {
        header: SharedBytesHeader {
            magic: SHARED_BYTES_MAGIC,
            vtable: &raw const SHARED_BYTES_VTABLE,
        },
        data: Mutex::new(data),
    };
    register_arc_payload(ctx, CRYPTO_BYTES_ARC_CLASS, payload, destroy_shared_bytes)
}

#[allow(
    unsafe_code,
    reason = "C ABI: validates SharedBytesHeader magic and vtable pointer before calling"
)]
fn resolve_header(ctx: &bn_ctx, handle: u64) -> Option<(*const c_void, &SharedBytesVtable)> {
    let header = resolve_arc_ref::<SharedBytesHeader>(ctx, handle, CRYPTO_BYTES_ARC_CLASS)?;
    if header.magic != SHARED_BYTES_MAGIC || header.vtable.is_null() || !header.vtable.is_aligned()
    {
        return None;
    }
    // SAFETY: `header.magic` matched and `header.vtable` is non-null and aligned,
    // pointing to a static `SharedBytesVtable` inside the defining provider.
    let vtable = unsafe { &*header.vtable };
    Some((std::ptr::from_ref(header).cast::<c_void>(), vtable))
}

/// Returns a copy of the bytes held by a `BNCrypto.Bytes` handle, or `None` if
/// the handle is invalid, of another class, or poisoned.
#[allow(
    unsafe_code,
    reason = "C ABI: invokes validated SharedBytesVtable::with_slice to copy bytes"
)]
#[must_use]
pub fn read_shared_bytes(ctx: &bn_ctx, handle: u64) -> Option<Vec<u8>> {
    unsafe extern "C" fn copy_sink(ptr: *const u8, len: usize, user_data: *mut c_void) {
        let out = user_data.cast::<Vec<u8>>();
        if out.is_null() || !out.is_aligned() {
            return;
        }
        if len == 0 || ptr.is_null() {
            return;
        }
        // SAFETY: `ptr` and `len` are guaranteed valid by `vtable_with_slice`
        // for the duration of this callback.
        let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
        // SAFETY: `out` points to our local `Vec<u8>` owned by `read_shared_bytes`.
        unsafe { (*out).extend_from_slice(slice) };
    }

    let (payload, vtable) = resolve_header(ctx, handle)?;
    let mut out = Vec::new();
    let out_ptr = (&raw mut out).cast::<c_void>();
    // SAFETY: `payload` and `vtable` were validated by `resolve_header`, and
    // `out_ptr` points to our local `Vec<u8>` for the duration of the call.
    let status = unsafe { (vtable.with_slice)(payload, out_ptr, copy_sink) };
    if status == 0 { Some(out) } else { None }
}

/// Returns the byte length of a `BNCrypto.Bytes` handle, or `None` if invalid
/// or poisoned.
#[allow(
    unsafe_code,
    reason = "C ABI: invokes validated SharedBytesVtable::len"
)]
#[must_use]
pub fn shared_bytes_len(ctx: &bn_ctx, handle: u64) -> Option<usize> {
    let (payload, vtable) = resolve_header(ctx, handle)?;
    // SAFETY: `payload` and `vtable` were validated by `resolve_header`.
    let len = unsafe { (vtable.len)(payload) };
    if len == usize::MAX { None } else { Some(len) }
}

/// Zeroizes and clears a `BNCrypto.Bytes` handle in place. Returns `true` on
/// success and `false` if invalid or poisoned.
#[allow(
    unsafe_code,
    reason = "C ABI: invokes validated SharedBytesVtable::zeroize"
)]
#[must_use]
pub fn zeroize_shared_bytes(ctx: &bn_ctx, handle: u64) -> bool {
    let Some((payload, vtable)) = resolve_header(ctx, handle) else {
        return false;
    };
    // SAFETY: `payload` and `vtable` were validated by `resolve_header`.
    unsafe { (vtable.zeroize)(payload) == 0 }
}
