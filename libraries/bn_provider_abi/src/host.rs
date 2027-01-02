// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Checked `bn_host_v1` table access, string marshalling, ARC handle lifecycle
//! and [`HostSink`] implementation
//! for `BNLog` (both `staticlib` and `cdylib`).

use crate::catalog::generated::provider as txt;
use std::ffi::{CStr, c_char, c_void};
use std::mem::{offset_of, size_of};
use std::ptr;

use crate::abi_types::{
    ABI_VERSION, BN_NULL_ARGUMENT, BN_OK, BN_PANICKED, BnAllows, BnArcRegister, BnArcRelease,
    BnArcResolve, BnArcRetain, BnBorrowedRegionId, BnCopyAtEnd, BnCopyEndAction, BnFfiPath,
    BnLibraryDestructor, BnProgramDirectory, BnSocketRelease, BnSocketReserve, BnStringBytes,
    BnStringNew, BnStringRelease, HOST_ERR_INVALID_INPUT, HOST_STRING_MAX_BYTES, abi_served_by,
    bn_ctx, bn_host_v1, host_table_has_slot,
};
use crate::host_slots::{
    SLOT_ALLOWS, SLOT_ARC_REGISTER, SLOT_ARC_RELEASE, SLOT_ARC_RESOLVE, SLOT_ARC_RETAIN,
    SLOT_BORROWED_REGION_ID, SLOT_COPY_AT_END, SLOT_FFI_PATH, SLOT_PROGRAM_DIRECTORY,
    SLOT_SOCKET_RELEASE, SLOT_STRING_BYTES, SLOT_STRING_NEW, SLOT_STRING_RELEASE,
};
pub use crate::report::{clear_report, record_error, record_forwarded_error, record_stop};

pub const DIAG_ALLOCATION_TOO_LARGE: &CStr = crate::c_text!(txt::DIAG_ALLOCATION_TOO_LARGE);
pub const DIAG_FORMAT_OUT_OF_RANGE: &CStr = crate::c_text!(txt::DIAG_FORMAT_OUT_OF_RANGE);
pub const DIAG_INDEX_OUT_OF_BOUNDS: &CStr = crate::c_text!(txt::DIAG_INDEX_OUT_OF_BOUNDS);
pub const DIAG_LIBRARY_CONTRACT_BROKEN: &CStr = crate::c_text!(txt::DIAG_LIBRARY_CONTRACT_BROKEN);
pub const DIAG_NUMERIC_OVERFLOW: &CStr = crate::c_text!(txt::DIAG_NUMERIC_OVERFLOW);
pub const DIAG_VECTOR_LENGTH_MISMATCH: &CStr = crate::c_text!(txt::DIAG_VECTOR_LENGTH_MISMATCH);

/// Runs the body of an `extern "C"` export and returns its status; a panic
/// never unwinds across the boundary and returns [`BN_PANICKED`].
///
/// The body returns a status, never a value: a result travels through an
/// out-slot, so a failure can never be answered with data.
pub fn guarded(body: impl FnOnce() -> i32 + std::panic::UnwindSafe) -> i32 {
    std::panic::catch_unwind(body).unwrap_or(BN_PANICKED)
}

#[must_use]
pub fn is_valid_out_ptr<T>(out: *mut T) -> bool {
    !out.is_null() && out.is_aligned()
}

/// # Safety
/// `out` must be writable for one aligned `T` when non-null and aligned.
#[allow(unsafe_code, reason = "C ABI: writes a validated aligned out-slot")]
pub unsafe fn write_out_slot<T>(out: *mut T, value: T) -> i32 {
    if !is_valid_out_ptr(out) {
        return BN_NULL_ARGUMENT;
    }
    // SAFETY: `out` is validated non-null, aligned, and owned by the caller frame.
    unsafe { out.write(value) };
    BN_OK
}

/// # Safety
/// `out` must be writable for one aligned `u64` when non-null.
#[allow(unsafe_code, reason = "C ABI: initializes a validated handle out-slot")]
pub unsafe fn write_handle_out(out: *mut u64, handle: u64) -> bool {
    if !is_valid_out_ptr(out) {
        return false;
    }
    // SAFETY: the caller owns the aligned writable output slot.
    unsafe { *out = handle };
    true
}

