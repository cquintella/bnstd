// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Exported `extern "C"` ABI-0 symbols for `BNString`.
//!
//! Every entry point is guarded with [`std::panic::catch_unwind`] so no panic
//! can unwind across the C ABI boundary.

use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

use bn_core_string::{ParsedNumber, StringValue, TokenizerState, parse_number};

use crate::abi_types::{BN_OK, BN_STOP, bn_ctx};

use crate::host::{
    DIAG_ALLOCATION_TOO_LARGE, alloc_host_string, destroy_arc_payload, read_host_string,
    record_stop, register_arc_payload, resolve_arc_mut, resolve_arc_ref,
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
    reason = "C ABI: writes handle result into caller-provided out pointer"
)]
fn write_handle_out(out: *mut u64, handle: u64) -> bool {
    if out.is_null() {
        return false;
    }
    // SAFETY: `out` was checked non-null and is an ABI out-slot owned by the caller.
    unsafe {
        *out = handle;
    }
    true
}

#[allow(
    unsafe_code,
    reason = "C ABI: writes STRING pointer result into caller-provided out pointer"
)]
fn write_string_out(out: *mut *mut c_char, value: *mut c_char) -> bool {
    if out.is_null() {
        return false;
    }
    // SAFETY: `out` was checked non-null and is an ABI out-slot owned by the caller.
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
    if is_na.is_null() {
        return false;
    }
    // SAFETY: `is_na` was checked non-null and is an ABI out-slot owned by the caller.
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
    guard(NUMBER_KIND_NA, || {
        let Some(slice) = read_host_string(ctx, text) else {
            return NUMBER_KIND_NA;
        };
        number_kind(parse_number(slice))
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_native_to_int32(ctx: *const bn_ctx, text: *const c_char) -> i32 {
    guard(0, || {
        let Some(slice) = read_host_string(ctx, text) else {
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
    guard(0, || {
        let Some(slice) = read_host_string(ctx, text) else {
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
    guard(0.0, || {
        let Some(slice) = read_host_string(ctx, text) else {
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
    guard(0, || {
        let Some(slice) = read_host_string(ctx, text) else {
            return 0;
        };
        let value = StringValue::new(slice).unwrap_or_else(|_| {
            // Host-allocated string larger than MAX_STRING_BYTES: clamp via empty fallback
            // only if unrepresentable, never returning handle 0 for a valid host call.
            StringValue::from_host_bounded(slice)
        });
        register_arc_payload(ctx, STRING_CLASS, value, bn_string_string_destroy).unwrap_or(0)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_len(ctx: *const bn_ctx, handle: u64) -> i32 {
    guard(0, || {
        resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS).map_or(0, StringValue::scalar_len)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_length(ctx: *const bn_ctx, handle: u64) -> i32 {
    bn_string_string_len(ctx, handle)
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_low_caps(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    guard(BN_STOP, || {
        let _ = write_handle_out(out, 0);
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Ok(lowered) = current.low_caps() else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(new_handle) =
            register_arc_payload(ctx, STRING_CLASS, lowered, bn_string_string_destroy)
        else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        if !write_handle_out(out, new_handle) {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        BN_OK
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_hi_caps(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    guard(BN_STOP, || {
        let _ = write_handle_out(out, 0);
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Ok(uppered) = current.hi_caps() else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(new_handle) =
            register_arc_payload(ctx, STRING_CLASS, uppered, bn_string_string_destroy)
        else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        if !write_handle_out(out, new_handle) {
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
    guard(BN_OK, || {
        let _ = write_string_out(out, ptr::null_mut());
        let _ = write_na_out(is_na, 1);
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return BN_OK;
        };
        let Some(scalar) = current.char_at(index) else {
            return BN_OK;
        };
        let Some(host_str) = alloc_host_string(ctx, &scalar) else {
            return BN_OK;
        };
        if write_string_out(out, host_str) && write_na_out(is_na, 0) {
            return BN_OK;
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
    guard(BN_STOP, || {
        let _ = write_handle_out(out, 0);
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(suffix) = read_host_string(ctx, other) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Ok(joined) = current.concat(suffix) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(new_handle) =
            register_arc_payload(ctx, STRING_CLASS, joined, bn_string_string_destroy)
        else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        if !write_handle_out(out, new_handle) {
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
    guard(0, || {
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return 0;
        };
        let Some(pattern) = read_host_string(ctx, needle) else {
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
    guard(INDEX_NOT_FOUND, || {
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return INDEX_NOT_FOUND;
        };
        let Some(pattern) = read_host_string(ctx, needle) else {
            return INDEX_NOT_FOUND;
        };
        current.index_of(pattern).unwrap_or(INDEX_NOT_FOUND)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_trim(ctx: *const bn_ctx, handle: u64) -> u64 {
    guard(0, || {
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return 0;
        };
        let trimmed = current.trim_ascii();
        register_arc_payload(ctx, STRING_CLASS, trimmed, bn_string_string_destroy).unwrap_or(0)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_tokenizer(
    ctx: *const bn_ctx,
    handle: u64,
    sep: *const c_char,
    out: *mut u64,
) -> i32 {
    guard(BN_STOP, || {
        let _ = write_handle_out(out, 0);
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(delimiter) = read_host_string(ctx, sep) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Ok(state) = TokenizerState::from_shared(current.shared_text(), delimiter) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(tok_handle) =
            register_arc_payload(ctx, TOKENIZER_CLASS, state, bn_string_tokenizer_destroy)
        else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        if !write_handle_out(out, tok_handle) {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        }
        BN_OK
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_number_kind(ctx: *const bn_ctx, handle: u64) -> i32 {
    guard(NUMBER_KIND_NA, || {
        resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS)
            .map_or(NUMBER_KIND_NA, |value| number_kind(value.to_number()))
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_number_int32(ctx: *const bn_ctx, handle: u64) -> i32 {
    guard(0, || {
        resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS).map_or(0, |value| {
            match value.to_number() {
                ParsedNumber::Int32(number) => number,
                _ => 0,
            }
        })
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_number_int64(ctx: *const bn_ctx, handle: u64) -> i64 {
    guard(0, || {
        resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS).map_or(0, |value| {
            match value.to_number() {
                ParsedNumber::Int64(number) => number,
                _ => 0,
            }
        })
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_native_number_float(ctx: *const bn_ctx, handle: u64) -> f64 {
    guard(0.0, || {
        resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS).map_or(0.0, |value| {
            match value.to_number() {
                ParsedNumber::Float64(number) => number,
                _ => 0.0,
            }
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
    guard(BN_STOP, || {
        let _ = write_string_out(out, ptr::null_mut());
        let Some(current) = resolve_arc_ref::<StringValue>(ctx, handle, STRING_CLASS) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        let Some(host_str) = alloc_host_string(ctx, current.as_str()) else {
            return record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE);
        };
        if !write_string_out(out, host_str) {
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
    guard((), || destroy_arc_payload::<TokenizerState>(payload));
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_tokenizer_new(
    ctx: *const bn_ctx,
    text: *const c_char,
    sep: *const c_char,
) -> u64 {
    guard(0, || {
        let Some(source) = read_host_string(ctx, text) else {
            return 0;
        };
        let Some(delimiter) = read_host_string(ctx, sep) else {
            return 0;
        };
        let state = TokenizerState::new(source, delimiter)
            .unwrap_or_else(|_| TokenizerState::from_host_unbounded(source, delimiter));
        register_arc_payload(ctx, TOKENIZER_CLASS, state, bn_string_tokenizer_destroy).unwrap_or(0)
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_tokenizer_reset(ctx: *const bn_ctx, handle: u64) {
    guard((), || {
        if let Some(state) = resolve_arc_mut::<TokenizerState>(ctx, handle, TOKENIZER_CLASS) {
            state.reset();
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
    guard(BN_OK, || {
        let _ = write_string_out(out, ptr::null_mut());
        let _ = write_na_out(is_na, 1);
        let Some(state) = resolve_arc_mut::<TokenizerState>(ctx, handle, TOKENIZER_CLASS) else {
            return BN_OK;
        };
        let Some(token) = state.next_token() else {
            return BN_OK;
        };
        let Some(host_str) = alloc_host_string(ctx, token) else {
            return BN_OK;
        };
        if write_string_out(out, host_str) && write_na_out(is_na, 0) {
            return BN_OK;
        }
        BN_OK
    })
}

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod tests;
