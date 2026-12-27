// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Exported `extern "C"` ABI-0 symbols for `BNString`.
//!
//! Every member enters through the shared forms of `bn_provider_abi::member`:
//! the out-slots, the context and panics are checked before its code runs, and
//! a failure is a stop, never a value.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};

use bn_core_string::{CaseMapping, ParsedNumber, StringValue, TokenizerState, parse_number};
use bn_provider_abi::member::MemberFailure;
use bn_provider_abi::{stop_member, void_stop_member};

use crate::abi_types::{BnLibraryDestructor, HOST_STRING_MAX_BYTES, bn_ctx};
use crate::catalog::generated::string as txt;
use crate::host::{
    DIAG_ALLOCATION_TOO_LARGE, DIAG_LIBRARY_CONTRACT_BROKEN, HostStringFailure,
    alloc_host_text_checked, destroy_arc_payload, read_host_string_checked, record_stop,
    register_arc_payload, release_host_string, resolve_arc_ref,
};

/// Qualified ARC class name for `BNString.String`.
const STRING_CLASS: &CStr = bn_provider_abi::c_text!(txt::CLASS_STRING);
/// Qualified ARC class name for `BNString.Tokenizer`.
const TOKENIZER_CLASS: &CStr = bn_provider_abi::c_text!(txt::CLASS_TOKENIZER);

/// Tag constants shared with `BNString.bn` for `ToNumber`.
const NUMBER_KIND_NA: i64 = 0;
const NUMBER_KIND_INT32: i64 = 1;
const NUMBER_KIND_INT64: i64 = 2;
const NUMBER_KIND_FLOAT64: i64 = 3;

/// Sentinel returned by `NativeIndexOf` when the needle is not found.
const INDEX_NOT_FOUND: i64 = -1;

/// Bounded retries after a concurrent Reset or Next changes the cursor.
const TOKEN_COMMIT_RETRIES: usize = 16;

/// What the body of a member yields.
type Done<T> = Result<T, Fail>;

/// The two ways a `BNString` member stops the program.
#[derive(Clone, Copy)]
enum Fail {
    /// The host broke the contract of the call.
    Contract,
    /// A text passes the bound of a host string.
    TooLarge,
}

impl MemberFailure for Fail {
    fn no_context() -> Self {
        Self::Contract
    }

    /// No member of `BNString` returns an `Error`.
    fn report(self, ctx: Option<&bn_ctx>, _operation: &str) -> i32 {
        self.stop(ctx)
    }

    fn stop(self, ctx: Option<&bn_ctx>) -> i32 {
        let diagnostic = match self {
            Self::Contract => DIAG_LIBRARY_CONTRACT_BROKEN,
            Self::TooLarge => DIAG_ALLOCATION_TOO_LARGE,
        };
        record_stop(ctx, diagnostic)
    }
}

impl From<HostStringFailure> for Fail {
    fn from(failure: HostStringFailure) -> Self {
        match failure {
            HostStringFailure::TooLarge => Self::TooLarge,
            HostStringFailure::Contract => Self::Contract,
        }
    }
}

fn text(ctx: &bn_ctx, text: *const c_char) -> Done<&str> {
    Ok(read_host_string_checked(ctx, text)?)
}

fn host_text(ctx: &bn_ctx, text: &str) -> Done<*mut c_char> {
    Ok(alloc_host_text_checked(ctx, text, HOST_STRING_MAX_BYTES)?)
}

fn string(ctx: &bn_ctx, handle: u64) -> Done<&StringValue> {
    resolve_arc_ref(ctx, handle, STRING_CLASS).ok_or(Fail::Contract)
}

fn tokenizer(ctx: &bn_ctx, handle: u64) -> Done<&Mutex<TokenizerState>> {
    resolve_arc_ref(ctx, handle, TOKENIZER_CLASS).ok_or(Fail::Contract)
}

fn publish<T>(
    ctx: &bn_ctx,
    class: &'static CStr,
    payload: T,
    destructor: BnLibraryDestructor,
) -> Done<u64> {
    register_arc_payload(ctx, class, payload, destructor).ok_or(Fail::Contract)
}

/// The handle of a new `String`; its only failure to be made is its size.
fn new_string<E>(ctx: &bn_ctx, value: Result<StringValue, E>) -> Done<u64> {
    let value = value.map_err(|_| Fail::TooLarge)?;
    publish(ctx, STRING_CLASS, value, bn_string_string_destroy)
}