/// Validated non-null raw host table pointer and opaque host context for one
/// ABI call. Keeping `host` as a raw pointer avoids materializing `&bn_host_v1`
/// past `host.size`.
#[derive(Clone, Copy, Debug)]
pub struct HostView {
    pub host: *const bn_host_v1,
    pub host_size: u32,
    pub host_context: *mut c_void,
}

/// Validates `ctx` alignment, `abi_version`, and declared `size` via raw
/// header reads before forming `&bn_ctx`.
///
/// # Safety
///
/// `ctx`, when non-null and aligned, must be readable for its 8-byte header
/// (`abi_version`, `size`), and, when that header is valid, for the `size`
/// bytes it declares for the whole lifetime `'a` the caller picks: the host
/// keeps the context alive for one native call, and only
/// [`with_validated_ctx`] calls this, scoping `'a` to that call.
#[allow(
    unsafe_code,
    reason = "C ABI: validates bn_ctx header fields via raw pointer before dereferencing"
)]
unsafe fn validate_ctx<'a>(ctx: *const bn_ctx) -> Option<&'a bn_ctx> {
    if ctx.is_null() || !ctx.is_aligned() {
        return None;
    }
    let header_ptr = ctx.cast::<u32>();
    // SAFETY: `ctx` is non-null and aligned; `abi_version` is at offset 0.
    let abi_version = unsafe { header_ptr.read() };
    // SAFETY: `size` is at offset 4 of every `bn_ctx` header.
    let size_ptr = unsafe { header_ptr.add(1) };
    // SAFETY: `size_ptr` points to the readable `size` header field.
    let ctx_size = unsafe { size_ptr.read() };
    let min_ctx_size = u32::try_from(size_of::<bn_ctx>()).ok()?;
    if !abi_served_by(abi_version, ABI_VERSION) || ctx_size < min_ctx_size {
        return None;
    }
    // SAFETY: `ctx` is non-null, aligned, and covers at least `size_of::<bn_ctx>()`.
    Some(unsafe { &*ctx })
}

/// Validates `ctx` and invokes `body` with a call-scoped `&bn_ctx` reference
/// so no derived borrow can outlive the native call frame.
/// # Safety
/// `ctx`, when non-null, must point to a readable ABI header and its declared
/// bytes must remain valid for the entire callback.
#[allow(
    unsafe_code,
    reason = "C ABI: caller guarantees context memory for one call"
)]
pub unsafe fn with_validated_ctx<R>(
    ctx: *const bn_ctx,
    body: impl FnOnce(Option<&bn_ctx>) -> R,
) -> R {
    // SAFETY: the caller upholds the lifetime and readable-memory contract.
    body(unsafe { validate_ctx(ctx) })
}

/// Validates `ctx` and verifies that `ctx.host` is aligned, serves
/// [`ABI_VERSION`], and covers at least `required_slot_end` readable bytes.
#[allow(
    unsafe_code,
    reason = "C ABI: validates host table header via raw pointer without over-reading"
)]
#[must_use]
pub fn host_view(ctx: &bn_ctx, required_slot_end: usize) -> Option<HostView> {
    let host_ptr = ctx.host;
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
        host_size,
        host_context: ctx.host_context,
    })
}

/// Reads a validated function-pointer slot at `byte_offset` inside `host`
/// without forming `&bn_host_v1` past `host.size`. Returns `None` if the slot
/// holds a NULL pointer so zero-initialized tables never trigger non-null fn UB.
///
/// # Safety
///
/// `host` must be non-null, aligned for `bn_host_v1`, and cover at least
/// `byte_offset + size_of::<F>()` readable bytes, with `byte_offset` aligned
/// for `F`.
#[allow(
    unsafe_code,
    clippy::cast_ptr_alignment,
    reason = "C ABI: reads one validated nullable function-pointer slot from bn_host_v1"
)]
#[must_use]
pub unsafe fn read_host_slot<F: Copy>(host: *const bn_host_v1, byte_offset: usize) -> Option<F> {
    const {
        assert!(
            size_of::<F>() == size_of::<*const c_void>(),
            "{}",
            txt::CHECK_SLOT_SIZE
        );
    }
    // SAFETY: caller verified `byte_offset + size_of::<F>()` is within `host`.
    let slot_bytes = unsafe { host.cast::<u8>().add(byte_offset) };
    // SAFETY: reading as `*const c_void` checks NULL before interpreting as `F`.
    let raw = unsafe { slot_bytes.cast::<*const c_void>().read() };
    if raw.is_null() {
        return None;
    }
    // SAFETY: `raw` is non-null and `slot_bytes` is aligned and readable for `F`.
    Some(unsafe { slot_bytes.cast::<F>().read() })
}

