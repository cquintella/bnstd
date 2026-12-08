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
    ABI_VERSION, BN_OK, BN_STOP, BnArcRegister, BnArcRelease, BnArcResolve, BnLibraryDestructor,
    BnStringBytes, BnStringNew, BnStringRelease, HOST_STRING_MAX_BYTES, bn_ctx, bn_host_v1,
    host_table_has_slot,
};

/// Diagnostic code name for allocation-limit stops (`bn_diag::library_stop`).
pub(crate) const DIAG_ALLOCATION_TOO_LARGE: &CStr = c"ALLOCATION_TOO_LARGE";
/// Empty static C string for unused report fields.
const EMPTY_CSTR: &CStr = c"";

/// End offset of the `arc_register` slot in `bn_host_v1`.
const SLOT_ARC_REGISTER: usize = offset_of!(bn_host_v1, arc_register) + size_of::<BnArcRegister>();
/// End offset of the `arc_resolve` slot in `bn_host_v1`.
const SLOT_ARC_RESOLVE: usize = offset_of!(bn_host_v1, arc_resolve) + size_of::<BnArcResolve>();
/// End offset of the `arc_release` slot in `bn_host_v1`.
const SLOT_ARC_RELEASE: usize = offset_of!(bn_host_v1, arc_release) + size_of::<BnArcRelease>();
/// End offset of the `string_bytes` slot in `bn_host_v1`.
const SLOT_STRING_BYTES: usize = offset_of!(bn_host_v1, string_bytes) + size_of::<BnStringBytes>();
/// End offset of the `string_new` slot in `bn_host_v1`.
const SLOT_STRING_NEW: usize = offset_of!(bn_host_v1, string_new) + size_of::<BnStringNew>();
/// End offset of the `string_release` slot in `bn_host_v1`.
const SLOT_STRING_RELEASE: usize =
    offset_of!(bn_host_v1, string_release) + size_of::<BnStringRelease>();

/// Validated non-null raw host table pointer and opaque host context for one
/// ABI call. Keeping `host` as a raw pointer avoids materializing `&bn_host_v1`
/// over bytes beyond `host.size` when a host supplies an older table prefix.
pub(crate) struct HostView {
    pub(crate) host: *const bn_host_v1,
    pub(crate) host_context: *mut c_void,
}

/// Validates `ctx` alignment, `abi_version`, and declared `size` via raw
/// header reads before forming `&bn_ctx`.
#[allow(
    unsafe_code,
    reason = "C ABI: validates bn_ctx header fields via raw pointer before dereferencing"
)]
fn validate_ctx<'a>(ctx: *const bn_ctx) -> Option<&'a bn_ctx> {
    if ctx.is_null() || !ctx.is_aligned() {
        return None;
    }
    let header_ptr = ctx.cast::<u32>();
    // SAFETY: `ctx` is non-null and aligned for `bn_ctx` (hence aligned for
    // `u32`), and every ABI `bn_ctx` starts with `[abi_version: u32, size: u32]`.
    let abi_version = unsafe { header_ptr.read() };
    // SAFETY: `size` is the second `u32` (offset 4) of the `bn_ctx` header.
    let size_ptr = unsafe { header_ptr.add(1) };
    // SAFETY: `size_ptr` points to the readable `size` header field.
    let ctx_size = unsafe { size_ptr.read() };
    let min_ctx_size = u32::try_from(size_of::<bn_ctx>()).ok()?;
    if abi_version != ABI_VERSION || ctx_size < min_ctx_size {
        return None;
    }
    // SAFETY: `ctx` is non-null, aligned, and its declared `size` covers at
    // least `size_of::<bn_ctx>()` readable bytes for the duration of the call.
    Some(unsafe { &*ctx })
}

/// Validates `ctx` and verifies that `(*ctx).host` is aligned, serves
/// [`ABI_VERSION`], and covers at least `required_slot_end` readable bytes.
#[allow(
    unsafe_code,
    reason = "C ABI: validates host table header via raw pointer without over-reading"
)]
pub(crate) fn host_view(ctx: *const bn_ctx, required_slot_end: usize) -> Option<HostView> {
    let ctx_ref = validate_ctx(ctx)?;
    let host_ptr = ctx_ref.host;
    if host_ptr.is_null() || !host_ptr.is_aligned() {
        return None;
    }
    let header_ptr = host_ptr.cast::<u32>();
    // SAFETY: `host_ptr` is non-null and aligned; `abi_version` is at offset 0.
    let host_abi_version = unsafe { header_ptr.read() };
    // SAFETY: `size` is at offset 4 of every `bn_host_v1` header.
    let size_ptr = unsafe { header_ptr.add(1) };
    // SAFETY: `size_ptr` points to the readable `size` header field.
    let host_size = unsafe { size_ptr.read() };
    if !host_table_has_slot(host_abi_version, host_size, required_slot_end) {
        return None;
    }
    Some(HostView {
        host: host_ptr,
        host_context: ctx_ref.host_context,
    })
}

