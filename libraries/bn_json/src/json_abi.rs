// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(clippy::missing_errors_doc)] // Every failure is a `JsonFailure`.
#![allow(clippy::doc_markdown)] // Status constant names appear bare in prose.
#![allow(clippy::must_use_candidate)] // Statuses are checked at every BNJson call site.

//! C ABI for compiled `BNJson`. The document table lives in `bn_core_json`;
//! these exports only marshal pointers and record `JsonFailure` for
//! `bn_rt_error_take`.

use std::ffi::c_char;

use bn_abi::bn_ctx;

use bn_core_json::{
    JsonFailure, append_moved, append_value, array, clone_document, element, get_json, get_json_at,
    get_string, get_value, has, kind, length, move_into, move_into_at, number, object,
    parse_document, release, retain, set_at, set_value, stringify_document,
};

use crate::{c_str, c_string};

pub(crate) const BN_JSON_OK: i32 = 0;
/// A null pointer from the caller; emitted code never passes one.
pub(crate) const BN_JSON_INVALID_ARGUMENT: i32 = 1;
/// The handle was released.
pub(crate) const BN_JSON_INVALID_HANDLE: i32 = 2;
/// Any other failure; its report is recorded for `bn_rt_error_take`.
pub(crate) const BN_JSON_FAILED: i32 = 3;

type Outcome<T> = Result<T, JsonFailure>;

// ---- C ABI ---------------------------------------------------------------

/// Records `failure` on the call's context and returns its status.
fn failed(ctx: *const bn_ctx, operation: &str, failure: &JsonFailure) -> i32 {
    let _code = bn_abi::report_failure(
        ctx,
        failure.code(),
        operation,
        &failure.message(),
        &failure.cause(),
    );
    if *failure == JsonFailure::InvalidHandle {
        BN_JSON_INVALID_HANDLE
    } else {
        BN_JSON_FAILED
    }
}

/// The status of a VOID member.
fn status(ctx: *const bn_ctx, operation: &str, outcome: Outcome<()>) -> i32 {
    outcome.map_or_else(|failure| failed(ctx, operation, &failure), |()| BN_JSON_OK)
}

/// A value member: writes the value through `out` and returns the status.
#[allow(unsafe_code)]
fn value_out<T>(ctx: *const bn_ctx, operation: &str, out: *mut T, outcome: Outcome<T>) -> i32 {
    if out.is_null() {
        return BN_JSON_INVALID_ARGUMENT;
    }
    match outcome {
        Ok(value) => {
            // SAFETY: `out` is non-null and points at the caller's slot.
            unsafe { *out = value };
            BN_JSON_OK
        }
        Err(failure) => failed(ctx, operation, &failure),
    }
}

/// A string member: writes the newly allocated C string through `out` and returns the status.
#[allow(unsafe_code)]
fn string_out(
    ctx: *const bn_ctx,
    operation: &str,
    out: *mut *mut c_char,
    outcome: Outcome<String>,
) -> i32 {
    if out.is_null() {
        return BN_JSON_INVALID_ARGUMENT;
    }
    match outcome {
        Ok(text) => {
            // SAFETY: `out` is non-null and points at the caller's slot.
            unsafe { *out = c_string(&text) };
            BN_JSON_OK
        }
        Err(failure) => failed(ctx, operation, &failure),
    }
}

/// A handle member: the handle through `out` and the status.
#[allow(unsafe_code)] // C ABI: writes the handle through the caller's pointer.
fn handle_out(ctx: *const bn_ctx, operation: &str, out: *mut u64, outcome: Outcome<u64>) -> i32 {
    if out.is_null() {
        return BN_JSON_INVALID_ARGUMENT;
    }
    match outcome {
        Ok(handle) => {
            // SAFETY: `out` is non-null and points at the caller's u64 slot.
            unsafe { *out = handle };
            BN_JSON_OK
        }
        Err(failure) => failed(ctx, operation, &failure),
    }
}

/// A new, empty object. Returns its handle.
#[allow(unsafe_code)] // C ABI: no input, opaque handle out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_object(_ctx: *const bn_ctx) -> u64 {
    object()
}

/// A new, empty array.
#[allow(unsafe_code)] // C ABI: no input, opaque handle out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_array(_ctx: *const bn_ctx) -> u64 {
    array()
}