/// Checks whether the live host policy allows `capability` (e.g. `c"dispatch"`).
/// Fails closed (`false`) if the host table is missing or its `allows` slot is NULL.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated allows slot from bn_host_v1"
)]
#[must_use]
pub fn host_allows(ctx: &bn_ctx, capability: &CStr) -> bool {
    let Some(view) = host_view(ctx, SLOT_ALLOWS) else {
        return false;
    };
    // SAFETY: `host_view` verified `allows` is within `view.host_size`.
    let Some(allows) =
        (unsafe { read_host_slot::<BnAllows>(view.host, offset_of!(bn_host_v1, allows)) })
    else {
        return false;
    };
    allows(view.host_context, capability.as_ptr()) == BN_OK
}

/// Failure while reading or making a host-owned string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostStringFailure {
    /// Invalid callback, buffer, encoding or ABI layout.
    Contract,
    /// The string exceeds the declared allocation bound, or the host cannot
    /// hold it.
    TooLarge,
}

/// Borrows the exact UTF-8 slice of a host `STRING` argument via
/// `bn_host_v1::string_bytes`, enforcing [`HOST_STRING_MAX_BYTES`] before
/// creating any slice.
///
/// # Errors
///
/// Returns `Contract` for an invalid ABI result or UTF-8 and `TooLarge` for
/// a host string beyond the declared byte bound.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated string_bytes slot and constructs a bounded UTF-8 slice"
)]
pub fn read_host_string_checked(
    ctx: &bn_ctx,
    text: *const c_char,
) -> Result<&str, HostStringFailure> {
    read_host_text(ctx, text, HOST_STRING_MAX_BYTES)
}

/// Borrows the exact UTF-8 slice of a host `STRING` argument for this call,
/// refusing one longer than `max_bytes`: the bound is the library's own
/// contract (`BNString` declares 16 MiB, [`HOST_STRING_MAX_BYTES`]; a
/// library that only borrows the text may pass `usize::MAX`).
///
/// # Errors
///
/// `Contract` for an invalid ABI result or UTF-8, `TooLarge` past
/// `max_bytes`.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated string_bytes slot and constructs a bounded UTF-8 slice"
)]
pub fn read_host_text(
    ctx: &bn_ctx,
    text: *const c_char,
    max_bytes: usize,
) -> Result<&str, HostStringFailure> {
    let view = host_view(ctx, SLOT_STRING_BYTES).ok_or(HostStringFailure::Contract)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_STRING_BYTES`.
    let string_bytes: BnStringBytes =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, string_bytes)) }
            .ok_or(HostStringFailure::Contract)?;
    let mut bytes: *const u8 = ptr::null();
    let mut byte_len: u64 = 0;
    let status = string_bytes(view.host_context, text, &raw mut bytes, &raw mut byte_len);
    if status != BN_OK {
        return Err(HostStringFailure::Contract);
    }
    let count = usize::try_from(byte_len).map_err(|_| HostStringFailure::TooLarge)?;
    if count > max_bytes || isize::try_from(count).is_err() {
        return Err(HostStringFailure::TooLarge);
    }
    if count == 0 {
        return Ok("");
    }
    if bytes.is_null() {
        return Err(HostStringFailure::Contract);
    }
    // SAFETY: `string_bytes` returned `BN_OK`, `bytes` is non-null, and
    // `count <= isize::MAX` valid UTF-8 bytes are
    // borrowed for this call.
    let slice = unsafe { std::slice::from_raw_parts(bytes, count) };
    std::str::from_utf8(slice).map_err(|_| HostStringFailure::Contract)
}

/// Reads a host string when the caller does not need the failure category.
#[must_use]
pub fn read_host_string(ctx: &bn_ctx, text: *const c_char) -> Option<&str> {
    read_host_string_checked(ctx, text).ok()
}

/// Registers a boxed payload in the host's core ARC table. Drops the payload
/// immediately if registration fails, preventing leaks.
#[allow(
    unsafe_code,
    reason = "C ABI: transfers a heap payload to host ARC with its matching destructor"
)]
pub fn register_arc_payload<T>(
    ctx: &bn_ctx,
    class: &'static CStr,
    payload: T,
    destructor: BnLibraryDestructor,
) -> Option<u64> {
    let view = host_view(ctx, SLOT_ARC_REGISTER)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_REGISTER`.
    let arc_register: BnArcRegister =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_register)) }?;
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

