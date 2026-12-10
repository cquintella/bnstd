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

use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Mutex, PoisonError};

use bn_core_string::{ParsedNumber, StringValue, TokenizerState, parse_number};

use crate::abi_types::{BN_OK, BN_STOP, bn_ctx};

use crate::host::{
    DIAG_ALLOCATION_TOO_LARGE, alloc_host_string, destroy_arc_payload, is_valid_out_ptr,
    read_host_string, record_stop, register_arc_payload, release_arc_handle, release_host_string,
    resolve_arc_ref, with_validated_ctx, write_handle_out,
};

/// Qualified ARC class name for `BNString.String`.
const STRING_CLASS: &CStr = c"BNString.String";
/// Qualified ARC class name for `BNString.Tokenizer`.
const TOKENIZER_CLASS: &CStr = c"BNString.Tokenizer";

/// Tag constants shared with `BNString.bn` for `ToNumber`.
const NUMBER_KIND_NA: i32 = 0;
const NUMBER_KIND_INT32: i32 = 1;
const NUMBER_KIND_INT64: i32 = 2;
const NUMBER_KIND_FLOAT64: i32 = 3;

/// Sentinel returned by `NativeIndexOf` when the needle is not found.
const INDEX_NOT_FOUND: i32 = -1;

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
pub extern "C" fn bn_string_string_new(ctx: *const bn_ctx, text: *const c_char) -> u64 {
    guard_ctx(ctx, 0, |ctx| {
        let Some(ctx_ref) = ctx else {
            return 0;
        };
        let Some(slice) = read_host_string(ctx_ref, text) else {
            return 0;
        };
        let Ok(value) = StringValue::new(slice) else {
            return 0;
        };
        register_arc_payload(ctx_ref, STRING_CLASS, value, bn_string_string_destroy).unwrap_or(0)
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

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_low_caps(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        // SAFETY: the ABI caller provides a writable output slot; the helper checks alignment.
        if !unsafe { write_handle_out(out, 0) } {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        let Some(ctx_ref) = ctx else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Ok(lowered) = current.low_caps() else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(new_handle) =
            register_arc_payload(ctx_ref, STRING_CLASS, lowered, bn_string_string_destroy)
        else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        // SAFETY: the ABI caller provides a writable output slot; the helper checks alignment.
        if !unsafe { write_handle_out(out, new_handle) } {
            release_arc_handle(ctx_ref, new_handle);
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        BN_OK
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_hi_caps(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    guard_ctx(ctx, BN_STOP, |ctx| {
        // SAFETY: the ABI caller provides a writable output slot; the helper checks alignment.
        if !unsafe { write_handle_out(out, 0) } {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        let Some(ctx_ref) = ctx else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Ok(uppered) = current.hi_caps() else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(new_handle) =
            register_arc_payload(ctx_ref, STRING_CLASS, uppered, bn_string_string_destroy)
        else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        // SAFETY: the ABI caller provides a writable output slot; the helper checks alignment.
        if !unsafe { write_handle_out(out, new_handle) } {
            release_arc_handle(ctx_ref, new_handle);
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        BN_OK
    })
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
    guard_ctx(ctx, BN_OK, |ctx| {
        let out_ok = write_string_out(out, ptr::null_mut());
        let na_ok = write_na_out(is_na, 1);
        if !out_ok || !na_ok {
            return BN_OK;
        }
        let Some(ctx_ref) = ctx else {
            return BN_OK;
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return BN_OK;
        };
        let Some(scalar) = current.char_at(index) else {
            return BN_OK;
        };
        let mut utf8_buf = [0u8; 4];
        let scalar_str = scalar.encode_utf8(&mut utf8_buf);
        let Some(host_str) = alloc_host_string(ctx_ref, scalar_str) else {
            return BN_OK;
        };
        if !write_string_out(out, host_str) || !write_na_out(is_na, 0) {
            let _ = write_string_out(out, ptr::null_mut());
            release_host_string(ctx_ref, host_str);
        }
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
        // SAFETY: the ABI caller provides a writable output slot; the helper checks alignment.
        if !unsafe { write_handle_out(out, 0) } {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        let Some(ctx_ref) = ctx else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(suffix) = read_host_string(ctx_ref, other) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Ok(joined) = current.concat(suffix) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(new_handle) =
            register_arc_payload(ctx_ref, STRING_CLASS, joined, bn_string_string_destroy)
        else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        // SAFETY: the ABI caller provides a writable output slot; the helper checks alignment.
        if !unsafe { write_handle_out(out, new_handle) } {
            release_arc_handle(ctx_ref, new_handle);
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        BN_OK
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
pub extern "C" fn bn_string_string_trim(ctx: *const bn_ctx, handle: u64) -> u64 {
    guard_ctx(ctx, 0, |ctx| {
        let Some(ctx_ref) = ctx else {
            return 0;
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return 0;
        };
        let trimmed = current.trim_ascii();
        register_arc_payload(ctx_ref, STRING_CLASS, trimmed, bn_string_string_destroy).unwrap_or(0)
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
) -> u64 {
    guard_ctx(ctx, 0, |ctx| {
        let Some(ctx_ref) = ctx else {
            return 0;
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return 0;
        };
        let Some(delimiter) = read_host_string(ctx_ref, sep) else {
            return 0;
        };
        let Ok(state) = TokenizerState::from_shared(current.shared_text(), delimiter) else {
            return 0;
        };
        register_arc_payload(
            ctx_ref,
            TOKENIZER_CLASS,
            Mutex::new(state),
            bn_string_tokenizer_destroy,
        )
        .unwrap_or(0)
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
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        let Some(ctx_ref) = ctx else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(current) = resolve_arc_ref::<StringValue>(ctx_ref, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(host_str) = alloc_host_string(ctx_ref, current.as_str()) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        if !write_string_out(out, host_str) {
            release_host_string(ctx_ref, host_str);
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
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
) -> u64 {
    guard_ctx(ctx, 0, |ctx| {
        let Some(ctx_ref) = ctx else {
            return 0;
        };
        let Some(source) = read_host_string(ctx_ref, text) else {
            return 0;
        };
        let Some(delimiter) = read_host_string(ctx_ref, sep) else {
            return 0;
        };
        let Ok(state) = TokenizerState::new(source, delimiter) else {
            return 0;
        };
        register_arc_payload(
            ctx_ref,
            TOKENIZER_CLASS,
            Mutex::new(state),
            bn_string_tokenizer_destroy,
        )
        .unwrap_or(0)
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
    guard_ctx(ctx, BN_OK, |ctx| {
        let out_ok = write_string_out(out, ptr::null_mut());
        let na_ok = write_na_out(is_na, 1);
        if !out_ok || !na_ok {
            return BN_OK;
        }
        let Some(ctx_ref) = ctx else {
            return BN_OK;
        };
        let Some(mutex) =
            resolve_arc_ref::<Mutex<TokenizerState>>(ctx_ref, handle, TOKENIZER_CLASS)
        else {
            return BN_OK;
        };
        let mut state = mutex.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(token) = state.next_token() else {
            return BN_OK;
        };
        let Some(host_str) = alloc_host_string(ctx_ref, token) else {
            return BN_OK;
        };
        if !write_string_out(out, host_str) || !write_na_out(is_na, 0) {
            let _ = write_string_out(out, ptr::null_mut());
            release_host_string(ctx_ref, host_str);
        }
        BN_OK
    })
}

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod tests;