/// The handle of a new `Tokenizer`, as [`new_string`].
fn new_tokenizer<E>(ctx: &bn_ctx, state: Result<TokenizerState, E>) -> Done<u64> {
    let state = Mutex::new(state.map_err(|_| Fail::TooLarge)?);
    publish(ctx, TOKENIZER_CLASS, state, bn_string_tokenizer_destroy)
}

// ---------------------------------------------------------------------------
// Destructors
// ---------------------------------------------------------------------------

fn destroy<T>(payload: *mut c_void) {
    catch_unwind(AssertUnwindSafe(|| destroy_arc_payload::<T>(payload))).unwrap_or_default();
}

#[allow(unsafe_code, reason = "C ABI exported ARC destructor")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_destroy(payload: *mut c_void) {
    destroy::<StringValue>(payload);
}

#[allow(unsafe_code, reason = "C ABI exported ARC destructor")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_tokenizer_destroy(payload: *mut c_void) {
    destroy::<Mutex<TokenizerState>>(payload);
}

// ---------------------------------------------------------------------------
// Module functions
// ---------------------------------------------------------------------------

fn map_text_case(ctx: &bn_ctx, source: *const c_char, mapping: CaseMapping) -> Done<*mut c_char> {
    let source = text(ctx, source)?;
    let mapped = mapping.apply(source, source.is_ascii());
    host_text(ctx, &mapped.map_err(|_| Fail::TooLarge)?.text)
}

stop_member!(bn_string_to_lower(source: *const c_char) -> *mut c_char, |ctx| {
    map_text_case(ctx, source, CaseMapping::Lower)
});

stop_member!(bn_string_to_upper(source: *const c_char) -> *mut c_char, |ctx| {
    map_text_case(ctx, source, CaseMapping::Upper)
});

const fn number_kind(parsed: ParsedNumber) -> i64 {
    match parsed {
        ParsedNumber::Na => NUMBER_KIND_NA,
        ParsedNumber::Int32(_) => NUMBER_KIND_INT32,
        ParsedNumber::Int64(_) => NUMBER_KIND_INT64,
        ParsedNumber::Float64(_) => NUMBER_KIND_FLOAT64,
    }
}

// The module reads a number only after its kind, so a number of another kind
// is a broken contract.

fn int32(parsed: ParsedNumber) -> Done<i64> {
    match parsed {
        ParsedNumber::Int32(value) => Ok(value.into()),
        _ => Err(Fail::Contract),
    }
}

fn int64(parsed: ParsedNumber) -> Done<i64> {
    match parsed {
        ParsedNumber::Int64(value) => Ok(value),
        _ => Err(Fail::Contract),
    }
}

fn float(parsed: ParsedNumber) -> Done<f64> {
    match parsed {
        ParsedNumber::Float64(value) => Ok(value),
        _ => Err(Fail::Contract),
    }
}

stop_member!(bn_string_native_to_number_kind(source: *const c_char) -> i64, |ctx| {
    Ok(number_kind(parse_number(text(ctx, source)?)))
});

stop_member!(bn_string_native_to_int32(source: *const c_char) -> i64, |ctx| {
    int32(parse_number(text(ctx, source)?))
});

stop_member!(bn_string_native_to_int64(source: *const c_char) -> i64, |ctx| {
    int64(parse_number(text(ctx, source)?))
});

stop_member!(bn_string_native_to_float(source: *const c_char) -> f64, |ctx| {
    float(parse_number(text(ctx, source)?))
});

// ---------------------------------------------------------------------------
// BNString.String
// ---------------------------------------------------------------------------

stop_member!(bn_string_string_new(source: *const c_char) -> u64, |ctx| {
    new_string(ctx, StringValue::new(text(ctx, source)?))
});

stop_member!(bn_string_string_len(handle: u64) -> i64, |ctx| {
    Ok(string(ctx, handle)?.scalar_len().into())
});

stop_member!(bn_string_string_length(handle: u64) -> i64, |ctx| {
    Ok(string(ctx, handle)?.scalar_len().into())
});

stop_member!(bn_string_string_is_empty(handle: u64) -> i32, |ctx| {
    Ok(string(ctx, handle)?.is_empty().into())
});

stop_member!(bn_string_string_to_lower(handle: u64) -> u64, |ctx| {
    new_string(ctx, string(ctx, handle)?.map_case(CaseMapping::Lower))
});