/// Adds one strong reference to the live host object `handle`. `false` when
/// the object is no longer alive or the host has no such slot. The caller
/// gives the reference back with [`release_arc_handle`].
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated arc_retain slot to keep a host object alive"
)]
#[must_use]
pub fn retain_arc_handle(ctx: &bn_ctx, handle: u64) -> bool {
    if handle == 0 {
        return false;
    }
    let Some(view) = host_view(ctx, SLOT_ARC_RETAIN) else {
        return false;
    };
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_RETAIN`.
    let Some(arc_retain): Option<BnArcRetain> =
        (unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_retain)) })
    else {
        return false;
    };
    arc_retain(view.host_context, handle) == BN_OK
}

/// Gets a borrowed region's identity without extending its lifetime.
#[allow(unsafe_code, reason = "reads one validated, optional host slot")]
#[must_use]
pub fn borrowed_region_id(ctx: &bn_ctx, parameter: u32) -> Option<u64> {
    let view = host_view(ctx, SLOT_BORROWED_REGION_ID)?;
    // SAFETY: `host_view` validated the table through `SLOT_BORROWED_REGION_ID`.
    let lookup: BnBorrowedRegionId =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, borrowed_region_id)) }?;
    let id = lookup(view.host_context, parameter);
    (id != 0).then_some(id)
}

/// Releases an ARC handle registered via [`register_arc_payload`] on cleanup
/// paths so no handle or boxed payload can leak.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated arc_release slot to reclaim a registered handle"
)]
pub fn release_arc_handle(ctx: &bn_ctx, handle: u64) {
    if handle == 0 {
        return;
    }
    let Some(view) = host_view(ctx, SLOT_ARC_RELEASE) else {
        return;
    };
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_RELEASE`.
    let Some(arc_release): Option<BnArcRelease> =
        (unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_release)) })
    else {
        return;
    };
    let _ = arc_release(view.host_context, handle);
}

/// Resolves an ARC handle of `class` to a call-scoped shared reference to its
/// payload, verifying both non-null and alignment.
#[allow(
    unsafe_code,
    reason = "C ABI: host ARC guarantees payload type and liveness for the call"
)]
#[must_use]
pub fn resolve_arc_ref<'a, T>(ctx: &'a bn_ctx, handle: u64, class: &'static CStr) -> Option<&'a T> {
    if handle == 0 {
        return None;
    }
    let view = host_view(ctx, SLOT_ARC_RESOLVE)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_ARC_RESOLVE`.
    let arc_resolve: BnArcResolve =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, arc_resolve)) }?;
    let raw = arc_resolve(view.host_context, handle, class.as_ptr());
    let typed = raw.cast::<T>();
    if typed.is_null() || !typed.is_aligned() {
        return None;
    }
    // SAFETY: `arc_resolve` verified `handle` belongs to `class`, `typed` is
    // non-null and aligned, and stays alive for the duration of `ctx`.
    Some(unsafe { &*typed })
}

/// Reclaims a boxed payload passed back by the host ARC destructor.
#[allow(
    unsafe_code,
    reason = "C ABI: reclaims the Box allocated by register_arc_payload"
)]
pub fn destroy_arc_payload<T>(payload: *mut c_void) {
    let typed = payload.cast::<T>();
    if typed.is_null() || !typed.is_aligned() {
        return;
    }
    drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        || {
            // SAFETY: `payload` came from `Box::into_raw` in `register_arc_payload`,
            // is non-null and aligned, and the host ARC invokes the destructor at most once.
            drop(unsafe { Box::from_raw(typed) });
        },
    )));
}

/// Allocates a host-owned `STRING` copying `text` via `bn_host_v1::string_new`.
#[must_use]
pub fn alloc_host_string(ctx: &bn_ctx, text: &str) -> Option<*mut c_char> {
    alloc_host_text(ctx, text, HOST_STRING_MAX_BYTES)
}

/// Allocates a host-owned `STRING` copying `text`, refusing one longer than
/// `max_bytes` (the library's own bound, as for [`read_host_text`]).
#[must_use]
pub fn alloc_host_text(ctx: &bn_ctx, text: &str, max_bytes: usize) -> Option<*mut c_char> {
    alloc_host_text_checked(ctx, text, max_bytes).ok()
}

/// [`alloc_host_text`], with the reason of a refusal.
///
/// # Errors
///
/// [`HostStringFailure::TooLarge`] for a text above `max_bytes` or one the
/// host cannot hold, [`HostStringFailure::Contract`] when the host table lacks
/// the slot or the host calls the text invalid.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated string_new slot and invokes it with a bounded span"
)]
pub fn alloc_host_text_checked(
    ctx: &bn_ctx,
    text: &str,
    max_bytes: usize,
) -> Result<*mut c_char, HostStringFailure> {
    if text.len() > max_bytes {
        return Err(HostStringFailure::TooLarge);
    }
    let view = host_view(ctx, SLOT_STRING_NEW).ok_or(HostStringFailure::Contract)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_STRING_NEW`.
    let string_new: BnStringNew =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, string_new)) }
            .ok_or(HostStringFailure::Contract)?;
    let length = i64::try_from(text.len()).map_err(|_| HostStringFailure::TooLarge)?;
    let bytes = if text.is_empty() {
        ptr::null()
    } else {
        text.as_ptr()
    };
    let mut out: *mut c_char = ptr::null_mut();
    let status = string_new(view.host_context, bytes, length, &raw mut out);
    if status == HOST_ERR_INVALID_INPUT {
        return Err(HostStringFailure::Contract);
    }
    if status != BN_OK || out.is_null() {
        return Err(HostStringFailure::TooLarge);
    }
    Ok(out)
}