/// Parses `text` under the 0.3 bounds, writing the handle through `out`.
#[allow(unsafe_code)] // C ABI: STRING in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_parse(ctx: *const bn_ctx, text: *const c_char, out: *mut u64) -> i32 {
    let Some(text) = c_str(text) else {
        return BN_JSON_INVALID_ARGUMENT;
    };
    handle_out(ctx, "BNJson.Json.Parse", out, parse_document(text))
}

/// Serializes a document, writing the string through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_stringify(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    string_out(
        ctx,
        "BNJson.Json.Stringify",
        out,
        stringify_document(handle),
    )
}

/// The document's kind as an owned string; `""` for an unknown handle.
#[allow(unsafe_code)] // C ABI: opaque handle in, owned STRING out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_kind(_ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    c_string(kind(handle).unwrap_or_default())
}

/// Whether `key` is present. `0` or `1`.
#[allow(unsafe_code)] // C ABI: opaque handle plus STRING in, boolean out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_has(_ctx: *const bn_ctx, handle: u64, key: *const c_char) -> i32 {
    c_str(key).map_or(0, |key| i32::from(has(handle, key)))
}

/// Member or element count; writes count through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_length(ctx: *const bn_ctx, handle: u64, out: *mut i64) -> i32 {
    value_out(ctx, "BNJson.Json.Length", out, length(handle))
}

/// Duplicates a document, writing the new handle through `out`.
#[allow(unsafe_code)] // C ABI: opaque handle in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_clone(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    handle_out(
        ctx,
        "BNJson.Json.Clone",
        out,
        clone_document(handle).ok_or(JsonFailure::InvalidHandle),
    )
}

/// One more binding holds the document behind `handle` (a copy). Handle 0 is
/// the error case of `Json OR Error`, which holds no document.
#[allow(unsafe_code)] // C ABI: opaque handle in, status out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_retain(_ctx: *const bn_ctx, handle: u64) -> i32 {
    if handle == 0 {
        return BN_JSON_OK;
    }
    if retain(handle) {
        BN_JSON_OK
    } else {
        BN_JSON_INVALID_HANDLE
    }
}

/// Drops a document reference. [`BN_JSON_INVALID_HANDLE`] when it was already released,
/// so a double `RELEASE` is reported rather than ignored. Handle 0 is the error case
/// of `Json OR Error`, which holds no document.
#[allow(unsafe_code)] // C ABI: opaque handle in, status out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_release(_ctx: *const bn_ctx, handle: u64) -> i32 {
    if handle == 0 {
        return BN_JSON_OK;
    }
    if release(handle) {
        BN_JSON_OK
    } else {
        BN_JSON_INVALID_HANDLE
    }
}

/// Defines a key write `$name(handle, key, args) -> status` of the value
/// `$value` (an `Outcome<serde_json::Value>` of the args).
macro_rules! key_write {
    ($name:ident, $member:literal, ($($arg:ident: $ty:ty),*), $value:expr) => {
        #[doc = concat!("`BNJson.Json.", $member, "`.")]
        #[allow(unsafe_code)] // C ABI: opaque handle plus STRING in, status out.
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(ctx: *const bn_ctx, handle: u64, key: *const c_char $(, $arg: $ty)*) -> i32 {
            let Some(key) = c_str(key) else {
                return BN_JSON_INVALID_ARGUMENT;
            };
            let value: Outcome<serde_json::Value> = $value;
            status(ctx,
                concat!("BNJson.Json.", $member),
                value.and_then(|value| set_value(handle, key, value)),
            )
        }
    };
}

/// Defines an index write `$name(handle, index, args) -> status`.
macro_rules! index_write {
    ($name:ident, $member:literal, ($($arg:ident: $ty:ty),*), $value:expr) => {
        #[doc = concat!("`BNJson.Json.", $member, "`.")]
        #[allow(unsafe_code)] // C ABI: opaque handle in, status out.
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(ctx: *const bn_ctx, handle: u64, index: i64 $(, $arg: $ty)*) -> i32 {
            let value: Outcome<serde_json::Value> = $value;
            status(ctx,
                concat!("BNJson.Json.", $member),
                value.and_then(|value| set_at(handle, index, value)),
            )
        }
    };
}