stop_member!(bn_string_string_to_upper(handle: u64) -> u64, |ctx| {
    new_string(ctx, string(ctx, handle)?.map_case(CaseMapping::Upper))
});

// The module asks only for an index inside the text.
stop_member!(
    bn_string_string_native_char_at(handle: u64, index: i32) -> *mut c_char,
    |ctx| {
        let scalar = string(ctx, handle)?.char_at(index).ok_or(Fail::Contract)?;
        let mut utf8 = [0_u8; char::MAX.len_utf8()];
        host_text(ctx, scalar.encode_utf8(&mut utf8))
    }
);

stop_member!(bn_string_string_concat(handle: u64, other: *const c_char) -> u64, |ctx| {
    new_string(ctx, string(ctx, handle)?.concat(text(ctx, other)?))
});

stop_member!(bn_string_string_contains(handle: u64, needle: *const c_char) -> i32, |ctx| {
    Ok(string(ctx, handle)?.contains(text(ctx, needle)?).into())
});

stop_member!(
    bn_string_string_native_index_of(handle: u64, needle: *const c_char) -> i64,
    |ctx| {
        let found = string(ctx, handle)?.index_of(text(ctx, needle)?);
        Ok(found.map_or(INDEX_NOT_FOUND, i64::from))
    }
);

stop_member!(bn_string_string_trim(handle: u64) -> u64, |ctx| {
    publish(
        ctx,
        STRING_CLASS,
        string(ctx, handle)?.trim_ascii(),
        bn_string_string_destroy,
    )
});

// Zero-copy `BNString.String.Tokenizer(sep)`: shares the underlying `Arc<str>`
// buffer in O(1) without copying the string bytes.
stop_member!(
    bn_string_string_native_tokenizer(handle: u64, sep: *const c_char) -> u64,
    |ctx| {
        let source = string(ctx, handle)?.shared_text();
        new_tokenizer(ctx, TokenizerState::from_shared(source, text(ctx, sep)?))
    }
);

stop_member!(bn_string_string_native_number_kind(handle: u64) -> i64, |ctx| {
    Ok(number_kind(string(ctx, handle)?.to_number()))
});

stop_member!(bn_string_string_native_number_int32(handle: u64) -> i64, |ctx| {
    int32(string(ctx, handle)?.to_number())
});

stop_member!(bn_string_string_native_number_int64(handle: u64) -> i64, |ctx| {
    int64(string(ctx, handle)?.to_number())
});

stop_member!(bn_string_string_native_number_float(handle: u64) -> f64, |ctx| {
    float(string(ctx, handle)?.to_number())
});

stop_member!(bn_string_string_to_string(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, string(ctx, handle)?.as_str())
});

// ---------------------------------------------------------------------------
// BNString.Tokenizer
// ---------------------------------------------------------------------------

stop_member!(
    bn_string_tokenizer_new(source: *const c_char, sep: *const c_char) -> u64,
    |ctx| new_tokenizer(ctx, TokenizerState::new(text(ctx, source)?, text(ctx, sep)?))
);

void_stop_member!(bn_string_tokenizer_reset(handle: u64), |ctx| {
    let state = tokenizer(ctx, handle)?;
    state.lock().unwrap_or_else(PoisonError::into_inner).reset();
    Ok(())
});

stop_member!(bn_string_tokenizer_native_has_next(handle: u64) -> i32, |ctx| {
    let state = tokenizer(ctx, handle)?;
    let has_next = state.lock().unwrap_or_else(PoisonError::into_inner).has_next();
    Ok(has_next.into())
});

/// The next token; the cursor moves only once the host holds its text. The
/// module asks for one only when a field is left.
fn next_token(ctx: &bn_ctx, state: &Mutex<TokenizerState>) -> Done<*mut c_char> {
    for _ in 0..TOKEN_COMMIT_RETRIES {
        let preview = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .preview();
        let preview = preview.ok_or(Fail::Contract)?;
        let token = host_text(ctx, preview.text().ok_or(Fail::Contract)?)?;
        let committed = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .commit(&preview);
        if committed {
            return Ok(token);
        }
        release_host_string(ctx, token);
    }
    Err(Fail::Contract)
}

stop_member!(bn_string_tokenizer_native_next(handle: u64) -> *mut c_char, |ctx| {
    next_token(ctx, tokenizer(ctx, handle)?)
});

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod tests;