/// Releases a host-owned string created before a concurrent cursor change.
#[allow(
    unsafe_code,
    reason = "C ABI: invokes a validated host string_release slot"
)]
pub fn release_host_string(ctx: &bn_ctx, value: *mut c_char) {
    if value.is_null() {
        return;
    }
    let Some(view) = host_view(ctx, SLOT_STRING_RELEASE) else {
        return;
    };
    // SAFETY: the validated table covers the string_release slot.
    let Some(release): Option<BnStringRelease> =
        (unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, string_release)) })
    else {
        return;
    };
    let _ = release(view.host_context, value);
}

/// The host function that releases a `STRING`, kept past the call that gave
/// `ctx`: a `STRING` may be released on any thread and with a null host
/// context (`value-memory-abi.md`, "Library strings").
#[derive(Clone, Copy, Debug)]
pub struct StringRelease(BnStringRelease);

impl StringRelease {
    #[allow(unsafe_code, reason = "C ABI: reads a validated string_release slot")]
    #[must_use]
    pub fn of(ctx: &bn_ctx) -> Option<Self> {
        let view = host_view(ctx, SLOT_STRING_RELEASE)?;
        // SAFETY: the validated table covers the string_release slot.
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, string_release)) }.map(Self)
    }

    /// Gives back one reference to `value`; null is accepted.
    pub fn release(self, value: *mut c_char) {
        if !value.is_null() {
            let _ = (self.0)(ptr::null_mut(), value);
        }
    }
}

/// The id of the module copy that makes this call: the same for every call of
/// one task, handler or program, and of no other. `None` from a host that
/// gives none.
#[must_use]
pub fn module_copy(ctx: &bn_ctx) -> Option<u64> {
    let id = u64::try_from(ctx.copy.addr()).ok()?;
    (id != 0).then_some(id)
}

/// Runs `action(data)` when the module copy of this call ends; `false` when
/// the host cannot promise it.
#[allow(
    unsafe_code,
    reason = "C ABI: invokes a validated host copy_at_end slot"
)]
#[must_use]
pub fn at_copy_end(ctx: &bn_ctx, action: BnCopyEndAction, data: u64) -> bool {
    let Some(view) = host_view(ctx, SLOT_COPY_AT_END) else {
        return false;
    };
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_COPY_AT_END`.
    let slot: Option<BnCopyAtEnd> =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, copy_at_end)) };
    slot.is_some_and(|slot| slot(view.host_context, Some(action), data) == BN_OK)
}

/// The directory of the program (`bn_host_v1::program_directory`):
/// `Some(None)` for a program with no file, `None` when the host cannot name it.
#[allow(
    unsafe_code,
    reason = "C ABI: invokes a validated host program_directory slot"
)]
#[must_use]
pub fn program_directory(ctx: &bn_ctx) -> Option<Option<std::path::PathBuf>> {
    let view = host_view(ctx, SLOT_PROGRAM_DIRECTORY)?;
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_PROGRAM_DIRECTORY`.
    let slot: BnProgramDirectory =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, program_directory)) }?;
    let mut text: *mut c_char = ptr::null_mut();
    if slot(view.host_context, &raw mut text) != BN_OK {
        return None;
    }
    let directory = read_host_string(ctx, text).map(std::path::PathBuf::from);
    release_host_string(ctx, text);
    directory.map(|path| (!path.as_os_str().is_empty()).then_some(path))
}

