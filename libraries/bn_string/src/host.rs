// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Checked `bn_host_v1` table access, string marshalling, ARC handle lifecycle,
//! and static-text `stop` reporting for both static and dynamically loaded
//! `BNString` providers.

use std::ffi::{CStr, c_char, c_void};
use std::mem::{offset_of, size_of};
use std::ptr;

use crate::abi_types::{
    ABI_VERSION, BN_OK, BN_STOP, BnArcRegister, BnArcResolve, BnLibraryDestructor, BnStringBytes,
    BnStringNew, HOST_STRING_MAX_BYTES, bn_ctx, bn_host_v1, host_table_has_slot,
};

/// Diagnostic code name for allocation-limit stops (`bn_diag::library_stop`).
pub(crate) const DIAG_ALLOCATION_TOO_LARGE: &CStr = c"ALLOCATION_TOO_LARGE";
/// Empty static C string for unused report fields.
const EMPTY_CSTR: &CStr = c"";

/// End offset of the `arc_register` slot in `bn_host_v1`.
const SLOT_ARC_REGISTER: usize = offset_of!(bn_host_v1, arc_register) + size_of::<BnArcRegister>();
/// End offset of the `arc_resolve` slot in `bn_host_v1`.
const SLOT_ARC_RESOLVE: usize = offset_of!(bn_host_v1, arc_resolve) + size_of::<BnArcResolve>();
/// End offset of the `string_bytes` slot in `bn_host_v1`.
const SLOT_STRING_BYTES: usize = offset_of!(bn_host_v1, string_bytes) + size_of::<BnStringBytes>();
/// End offset of the `string_new` slot in `bn_host_v1`.
const SLOT_STRING_NEW: usize = offset_of!(bn_host_v1, string_new) + size_of::<BnStringNew>();

/// Validated non-null call context and host table reference for one ABI call.
pub(crate) struct HostView<'a> {
    pub(crate) host: &'a bn_host_v1,
    pub(crate) host_context: *mut c_void,
}

/// Validates `ctx` and verifies that `(*ctx).host` serves [`ABI_VERSION`] and
/// covers at least `required_slot_end` readable bytes.
#[allow(
    unsafe_code,
    reason = "C ABI: validates context and host table pointers before dereferencing"
)]
pub(crate) fn host_view<'a>(ctx: *const bn_ctx, required_slot_end: usize) -> Option<HostView<'a>> {
    if ctx.is_null() {
        return None;
    }
    // SAFETY: `ctx` is non-null and borrowed for the duration of the ABI call.
    let ctx_ref = unsafe { &*ctx };
    let min_ctx_size = u32::try_from(size_of::<bn_ctx>()).ok()?;
    if ctx_ref.abi_version != ABI_VERSION || ctx_ref.size < min_ctx_size || ctx_ref.host.is_null() {
        return None;
    }
    // SAFETY: `ctx_ref.host` is non-null; the first two u32 fields (`abi_version`,
    // `size`) are the fixed prefix of every `bn_host_v1` table.
    let header_ptr = ctx_ref.host.cast::<u32>();
    // SAFETY: `abi_version` is at offset 0 of `bn_host_v1`.
    let host_abi_version = unsafe { header_ptr.read() };
    // SAFETY: `size` is the second `u32` (offset 4) of every `bn_host_v1`.
    let size_ptr = unsafe { header_ptr.add(1) };
    // SAFETY: `size_ptr` points to the readable `size` field of `bn_host_v1`.
    let host_size = unsafe { size_ptr.read() };
    if !host_table_has_slot(host_abi_version, host_size, required_slot_end) {
        return None;
    }
    // SAFETY: `host_size` covers `required_slot_end`, and callers only read
    // slots at or below `required_slot_end` on a valid `bn_host_v1` prefix.
    let host = unsafe { &*ctx_ref.host };
    Some(HostView {
        host,
        host_context: ctx_ref.host_context,
    })
}

/// Borrows the exact UTF-8 slice of a host `STRING` argument via
/// `bn_host_v1::string_bytes`, preserving empty strings and embedded U+0000.
#[allow(
    unsafe_code,
    reason = "C ABI: invokes host string_bytes and constructs a bounded UTF-8 slice"
)]
pub(crate) fn read_host_string<'a>(ctx: *const bn_ctx, text: *const c_char) -> Option<&'a str> {
    let view = host_view(ctx, SLOT_STRING_BYTES)?;
    let mut bytes: *const u8 = ptr::null();
    let mut byte_len: u64 = 0;
    let status =
        (view.host.string_bytes)(view.host_context, text, &raw mut bytes, &raw mut byte_len);
    if status != BN_OK {
        return None;
    }
    let count = usize::try_from(byte_len).ok()?;
    if count == 0 {
        return Some("");
    }
    if bytes.is_null() {
        return None;
    }
    // SAFETY: `string_bytes` returned `BN_OK` and guarantees `bytes` points to
    // `count` valid UTF-8 bytes borrowed for the duration of the call.
    let slice = unsafe { std::slice::from_raw_parts(bytes, count) };
    std::str::from_utf8(slice).ok()
}

