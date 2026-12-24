// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Exported `extern "C"` ABI-0 symbols for `BNString`.
//!
//! Every entry point is guarded with [`std::panic::catch_unwind`] so no panic
//! can unwind across the C ABI boundary.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use crate::catalog::generated::string as txt;
use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Mutex, PoisonError};

use bn_core_string::{CaseMapping, ParsedNumber, StringValue, TokenizerState, parse_number};

use crate::abi_types::{BN_OK, BN_STOP, BnLibraryDestructor, bn_ctx};

use crate::host::{
    DIAG_ALLOCATION_TOO_LARGE, DIAG_LIBRARY_CONTRACT_BROKEN, HostStringFailure, alloc_host_string,
    destroy_arc_payload, is_valid_out_ptr, read_host_string, read_host_string_checked, record_stop,
    register_arc_payload, release_arc_handle, release_host_string, resolve_arc_ref,
    with_validated_ctx, write_handle_out,
};

/// Qualified ARC class name for `BNString.String`.
const STRING_CLASS: &CStr = bn_provider_abi::c_text!(txt::CLASS_STRING);
/// Qualified ARC class name for `BNString.Tokenizer`.
const TOKENIZER_CLASS: &CStr = bn_provider_abi::c_text!(txt::CLASS_TOKENIZER);

/// Tag constants shared with `BNString.bn` for `ToNumber`.
const NUMBER_KIND_NA: i32 = 0;
const NUMBER_KIND_INT32: i32 = 1;
const NUMBER_KIND_INT64: i32 = 2;
const NUMBER_KIND_FLOAT64: i32 = 3;

/// Sentinel returned by `NativeIndexOf` when the needle is not found.
const INDEX_NOT_FOUND: i32 = -1;

/// Bounded retries after a concurrent Reset or Next changes the cursor.
const TOKEN_COMMIT_RETRIES: usize = 16;

fn guard<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

#[allow(unsafe_code, reason = "C ABI: validates a call-scoped context")]
fn guard_ctx<T>(ctx: *const bn_ctx, fallback: T, body: impl FnOnce(Option<&bn_ctx>) -> T) -> T {
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the ABI caller keeps its context alive for this native call.
        unsafe {
            with_validated_ctx(ctx, |ctx_ref| {
                crate::host::clear_report(ctx_ref);
                body(ctx_ref)
            })
        }
    }))
    .unwrap_or(fallback)
}

const fn number_kind(parsed: ParsedNumber) -> i32 {
    match parsed {
        ParsedNumber::Na => NUMBER_KIND_NA,
        ParsedNumber::Int32(_) => NUMBER_KIND_INT32,
        ParsedNumber::Int64(_) => NUMBER_KIND_INT64,
        ParsedNumber::Float64(_) => NUMBER_KIND_FLOAT64,
    }
}

fn read_string_for_stop(ctx: &bn_ctx, text: *const c_char) -> Result<&str, &'static CStr> {
    read_host_string_checked(ctx, text).map_err(|failure| match failure {
        HostStringFailure::TooLarge => DIAG_ALLOCATION_TOO_LARGE,
        HostStringFailure::Contract => DIAG_LIBRARY_CONTRACT_BROKEN,
    })
}

#[allow(
    unsafe_code,
    reason = "C ABI: clears a validated caller-owned handle slot"
)]
fn handle_call_context(ctx: Option<&bn_ctx>, out: *mut u64) -> Result<&bn_ctx, i32> {
    // SAFETY: write_handle_out checks the slot for null and alignment.
    if !unsafe { write_handle_out(out, 0) } {
        return Err(record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN));
    }
    ctx.ok_or_else(|| record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN))
}

#[allow(
    unsafe_code,
    reason = "C ABI: publishes a registered handle through a validated slot"
)]
fn publish_handle<T>(
    ctx: &bn_ctx,
    class: &'static CStr,
    payload: T,
    destructor: BnLibraryDestructor,
    out: *mut u64,
) -> i32 {
    let Some(handle) = register_arc_payload(ctx, class, payload, destructor) else {
        return record_stop(Some(ctx), DIAG_LIBRARY_CONTRACT_BROKEN);
    };
    // SAFETY: every caller cleared and validated `out` before allocating.
    if !unsafe { write_handle_out(out, handle) } {
        release_arc_handle(ctx, handle);
        return record_stop(Some(ctx), DIAG_LIBRARY_CONTRACT_BROKEN);
    }
    BN_OK
}