/// The places of the process's socket quota (`socket_reserve` and
/// `socket_release`), which outlive the call that gives them.
#[derive(Clone, Copy, Debug)]
pub struct SocketQuota {
    reserve: BnSocketReserve,
    release: BnSocketRelease,
}

impl SocketQuota {
    /// `None` from a host without the slots.
    #[allow(unsafe_code, reason = "C ABI: reads validated host socket quota slots")]
    #[must_use]
    pub fn of(ctx: &bn_ctx) -> Option<Self> {
        let view = host_view(ctx, SLOT_SOCKET_RELEASE)?;
        // SAFETY: `host_view` verified `host` is aligned and covers
        // `SLOT_SOCKET_RELEASE`, past `socket_reserve`.
        let reserve = unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, socket_reserve)) }?;
        // SAFETY: as above.
        let release = unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, socket_release)) }?;
        Some(Self { reserve, release })
    }

    /// Takes a place; `false` when none is free.
    #[must_use]
    pub fn reserve(self) -> bool {
        (self.reserve)(ptr::null_mut()) == BN_OK
    }

    /// Gives a place back.
    pub fn release(self) {
        let _ = (self.release)(ptr::null_mut());
    }
}

/// The directories in which a library that loads C shared objects by name
/// searches, in order (`bn_host_v1::ffi_path`). A host without the slot has
/// none; `None` when the host cannot give one of them.
#[allow(unsafe_code, reason = "C ABI: invokes a validated host ffi_path slot")]
#[must_use]
pub fn ffi_search_paths(ctx: &bn_ctx) -> Option<Vec<std::path::PathBuf>> {
    let Some(view) = host_view(ctx, SLOT_FFI_PATH) else {
        return Some(Vec::new());
    };
    // SAFETY: `host_view` verified `host` is aligned and covers `SLOT_FFI_PATH`.
    let ffi_path: BnFfiPath =
        unsafe { read_host_slot(view.host, offset_of!(bn_host_v1, ffi_path)) }?;
    let mut directories = Vec::new();
    for index in 0..=u32::MAX {
        let mut text: *mut c_char = ptr::null_mut();
        if ffi_path(view.host_context, index, &raw mut text) != BN_OK {
            return None;
        }
        let directory = read_host_string(ctx, text).map(std::path::PathBuf::from);
        release_host_string(ctx, text);
        let directory = directory?;
        if directory.as_os_str().is_empty() {
            break;
        }
        directories.push(directory);
    }
    Some(directories)
}

/// What the body of an export produced: its value, or the non-zero status
/// the host reads as an `Error` or a stop (a status from [`record_error`],
/// `BN_STOP` from [`record_stop`], or a broken contract).
pub type Outcome<T> = Result<T, i32>;

/// The one protocol of an export whose result travels through `out`
/// (`value-memory-abi.md`, "Native member result statuses"): the out-slot is
/// checked and set to `initial` first, the context validated and its report
/// cleared, `body` runs with panics contained, and its value is written to
/// `out` with status `BN_OK`, or its status returned with `out` holding only
/// `initial`. A failure is never written as a value.
///
/// # Safety
///
/// `ctx` must be null or point to a `bn_ctx` readable for this call, and
/// `out`, when non-null and aligned, must be writable for one `T`.
#[allow(
    unsafe_code,
    reason = "C ABI: the shared export protocol over validated slots"
)]
pub unsafe fn export_with<T: Copy + std::panic::RefUnwindSafe>(
    ctx: *const bn_ctx,
    out: *mut T,
    initial: T,
    body: impl FnOnce(Option<&bn_ctx>) -> Outcome<T> + std::panic::UnwindSafe,
) -> i32 {
    guarded(|| {
        // SAFETY: the caller makes a valid `out` writable for one `T`;
        // `write_out_slot` refuses a null or misaligned one.
        let status = unsafe { write_out_slot(out, initial) };
        if status != BN_OK {
            return status;
        }
        let run = |ctx_ref: Option<&bn_ctx>| {
            clear_report(ctx_ref);
            match body(ctx_ref) {
                // SAFETY: `out` was validated and written above.
                Ok(value) => unsafe { write_out_slot(out, value) },
                Err(status) => status,
            }
        };
        // SAFETY: the caller makes `ctx` readable for this call.
        unsafe { with_validated_ctx(ctx, run) }
    })
}