/// Defines an append `$name(handle, args) -> status`.
macro_rules! append {
    ($name:ident, $member:literal, ($($arg:ident: $ty:ty),*), $value:expr) => {
        #[doc = concat!("`BNJson.Json.", $member, "`.")]
        #[allow(unsafe_code)] // C ABI: opaque handle in, status out.
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(ctx: *const bn_ctx, handle: u64 $(, $arg: $ty)*) -> i32 {
            let value: Outcome<serde_json::Value> = $value;
            status(ctx,
                concat!("BNJson.Json.", $member),
                value.and_then(|value| append_value(handle, value)),
            )
        }
    };
}

/// A STRING value; a null pointer never comes from emitted code.
#[allow(clippy::unnecessary_wraps)] // Same shape as `number` for the ABI macros.
fn text_value(value: *const c_char) -> Outcome<serde_json::Value> {
    Ok(serde_json::Value::String(
        c_str(value).unwrap_or_default().to_owned(),
    ))
}

#[allow(clippy::unnecessary_wraps)] // Same shape as `number` for the ABI macros.
fn integer_value(value: i64) -> Outcome<serde_json::Value> {
    Ok(serde_json::Value::from(value))
}

#[allow(clippy::unnecessary_wraps)] // Same shape as `number` for the ABI macros.
fn boolean_value(value: i32) -> Outcome<serde_json::Value> {
    Ok(serde_json::Value::Bool(value != 0))
}

const NULL_VALUE: Outcome<serde_json::Value> = Ok(serde_json::Value::Null);

key_write!(bn_rt_json_set_string, "SetString", (value: *const c_char), text_value(value));
key_write!(bn_rt_json_set_integer, "SetInteger", (value: i64), integer_value(value));
key_write!(bn_rt_json_set_float, "SetFloat", (value: f64), number(value));
key_write!(bn_rt_json_set_boolean, "SetBoolean", (value: i32), boolean_value(value));
key_write!(bn_rt_json_set_null, "SetNull", (), NULL_VALUE);

index_write!(bn_rt_json_set_string_at, "SetStringAt", (value: *const c_char), text_value(value));
index_write!(bn_rt_json_set_integer_at, "SetIntegerAt", (value: i64), integer_value(value));
index_write!(bn_rt_json_set_float_at, "SetFloatAt", (value: f64), number(value));
index_write!(bn_rt_json_set_boolean_at, "SetBooleanAt", (value: i32), boolean_value(value));
index_write!(bn_rt_json_set_null_at, "SetNullAt", (), NULL_VALUE);

append!(bn_rt_json_append_string, "AppendString", (value: *const c_char), text_value(value));
append!(bn_rt_json_append_integer, "AppendInteger", (value: i64), integer_value(value));
append!(bn_rt_json_append_float, "AppendFloat", (value: f64), number(value));
append!(bn_rt_json_append_boolean, "AppendBoolean", (value: i32), boolean_value(value));
append!(bn_rt_json_append_null, "AppendNull", (), NULL_VALUE);

/// Moves `child` into `parent` under `key`, consuming the child handle.
#[allow(unsafe_code)] // C ABI: two opaque handles plus STRING in, status out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_set_json(
    ctx: *const bn_ctx,
    parent: u64,
    key: *const c_char,
    child: u64,
) -> i32 {
    let Some(key) = c_str(key) else {
        return BN_JSON_INVALID_ARGUMENT;
    };
    status(ctx, "BNJson.Json.SetJson", move_into(parent, key, child))
}

/// Moves `child` into the array at `index`, consuming the child handle.
#[allow(unsafe_code)] // C ABI: two opaque handles in, status out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_set_json_at(
    ctx: *const bn_ctx,
    parent: u64,
    index: i64,
    child: u64,
) -> i32 {
    status(
        ctx,
        "BNJson.Json.SetJsonAt",
        move_into_at(parent, index, child),
    )
}

/// Appends `child` onto an array, consuming the child handle.
#[allow(unsafe_code)] // C ABI: two opaque handles in, status out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_append_json(ctx: *const bn_ctx, parent: u64, child: u64) -> i32 {
    status(ctx, "BNJson.Json.AppendJson", append_moved(parent, child))
}