/// Reads a validated function-pointer slot at `byte_offset` inside `host`
/// without forming `&bn_host_v1` over bytes past `host.size`.
///
/// # Safety
///
/// `host` must be non-null, aligned for `bn_host_v1`, and cover at least
/// `byte_offset + size_of::<F>()` readable bytes, with `byte_offset` aligned
/// for `F`.
#[allow(
    unsafe_code,
    reason = "C ABI: reads one validated function-pointer slot from bn_host_v1"
)]
unsafe fn read_host_slot<F: Copy>(host: *const bn_host_v1, byte_offset: usize) -> F {
    // SAFETY: caller guarantees `byte_offset + size_of::<F>()` lies within the host table.
    let slot_bytes = unsafe { host.cast::<u8>().add(byte_offset) };
    // SAFETY: caller guarantees `slot_bytes` is readable and aligned for `F`.
    unsafe { slot_bytes.cast::<F>().read() }
}

/// Borrows the exact UTF-8 slice of a host `STRING` argument via
/// `bn_host_v1::string_bytes`, preserving empty strings and embedded U+0000
/// while enforcing [`HOST_STRING_MAX_BYTES`] before constructing any slice.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated string_bytes slot and constructs a bounded UTF-8 slice"
)]
pub(crate) fn read_host_string<'a>(ctx: *const bn_ctx, text: *const c_char) -> Option<&'a str> {
    let view = host_view(ctx, SLOT_STRING_BYTES)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_STRING_BYTES`.
    let string_bytes: BnStringBytes =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, string_bytes)) };
    let mut bytes: *const u8 = ptr::null();
    let mut byte_len: u64 = 0;
    let status = string_bytes(view.host_context, text, &raw mut bytes, &raw mut byte_len);
    if status != BN_OK {
        return None;
    }
    let count = usize::try_from(byte_len).ok()?;
    if count > HOST_STRING_MAX_BYTES {
        return None;
    }
    if count == 0 {
        return Some("");
    }
    if bytes.is_null() {
        return None;
    }
    // SAFETY: `string_bytes` returned `BN_OK`, `bytes` is non-null, and
    // `count <= HOST_STRING_MAX_BYTES <= isize::MAX` valid UTF-8 bytes are
    // borrowed for the duration of this call.
    let slice = unsafe { std::slice::from_raw_parts(bytes, count) };
    std::str::from_utf8(slice).ok()
}

/// Allocates a host-owned `STRING` copying `text` via `bn_host_v1::string_new`.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated string_new slot and invokes it with a bounded span"
)]
pub(crate) fn alloc_host_string(ctx: *const bn_ctx, text: &str) -> Option<*mut c_char> {
    if text.len() > HOST_STRING_MAX_BYTES {
        return None;
    }
    let view = host_view(ctx, SLOT_STRING_NEW)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_STRING_NEW`.
    let string_new: BnStringNew =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, string_new)) };
    let length = i64::try_from(text.len()).ok()?;
    let bytes = if text.is_empty() {
        ptr::null()
    } else {
        text.as_ptr()
    };
    let mut out: *mut c_char = ptr::null_mut();
    let status = string_new(view.host_context, bytes, length, &raw mut out);
    if status != BN_OK || out.is_null() {
        return None;
    }
    Some(out)
}

/// Releases a host-allocated `STRING` via `bn_host_v1::string_release` on
/// cleanup paths so no allocated `STRING` can leak.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated string_release slot to reclaim a host string"
)]
pub(crate) fn release_host_string(ctx: *const bn_ctx, value: *mut c_char) {
    if value.is_null() {
        return;
    }
    let Some(view) = host_view(ctx, SLOT_STRING_RELEASE) else {
        return;
    };
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_STRING_RELEASE`.
    let string_release: BnStringRelease =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, string_release)) };
    let _ = string_release(view.host_context, value);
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
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_REGISTER`.
    let arc_register: BnArcRegister =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_register)) };
    let raw = Box::into_raw(Box::new(payload));
    let handle = arc_register(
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

/// Releases an ARC handle registered via [`register_arc_payload`] on cleanup
/// paths so no handle or boxed payload can leak.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated arc_release slot to reclaim a registered handle"
)]
pub(crate) fn release_arc_handle(ctx: *const bn_ctx, handle: u64) {
    if handle == 0 {
        return;
    }
    let Some(view) = host_view(ctx, SLOT_ARC_RELEASE) else {
        return;
    };
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_RELEASE`.
    let arc_release: BnArcRelease =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_release)) };
    let _ = arc_release(view.host_context, handle);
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
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_RESOLVE`.
    let arc_resolve: BnArcResolve =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_resolve)) };
    let raw = arc_resolve(view.host_context, handle, class.as_ptr());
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
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_RESOLVE`.
    let arc_resolve: BnArcResolve =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_resolve)) };
    let raw = arc_resolve(view.host_context, handle, class.as_ptr());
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
    reason = "C ABI: validates bn_ctx and bn_report before writing static diagnostic pointers"
)]
pub(crate) fn record_stop(ctx: *const bn_ctx, diag_code: &'static CStr) -> i32 {
    if let Some(ctx_ref) = validate_ctx(ctx) {
        let report = ctx_ref.report;
        if !report.is_null() && report.is_aligned() {
            // SAFETY: `report` is non-null, aligned, and owned by the host caller frame.
            let slot = unsafe { &mut *report };
            slot.code = BN_STOP;
            slot.operation = EMPTY_CSTR.as_ptr().cast_mut();
            slot.message = diag_code.as_ptr().cast_mut();
            slot.cause = EMPTY_CSTR.as_ptr().cast_mut();
        }
    }
    BN_STOP
}