/// [`export_with`] whose out-slot starts at `T::default()`.
///
/// # Safety
///
/// As [`export_with`].
#[allow(
    unsafe_code,
    reason = "C ABI: the shared export protocol over validated slots"
)]
pub unsafe fn export<T: Copy + Default + std::panic::RefUnwindSafe>(
    ctx: *const bn_ctx,
    out: *mut T,
    body: impl FnOnce(Option<&bn_ctx>) -> Outcome<T> + std::panic::UnwindSafe,
) -> i32 {
    // SAFETY: the caller upholds `export_with`'s contract.
    unsafe { export_with(ctx, out, T::default(), body) }
}

/// The protocol of an export with no value (`VOID OR Error`): the context
/// validated and its report cleared, `body` run with panics contained, and
/// its status returned.
///
/// # Safety
///
/// `ctx` must be null or point to a `bn_ctx` readable for this call.
#[allow(unsafe_code, reason = "C ABI: the shared export protocol")]
pub unsafe fn export_status(
    ctx: *const bn_ctx,
    body: impl FnOnce(Option<&bn_ctx>) -> Outcome<()> + std::panic::UnwindSafe,
) -> i32 {
    guarded(|| {
        let run = |ctx_ref: Option<&bn_ctx>| {
            clear_report(ctx_ref);
            body(ctx_ref).map_or_else(|status| status, |()| BN_OK)
        };
        // SAFETY: the caller makes `ctx` readable for this call.
        unsafe { with_validated_ctx(ctx, run) }
    })
}

/// The protocol of an export with no result and no status (a `VOID` member
/// without `OR Error` or a `stop` record, which cannot fail): the context
/// validated and `body` run with panics contained. The member returns
/// nothing, so the host reads no status and no report.
///
/// # Safety
///
/// `ctx` must be null or point to a `bn_ctx` readable for this call.
#[allow(unsafe_code, reason = "C ABI: the shared export protocol")]
pub unsafe fn export_void(
    ctx: *const bn_ctx,
    body: impl FnOnce(Option<&bn_ctx>) + std::panic::UnwindSafe,
) {
    let _ = guarded(|| {
        // SAFETY: the caller makes `ctx` readable for this call.
        unsafe { with_validated_ctx(ctx, body) };
        BN_OK
    });
}

/// The `NA` flag of a `T OR NA` result that carries `NA`.
const NA_FLAG_SET: u8 = 1;

/// [`export_with`] for a result with an `NA` alternative (`FLOAT OR NA`,
/// `T OR NA OR Error`): `body` yields `Some(value)`, or `None` for `NA`,
/// which travels through the `na` flag with status `BN_OK` and `out` left at
/// `initial`.
///
/// # Safety
///
/// As [`export_with`], and `na`, when non-null and aligned, must be writable
/// for one `u8`.
#[allow(
    unsafe_code,
    reason = "C ABI: the shared export protocol over validated slots"
)]
pub unsafe fn export_or_na_with<T: Copy + std::panic::RefUnwindSafe>(
    ctx: *const bn_ctx,
    out: *mut T,
    na: *mut u8,
    initial: T,
    body: impl FnOnce(Option<&bn_ctx>) -> Outcome<Option<T>> + std::panic::UnwindSafe,
) -> i32 {
    // SAFETY: the caller makes a valid `na` writable for one `u8`;
    // `write_out_slot` refuses a null or misaligned one.
    let status = unsafe { write_out_slot(na, 0) };
    if status != BN_OK {
        return status;
    }
    let value_or_flag = |ctx_ref: Option<&bn_ctx>| {
        let Some(value) = body(ctx_ref)? else {
            // SAFETY: `na` was validated and written above.
            let status = unsafe { write_out_slot(na, NA_FLAG_SET) };
            return if status == BN_OK {
                Ok(initial)
            } else {
                Err(status)
            };
        };
        Ok(value)
    };
    // SAFETY: the caller upholds `export_with`'s contract for `ctx` and `out`.
    unsafe { export_with(ctx, out, initial, value_or_flag) }
}

