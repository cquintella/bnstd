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
use std::sync::{Arc, Mutex, PoisonError};

use bn_core_string::{
    CaseMapping, Chunk, ChunkSize, ChunkerState, ParsedNumber, StringValue, TokenPreview,
    TokenizerState, parse_number,
};
use bn_provider_abi::member::MemberFailure;
use bn_provider_abi::numeric::{Region, with_region};
use bn_provider_abi::{na_stop_member, stop_member, void_stop_member};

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
/// Qualified ARC class name for `BNString.Chunker`.
const CHUNKER_CLASS: &CStr = bn_provider_abi::c_text!(txt::CLASS_CHUNKER);

/// Tag constants shared with `BNString.bn` for `ToNumber`.
const NUMBER_KIND_NONE: i64 = 0;
const NUMBER_KIND_INT32: i64 = 1;
const NUMBER_KIND_INT64: i64 = 2;

/// Sentinel returned by `NativeIndexOf` when the needle is not found.
const INDEX_NOT_FOUND: i64 = -1;

/// Bounded retries after a concurrent Reset or Next changes the cursor.
const COMMIT_RETRIES: usize = 16;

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

fn chunker(ctx: &bn_ctx, handle: u64) -> Done<&Mutex<ChunkerState>> {
    resolve_arc_ref(ctx, handle, CHUNKER_CLASS).ok_or(Fail::Contract)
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

#[allow(unsafe_code, reason = "C ABI exported ARC destructor")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_string_destroy(payload: *mut c_void) {
    destroy_arc_payload::<StringValue>(payload);
}

#[allow(unsafe_code, reason = "C ABI exported ARC destructor")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_tokenizer_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<TokenizerState>>(payload);
}

#[allow(unsafe_code, reason = "C ABI exported ARC destructor")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_string_chunker_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<ChunkerState>>(payload);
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

/// A number read once: a `FLOAT` is the result, and a whole number is written to
/// the region of the module, its kind and then its value. The kind is 0 beside a
/// `FLOAT`, and beside the `NA` of a text that is no number.
#[allow(
    unsafe_code,
    reason = "C ABI: writes the region the host lends for this call"
)]
fn number(parsed: ParsedNumber, whole: (*mut u8, i32, i32)) -> Done<Option<f64>> {
    let (kind, value, real) = match parsed {
        ParsedNumber::Na => (NUMBER_KIND_NONE, 0, None),
        ParsedNumber::Float64(value) => (NUMBER_KIND_NONE, 0, Some(value)),
        ParsedNumber::Int32(value) => (NUMBER_KIND_INT32, value.into(), None),
        ParsedNumber::Int64(value) => (NUMBER_KIND_INT64, value, None),
    };
    let (ptr, len, element) = whole;
    let fill =
        |mut region: Region<'_>| region.store_integer(0, kind) && region.store_integer(1, value);
    // SAFETY: the host lends a writable region for this call.
    match unsafe { with_region(ptr, len, element, fill) } {
        Some(true) => Ok(real),
        _ => Err(Fail::Contract),
    }
}

na_stop_member!(
    bn_string_native_to_number(
        source: *const c_char, ptr: *mut u8, len: i32, element: i32
    ) -> f64,
    |ctx| number(parse_number(text(ctx, source)?), (ptr, len, element))
);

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

na_stop_member!(
    bn_string_string_native_to_number(
        handle: u64, ptr: *mut u8, len: i32, element: i32
    ) -> f64,
    |ctx| number(string(ctx, handle)?.to_number(), (ptr, len, element))
);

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

/// A cursor over the parts of a text. A part is inspected first and taken once
/// the host holds its text, so a refused text leaves it available.
trait Cursor {
    type Part;

    fn part(&self) -> Option<Self::Part>;
    fn part_text(part: &Self::Part) -> Option<&str>;
    fn take(&mut self, part: &Self::Part) -> bool;
}

impl Cursor for TokenizerState {
    type Part = TokenPreview;

    fn part(&self) -> Option<TokenPreview> {
        self.preview()
    }

    fn part_text(part: &TokenPreview) -> Option<&str> {
        part.text()
    }

    fn take(&mut self, part: &TokenPreview) -> bool {
        self.commit(part)
    }
}

impl Cursor for ChunkerState {
    type Part = Chunk;

    fn part(&self) -> Option<Chunk> {
        self.preview()
    }

    fn part_text(part: &Chunk) -> Option<&str> {
        part.text()
    }

    fn take(&mut self, part: &Chunk) -> bool {
        self.commit(part)
    }
}

/// The text of the next part. The module asks for one only when a part is left.
fn next_part<C: Cursor>(ctx: &bn_ctx, state: &Mutex<C>) -> Done<*mut c_char> {
    for _ in 0..COMMIT_RETRIES {
        let part = state.lock().unwrap_or_else(PoisonError::into_inner).part();
        let part = part.ok_or(Fail::Contract)?;
        let given = host_text(ctx, C::part_text(&part).ok_or(Fail::Contract)?)?;
        let taken = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(&part);
        if taken {
            return Ok(given);
        }
        release_host_string(ctx, given);
    }
    Err(Fail::Contract)
}

stop_member!(bn_string_tokenizer_native_next(handle: u64) -> *mut c_char, |ctx| {
    next_part(ctx, tokenizer(ctx, handle)?)
});

// ---------------------------------------------------------------------------
// BNString.Chunker
// ---------------------------------------------------------------------------

// The module asks only for sizes inside the contract.
stop_member!(
    bn_string_chunker_new(source: *const c_char, size: i32, overlap: i32) -> u64,
    |ctx| {
        let sizes = ChunkSize::new(size, overlap).ok_or(Fail::Contract)?;
        let state = ChunkerState::new(Arc::from(text(ctx, source)?), sizes);
        let state = Mutex::new(state.map_err(|_| Fail::TooLarge)?);
        publish(ctx, CHUNKER_CLASS, state, bn_string_chunker_destroy)
    }
);

stop_member!(bn_string_chunker_native_has_next(handle: u64) -> i32, |ctx| {
    let state = chunker(ctx, handle)?;
    let has_next = state.lock().unwrap_or_else(PoisonError::into_inner).has_next();
    Ok(has_next.into())
});

stop_member!(bn_string_chunker_native_next(handle: u64) -> *mut c_char, |ctx| {
    next_part(ctx, chunker(ctx, handle)?)
});

stop_member!(bn_string_chunker_position(handle: u64) -> i64, |ctx| {
    let state = chunker(ctx, handle)?;
    let position = state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .last_position();
    i64::try_from(position).map_err(|_| Fail::Contract)
});

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod tests;