/// Allocates a host-owned `STRING` copying `text` via `bn_host_v1::string_new`.
#[allow(
    unsafe_code,
    reason = "C ABI: invokes host string_new with a validated byte span"
)]
pub(crate) fn alloc_host_string(ctx: *const bn_ctx, text: &str) -> Option<*mut c_char> {
    if text.len() > HOST_STRING_MAX_BYTES {
        return None;
    }
    let view = host_view(ctx, SLOT_STRING_NEW)?;
    let length = i64::try_from(text.len()).ok()?;
    let bytes = if text.is_empty() {
        ptr::null()
    } else {
        text.as_ptr()
    };
    let mut out: *mut c_char = ptr::null_mut();
    let status = (view.host.string_new)(view.host_context, bytes, length, &raw mut out);
    if status != BN_OK || out.is_null() {
        return None;
    }
    Some(out)
}

/// Registers a boxed payload in the host's core ARC table. Drops the payload
/// immediately if registration fails, preventing leaks.
#[allow(
    unsafe_code,
    reason = "C ABI: transfers a heap payload to host ARC with its matching destructor"
)]
pub(crate) fn register_arc_payload<T>(
    ctx: *const bn_ctx,
    class: &'static CStr,
    payload: T,
    destructor: BnLibraryDestructor,
) -> Option<u64> {
    let view = host_view(ctx, SLOT_ARC_REGISTER)?;
    let raw = Box::into_raw(Box::new(payload));
    let handle = (view.host.arc_register)(
        view.host_context,
        class.as_ptr(),
        raw.cast::<c_void>(),
        Some(destructor),
    );
    if handle == 0 {
        // SAFETY: `arc_register` failed and did not take ownership of `raw`.
        drop(unsafe { Box::from_raw(raw) });
        return None;
    }
    Some(handle)
}

/// Resolves an ARC handle of `class` to a shared reference to its payload.
#[allow(
    unsafe_code,
    reason = "C ABI: host ARC guarantees payload type and liveness for the call"
)]
pub(crate) fn resolve_arc_ref<'a, T>(
    ctx: *const bn_ctx,
    handle: u64,
    class: &'static CStr,
) -> Option<&'a T> {
    if handle == 0 {
        return None;
    }
    let view = host_view(ctx, SLOT_ARC_RESOLVE)?;
    let raw = (view.host.arc_resolve)(view.host_context, handle, class.as_ptr());
    if raw.is_null() {
        return None;
    }
    // SAFETY: `arc_resolve` verified `handle` belongs to `class` and stays
    // alive for the duration of this native call.
    Some(unsafe { &*raw.cast::<T>() })
}

/// Resolves an ARC handle of `class` to a mutable reference to its payload.
///
/// Native handles cannot cross `ASYNC` task boundaries (0.7.md), so one call
/// has exclusive mutable access to its receiver payload.
#[allow(
    unsafe_code,
    reason = "C ABI: host ARC guarantees single-task mutable access to the handle payload"
)]
pub(crate) fn resolve_arc_mut<'a, T>(
    ctx: *const bn_ctx,
    handle: u64,
    class: &'static CStr,
) -> Option<&'a mut T> {
    if handle == 0 {
        return None;
    }
    let view = host_view(ctx, SLOT_ARC_RESOLVE)?;
    let raw = (view.host.arc_resolve)(view.host_context, handle, class.as_ptr());
    if raw.is_null() {
        return None;
    }
    // SAFETY: `arc_resolve` verified `handle` belongs to `class` and native
    // handles are non-Send across tasks.
    Some(unsafe { &mut *raw.cast::<T>() })
}

/// Destroys a boxed payload passed back by the host ARC when the last strong
/// reference ends. Null is a no-op.
#[allow(
    unsafe_code,
    reason = "C ABI: reclaims the Box allocated by register_arc_payload"
)]
pub(crate) fn destroy_arc_payload<T>(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }
    // SAFETY: `payload` came from `Box::into_raw` in `register_arc_payload`
    // and the host ARC invokes the destructor at most once.
    drop(unsafe { Box::from_raw(payload.cast::<T>()) });
}

/// Records a `BN_STOP` diagnostic directly in `(*ctx).report` using static C
/// string pointers so both `staticlib` and `cdylib` work without cross-binary
/// report tables or memory leaks.
#[allow(
    unsafe_code,
    reason = "C ABI: writes static diagnostic pointers into the host-owned bn_report"
)]
pub(crate) fn record_stop(ctx: *const bn_ctx, diag_code: &'static CStr) -> i32 {
    if !ctx.is_null() {
        // SAFETY: `ctx` is non-null and borrowed for this call.
        let report = unsafe { (*ctx).report };
        if !report.is_null() {
            // SAFETY: `report` is non-null and owned by the host caller frame.
            let slot = unsafe { &mut *report };
            slot.code = BN_STOP;
            slot.operation = EMPTY_CSTR.as_ptr().cast_mut();
            slot.message = diag_code.as_ptr().cast_mut();
            slot.cause = EMPTY_CSTR.as_ptr().cast_mut();
        }
    }
    BN_STOP
}