/// [`export_or_na_with`] whose out-slot starts at `T::default()`.
///
/// # Safety
///
/// As [`export_or_na_with`].
#[allow(
    unsafe_code,
    reason = "C ABI: the shared export protocol over validated slots"
)]
pub unsafe fn export_or_na<T: Copy + Default + std::panic::RefUnwindSafe>(
    ctx: *const bn_ctx,
    out: *mut T,
    na: *mut u8,
    body: impl FnOnce(Option<&bn_ctx>) -> Outcome<Option<T>> + std::panic::UnwindSafe,
) -> i32 {
    // SAFETY: the caller upholds `export_or_na_with`'s contract.
    unsafe { export_or_na_with(ctx, out, na, T::default(), body) }
}

#[cfg(test)]
#[allow(
    unsafe_code,
    reason = "test constructs zeroed bn_host_v1 and reads static CStr capability names"
)]
mod tests {
    use super::*;

    extern "C" fn allow_only_filesystem(_host: *mut c_void, capability: *const c_char) -> i32 {
        if capability.is_null() {
            return 1;
        }
        // SAFETY: test passes static NUL-terminated C strings.
        let name = unsafe { CStr::from_ptr(capability) };
        if name == c"FileSystem" { BN_OK } else { 1 }
    }

    extern "C" fn first_region(_host: *mut c_void, parameter: u32) -> u64 {
        u64::from(parameter == 0)
    }

    #[test]
    fn optional_host_slots_fail_closed_when_null_or_truncated() {
        let mut raw = std::mem::MaybeUninit::<bn_host_v1>::zeroed();
        let host_ptr = raw.as_mut_ptr();
        let header_ptr = host_ptr.cast::<u32>();
        // SAFETY: `raw` is properly aligned for `bn_host_v1` and writable for its header.
        unsafe { header_ptr.write(ABI_VERSION) };
        // SAFETY: offset 1 (`u32`) is the `size` field inside `bn_host_v1`.
        let size_ptr = unsafe { header_ptr.add(1) };
        // SAFETY: `size_ptr` is aligned and writable inside `raw`.
        unsafe { size_ptr.write(u32::try_from(size_of::<bn_host_v1>()).unwrap_or(0)) };

        let ctx = bn_ctx {
            abi_version: ABI_VERSION,
            size: u32::try_from(size_of::<bn_ctx>()).unwrap_or(0),
            host: host_ptr.cast_const(),
            host_context: ptr::null_mut(),
            copy: ptr::null_mut(),
            report: ptr::null_mut(),
        };
        assert!(!host_allows(&ctx, c"FileSystem"));
        assert_eq!(borrowed_region_id(&ctx, 0), None);

        // SAFETY: `borrowed_region_id` is a valid field offset of `bn_host_v1`.
        let region_slot = unsafe { &raw mut (*host_ptr).borrowed_region_id };
        // SAFETY: the slot is aligned and writable inside `raw`.
        unsafe { region_slot.write(first_region) };
        assert_eq!(borrowed_region_id(&ctx, 0), Some(1));
        assert_eq!(borrowed_region_id(&ctx, 1), None);
        let old_size = u32::try_from(offset_of!(bn_host_v1, borrowed_region_id)).unwrap_or(0);
        // SAFETY: `size_ptr` still points to the aligned size field inside `raw`.
        unsafe { size_ptr.write(old_size) };
        assert_eq!(borrowed_region_id(&ctx, 0), None);

        // SAFETY: `allows` is a valid field offset of `bn_host_v1`.
        let allows_slot = unsafe { &raw mut (*host_ptr).allows };
        // SAFETY: `allows_slot` points to the aligned `allows` slot inside `raw`.
        unsafe { allows_slot.write(allow_only_filesystem) };
        assert!(host_allows(&ctx, c"FileSystem"));
        assert!(!host_allows(&ctx, c"Console"));
        assert!(!host_allows(&ctx, c"dispatch"));
    }
}