#[allow(
    unsafe_code,
    reason = "C ABI: writes STRING pointer result into caller-provided aligned out pointer"
)]
fn write_string_out(out: *mut *mut c_char, value: *mut c_char) -> bool {
    if !is_valid_out_ptr(out) {
        return false;
    }
    // SAFETY: `out` was checked non-null and aligned, and is an ABI out-slot owned by the caller.
    unsafe {
        *out = value;
    }
    true
}

#[allow(
    unsafe_code,
    reason = "C ABI: writes NA flag into caller-provided out pointer"
)]
fn write_na_out(is_na: *mut u8, flag: u8) -> bool {
    if !is_valid_out_ptr(is_na) {
        return false;
    }
    // SAFETY: `is_na` was checked non-null and aligned, and is an ABI out-slot owned by the caller.
    unsafe {
        *is_na = flag;
    }
    true
}

// ---------------------------------------------------------------------------
// Module-level case mapping
// ---------------------------------------------------------------------------

fn map_text_case(
    ctx: *const bn_ctx,
    text: *const c_char,
    out: *mut *mut c_char,
    mapping: CaseMapping,
) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        if !write_string_out(out, ptr::null_mut()) {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        }
        let Some(ctx_ref) = ctx else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let slice = match read_string_for_stop(ctx_ref, text) {
            Ok(slice) => slice,
            Err(diag) => return record_stop(ctx, diag),
        };
        let Ok(mapped) = mapping.apply(slice, slice.is_ascii()) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(host_str) = alloc_host_string(ctx_ref, &mapped.text) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let _ = write_string_out(out, host_str);
        BN_OK
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_to_lower(
    ctx: *const bn_ctx,
    text: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    map_text_case(ctx, text, out, CaseMapping::Lower)
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_to_upper(
    ctx: *const bn_ctx,
    text: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    map_text_case(ctx, text, out, CaseMapping::Upper)
}

// ---------------------------------------------------------------------------
// Module-level ToNumber helpers
// ---------------------------------------------------------------------------

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_native_to_number_kind(ctx: *const bn_ctx, text: *const c_char) -> i32 {
    guard_ctx(ctx, NUMBER_KIND_NA, |ctx| {
        let Some(ctx_ref) = ctx else {
            return NUMBER_KIND_NA;
        };
        let Some(slice) = read_host_string(ctx_ref, text) else {
            return NUMBER_KIND_NA;
        };
        number_kind(parse_number(slice))
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_native_to_int32(ctx: *const bn_ctx, text: *const c_char) -> i32 {
    guard_ctx(ctx, 0, |ctx| {
        let Some(ctx_ref) = ctx else {
            return 0;
        };
        let Some(slice) = read_host_string(ctx_ref, text) else {
            return 0;
        };
        match parse_number(slice) {
            ParsedNumber::Int32(value) => value,
            _ => 0,
        }
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_native_to_int64(ctx: *const bn_ctx, text: *const c_char) -> i64 {
    guard_ctx(ctx, 0, |ctx| {
        let Some(ctx_ref) = ctx else {
            return 0;
        };
        let Some(slice) = read_host_string(ctx_ref, text) else {
            return 0;
        };
        match parse_number(slice) {
            ParsedNumber::Int64(value) => value,
            _ => 0,
        }
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_native_to_float(ctx: *const bn_ctx, text: *const c_char) -> f64 {
    guard_ctx(ctx, 0.0, |ctx| {
        let Some(ctx_ref) = ctx else {
            return 0.0;
        };
        let Some(slice) = read_host_string(ctx_ref, text) else {
            return 0.0;
        };
        match parse_number(slice) {
            ParsedNumber::Float64(value) => value,
            _ => 0.0,
        }
    })
}

// ---------------------------------------------------------------------------
// BNString.String handle lifecycle and methods
// ---------------------------------------------------------------------------

#[allow(unsafe_code, reason = "C ABI exported ARC destructor")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_destroy(payload: *mut c_void) {
    guard((), || destroy_arc_payload::<StringValue>(payload));
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_new(
    ctx: *const bn_ctx,
    text: *const c_char,
    out: *mut u64,
) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        let ctx_ref = match handle_call_context(ctx, out) {
            Ok(ctx_ref) => ctx_ref,
            Err(status) => return status,
        };
        let slice = match read_string_for_stop(ctx_ref, text) {
            Ok(slice) => slice,
            Err(diag) => return record_stop(ctx, diag),
        };
        let Ok(value) = StringValue::new(slice) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        publish_handle(ctx_ref, STRING_CLASS, value, bn_string_string_destroy, out)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_len(ctx: *const bn_ctx, handle: u64) -> i32 {
    guard_ctx(ctx, 0, |ctx| {
        ctx.and_then(|ctx_ref| resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS))
            .map_or(0, StringValue::scalar_len)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_length(ctx: *const bn_ctx, handle: u64) -> i32 {
    bn_string_string_len(ctx, handle)
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_is_empty(ctx: *const bn_ctx, handle: u64) -> i32 {
    guard_ctx(ctx, 0, |ctx| {
        ctx.and_then(|ctx_ref| resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS))
            .map_or(0, |value| i32::from(value.is_empty()))
    })
}

fn map_handle_case(ctx: *const bn_ctx, handle: u64, out: *mut u64, mapping: CaseMapping) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        let ctx_ref = match handle_call_context(ctx, out) {
            Ok(ctx_ref) => ctx_ref,
            Err(status) => return status,
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let Ok(mapped) = current.map_case(mapping) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        publish_handle(ctx_ref, STRING_CLASS, mapped, bn_string_string_destroy, out)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_to_lower(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    map_handle_case(ctx, handle, out, CaseMapping::Lower)
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_to_upper(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    map_handle_case(ctx, handle, out, CaseMapping::Upper)
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_char_at(
    ctx: *const bn_ctx,
    handle: u64,
    index: i32,
    out: *mut *mut c_char,
    is_na: *mut u8,
) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        let out_ok = write_string_out(out, ptr::null_mut());
        let na_ok = write_na_out(is_na, 1);
        if !out_ok || !na_ok {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        }
        let Some(ctx_ref) = ctx else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let Some(scalar) = current.char_at(index) else {
            return BN_OK;
        };
        let mut utf8_buf = [0u8; 4];
        let scalar_str = scalar.encode_utf8(&mut utf8_buf);
        let Some(host_str) = alloc_host_string(ctx_ref, scalar_str) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let _ = write_string_out(out, host_str);
        let _ = write_na_out(is_na, 0);
        BN_OK
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_concat(
    ctx: *const bn_ctx,
    handle: u64,
    other: *const c_char,
    out: *mut u64,
) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        let ctx_ref = match handle_call_context(ctx, out) {
            Ok(ctx_ref) => ctx_ref,
            Err(status) => return status,
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let suffix = match read_string_for_stop(ctx_ref, other) {
            Ok(value) => value,
            Err(diag) => return record_stop(ctx, diag),
        };
        let Ok(joined) = current.concat(suffix) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        publish_handle(ctx_ref, STRING_CLASS, joined, bn_string_string_destroy, out)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_contains(
    ctx: *const bn_ctx,
    handle: u64,
    needle: *const c_char,
) -> i32 {
    guard_ctx(ctx, 0, |ctx| {
        let Some(ctx_ref) = ctx else {
            return 0;
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return 0;
        };
        let Some(pattern) = read_host_string(ctx_ref, needle) else {
            return 0;
        };
        i32::from(current.contains(pattern))
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_index_of(
    ctx: *const bn_ctx,
    handle: u64,
    needle: *const c_char,
) -> i32 {
    guard_ctx(ctx, INDEX_NOT_FOUND, |ctx| {
        let Some(ctx_ref) = ctx else {
            return INDEX_NOT_FOUND;
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return INDEX_NOT_FOUND;
        };
        let Some(pattern) = read_host_string(ctx_ref, needle) else {
            return INDEX_NOT_FOUND;
        };
        current.index_of(pattern).unwrap_or(INDEX_NOT_FOUND)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_trim(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        let ctx_ref = match handle_call_context(ctx, out) {
            Ok(ctx_ref) => ctx_ref,
            Err(status) => return status,
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let trimmed = current.trim_ascii();
        publish_handle(
            ctx_ref,
            STRING_CLASS,
            trimmed,
            bn_string_string_destroy,
            out,
        )
    })
}

/// Zero-copy `BNString.String.Tokenizer(sep)`: shares the underlying `Arc<str>`
/// buffer in O(1) without copying the string bytes.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_tokenizer(
    ctx: *const bn_ctx,
    handle: u64,
    sep: *const c_char,
    out: *mut u64,
) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        let ctx_ref = match handle_call_context(ctx, out) {
            Ok(ctx_ref) => ctx_ref,
            Err(status) => return status,
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let delimiter = match read_string_for_stop(ctx_ref, sep) {
            Ok(delimiter) => delimiter,
            Err(diag) => return record_stop(ctx, diag),
        };
        let Ok(state) = TokenizerState::from_shared(current.shared_text(), delimiter) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        publish_handle(
            ctx_ref,
            TOKENIZER_CLASS,
            Mutex::new(state),
            bn_string_tokenizer_destroy,
            out,
        )
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_number_kind(ctx: *const bn_ctx, handle: u64) -> i32 {
    guard_ctx(ctx, NUMBER_KIND_NA, |ctx| {
        ctx.and_then(|ctx_ref| resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS))
            .map_or(NUMBER_KIND_NA, |value| number_kind(value.to_number()))
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_number_int32(ctx: *const bn_ctx, handle: u64) -> i32 {
    guard_ctx(ctx, 0, |ctx| {
        ctx.and_then(|ctx_ref| resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS))
            .map_or(0, |value| match value.to_number() {
                ParsedNumber::Int32(number) => number,
                _ => 0,
            })
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_number_int64(ctx: *const bn_ctx, handle: u64) -> i64 {
    guard_ctx(ctx, 0, |ctx| {
        ctx.and_then(|ctx_ref| resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS))
            .map_or(0, |value| match value.to_number() {
                ParsedNumber::Int64(number) => number,
                _ => 0,
            })
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_number_float(ctx: *const bn_ctx, handle: u64) -> f64 {
    guard_ctx(ctx, 0.0, |ctx| {
        ctx.and_then(|ctx_ref| resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS))
            .map_or(0.0, |value| match value.to_number() {
                ParsedNumber::Float64(number) => number,
                _ => 0.0,
            })
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_to_string(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        if !write_string_out(out, ptr::null_mut()) {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        }
        let Some(ctx_ref) = ctx else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let Some(host_str) = alloc_host_string(ctx_ref, current.as_str()) else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let _ = write_string_out(out, host_str);
        BN_OK
    })
}

// ---------------------------------------------------------------------------
// BNString.Tokenizer handle lifecycle and methods
// ---------------------------------------------------------------------------

#[allow(unsafe_code, reason = "C ABI exported ARC destructor")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_tokenizer_destroy(payload: *mut c_void) {
    guard((), || {
        destroy_arc_payload::<Mutex<TokenizerState>>(payload);
    });
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_tokenizer_new(
    ctx: *const bn_ctx,
    text: *const c_char,
    sep: *const c_char,
    out: *mut u64,
) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        let ctx_ref = match handle_call_context(ctx, out) {
            Ok(ctx_ref) => ctx_ref,
            Err(status) => return status,
        };
        let source = match read_string_for_stop(ctx_ref, text) {
            Ok(source) => source,
            Err(diag) => return record_stop(ctx, diag),
        };
        let delimiter = match read_string_for_stop(ctx_ref, sep) {
            Ok(delimiter) => delimiter,
            Err(diag) => return record_stop(ctx, diag),
        };
        let Ok(state) = TokenizerState::new(source, delimiter) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        publish_handle(
            ctx_ref,
            TOKENIZER_CLASS,
            Mutex::new(state),
            bn_string_tokenizer_destroy,
            out,
        )
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_tokenizer_reset(ctx: *const bn_ctx, handle: u64) {
    guard_ctx(ctx, (), |ctx| {
        if let Some(mutex) = ctx.and_then(|ctx_ref| {
            resolve_arc_ref::<Mutex<TokenizerState>>(ctx_ref, handle, TOKENIZER_CLASS)
        }) {
            mutex.lock().unwrap_or_else(PoisonError::into_inner).reset();
        }
    });
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_tokenizer_native_next(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
    is_na: *mut u8,
) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        let out_ok = write_string_out(out, ptr::null_mut());
        let na_ok = write_na_out(is_na, 1);
        if !out_ok || !na_ok {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        }
        let Some(ctx_ref) = ctx else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        let Some(mutex) =
            resolve_arc_ref::<Mutex<TokenizerState>>(ctx_ref, handle, TOKENIZER_CLASS)
        else {
            return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
        };
        for _ in 0..TOKEN_COMMIT_RETRIES {
            let preview = {
                let state = mutex.lock().unwrap_or_else(PoisonError::into_inner);
                state.preview()
            };
            let Some(preview) = preview else {
                return BN_OK;
            };
            let Some(token) = preview.text() else {
                return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
            };
            let Some(host_str) = alloc_host_string(ctx_ref, token) else {
                return record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN);
            };
            let committed = {
                let mut state = mutex.lock().unwrap_or_else(PoisonError::into_inner);
                state.commit(&preview)
            };
            if committed {
                let _ = write_string_out(out, host_str);
                let _ = write_na_out(is_na, 0);
                return BN_OK;
            }
            release_host_string(ctx_ref, host_str);
        }
        record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN)
    })
}

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod tests;