/// Reads a STRING member into a freshly allocated string through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_string(
    ctx: *const bn_ctx,
    handle: u64,
    key: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(key) = c_str(key) else {
        return BN_JSON_INVALID_ARGUMENT;
    };
    string_out(ctx, "BNJson.Json.GetString", out, get_string(handle, key))
}

/// Reads an INTEGER member, writing the value through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_integer(
    ctx: *const bn_ctx,
    handle: u64,
    key: *const c_char,
    out: *mut i64,
) -> i32 {
    let Some(key) = c_str(key) else {
        return BN_JSON_INVALID_ARGUMENT;
    };
    value_out(
        ctx,
        "BNJson.Json.GetInteger",
        out,
        get_value(handle, key, "INTEGER", serde_json::Value::as_i64),
    )
}

/// Reads a FLOAT member, writing the value through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_float(
    ctx: *const bn_ctx,
    handle: u64,
    key: *const c_char,
    out: *mut f64,
) -> i32 {
    let Some(key) = c_str(key) else {
        return BN_JSON_INVALID_ARGUMENT;
    };
    value_out(
        ctx,
        "BNJson.Json.GetFloat",
        out,
        get_value(handle, key, "FLOAT", serde_json::Value::as_f64),
    )
}

/// Reads a BOOLEAN member as `0` or `1`, writing the value through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_boolean(
    ctx: *const bn_ctx,
    handle: u64,
    key: *const c_char,
    out: *mut i32,
) -> i32 {
    let Some(key) = c_str(key) else {
        return BN_JSON_INVALID_ARGUMENT;
    };
    let outcome = get_value(handle, key, "BOOLEAN", serde_json::Value::as_bool).map(i32::from);
    value_out(ctx, "BNJson.Json.GetBoolean", out, outcome)
}

/// A fresh handle to the member under `key`, writing it through `out`. The
/// parent is not consumed; the caller owns the new handle.
#[allow(unsafe_code)] // C ABI: opaque handle plus STRING in, opaque handle out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_json(
    ctx: *const bn_ctx,
    handle: u64,
    key: *const c_char,
    out: *mut u64,
) -> i32 {
    let Some(key) = c_str(key) else {
        return BN_JSON_INVALID_ARGUMENT;
    };
    handle_out(ctx, "BNJson.Json.GetJson", out, get_json(handle, key))
}

/// Reads a STRING element through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_string_at(
    ctx: *const bn_ctx,
    handle: u64,
    index: i64,
    out: *mut *mut c_char,
) -> i32 {
    let outcome = element(handle, index, "STRING", |value| {
        value.as_str().map(str::to_owned)
    });
    string_out(ctx, "BNJson.Json.GetStringAt", out, outcome)
}

/// Reads an INTEGER element, writing the value through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_integer_at(
    ctx: *const bn_ctx,
    handle: u64,
    index: i64,
    out: *mut i64,
) -> i32 {
    let outcome = element(handle, index, "INTEGER", serde_json::Value::as_i64);
    value_out(ctx, "BNJson.Json.GetIntegerAt", out, outcome)
}

/// Reads a FLOAT element, writing the value through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_float_at(
    ctx: *const bn_ctx,
    handle: u64,
    index: i64,
    out: *mut f64,
) -> i32 {
    let outcome = element(handle, index, "FLOAT", serde_json::Value::as_f64);
    value_out(ctx, "BNJson.Json.GetFloatAt", out, outcome)
}

/// Reads a BOOLEAN element as `0` or `1`, writing the value through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_boolean_at(
    ctx: *const bn_ctx,
    handle: u64,
    index: i64,
    out: *mut i32,
) -> i32 {
    let outcome = element(handle, index, "BOOLEAN", serde_json::Value::as_bool).map(i32::from);
    value_out(ctx, "BNJson.Json.GetBooleanAt", out, outcome)
}

/// A fresh handle to element `index`, writing it through `out`.
#[allow(unsafe_code)] // C ABI: opaque handle in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_get_json_at(
    ctx: *const bn_ctx,
    handle: u64,
    index: i64,
    out: *mut u64,
) -> i32 {
    handle_out(
        ctx,
        "BNJson.Json.GetJsonAt",
        out,
        get_json_at(handle, index),
    )
}

#[cfg(test)]
#[path = "json_abi_tests.rs"]
mod tests;
