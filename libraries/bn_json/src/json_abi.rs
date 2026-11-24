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

use std::ffi::{CStr, c_char, c_void};

use bn_abi::bn_ctx;

use bn_core_json::{
    JsonDocument, JsonFailure, append_moved, append_value, array, clone_document, element,
    get_json, get_json_at, get_string, get_value, has, kind, length, move_into, move_into_at,
    number, object, parse_document, set_at, set_value, stringify_document,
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

const JSON_ARC_CLASS: &CStr = c"BNJson.Json";

/// Destructor registered with the core ARC for `BNJson.Json` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(doc))` in `register_json`.
        drop(unsafe { Box::from_raw(payload.cast::<JsonDocument>()) });
    }
}

#[allow(unsafe_code)]
fn register_json(ctx: *const bn_ctx, doc: JsonDocument) -> u64 {
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: `ctx` was checked non-null and `host` is valid for the call.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return 0;
    }
    let payload = Box::into_raw(Box::new(doc)).cast::<c_void>();
    // SAFETY: `ctx` was checked non-null and `host` is valid for the call.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_register = unsafe { (*host).arc_register };
    let id = arc_register(
        host_context,
        JSON_ARC_CLASS.as_ptr(),
        payload,
        Some(bn_rt_json_destroy),
    );
    if id == 0 {
        // SAFETY: `payload` was just allocated and not registered.
        drop(unsafe { Box::from_raw(payload.cast::<JsonDocument>()) });
    }
    id
}

#[allow(unsafe_code)]
fn resolve_json<'a>(ctx: *const bn_ctx, handle: u64) -> Outcome<&'a JsonDocument> {
    if ctx.is_null() || handle == 0 {
        return Err(JsonFailure::InvalidHandle);
    }
    // SAFETY: `ctx` was checked non-null and `host` is valid for the call.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return Err(JsonFailure::InvalidHandle);
    }
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_resolve = unsafe { (*host).arc_resolve };
    let ptr = arc_resolve(host_context, handle, JSON_ARC_CLASS.as_ptr());
    if ptr.is_null() {
        Err(JsonFailure::InvalidHandle)
    } else {
        // SAFETY: `ptr` was registered for `JsonDocument` under `JSON_ARC_CLASS`.
        Ok(unsafe { &*ptr.cast::<JsonDocument>() })
    }
}

/// A handle member: registers the document in the core ARC, writes the handle
/// through `out`, and returns the status.
#[allow(unsafe_code)] // C ABI: writes the handle through the caller's pointer.
fn handle_out(
    ctx: *const bn_ctx,
    operation: &str,
    out: *mut u64,
    outcome: Outcome<JsonDocument>,
) -> i32 {
    if out.is_null() {
        return BN_JSON_INVALID_ARGUMENT;
    }
    match outcome {
        Ok(doc) => {
            let handle = register_json(ctx, doc);
            if handle == 0 {
                return BN_JSON_FAILED;
            }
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
pub extern "C" fn bn_rt_json_object(ctx: *const bn_ctx) -> u64 {
    register_json(ctx, object())
}

/// A new, empty array.
#[allow(unsafe_code)] // C ABI: no input, opaque handle out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_array(ctx: *const bn_ctx) -> u64 {
    register_json(ctx, array())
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
        resolve_json(ctx, handle).and_then(stringify_document),
    )
}

/// The document's kind as an owned string; `""` for an unknown handle.
#[allow(unsafe_code)] // C ABI: opaque handle in, owned STRING out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_kind(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    let text = resolve_json(ctx, handle)
        .ok()
        .and_then(kind)
        .unwrap_or_default();
    c_string(text)
}

/// Whether `key` is present. `0` or `1`.
#[allow(unsafe_code)] // C ABI: opaque handle plus STRING in, boolean out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_has(ctx: *const bn_ctx, handle: u64, key: *const c_char) -> i32 {
    c_str(key).map_or(0, |key| {
        resolve_json(ctx, handle).map_or(0, |doc| i32::from(has(doc, key)))
    })
}

/// Member or element count; writes count through `out`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_length(ctx: *const bn_ctx, handle: u64, out: *mut i64) -> i32 {
    value_out(
        ctx,
        "BNJson.Json.Length",
        out,
        resolve_json(ctx, handle).and_then(length),
    )
}

/// Duplicates a document, writing the new handle through `out`.
#[allow(unsafe_code)] // C ABI: opaque handle in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_clone(ctx: *const bn_ctx, handle: u64, out: *mut u64) -> i32 {
    handle_out(
        ctx,
        "BNJson.Json.Clone",
        out,
        resolve_json(ctx, handle).and_then(clone_document),
    )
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
                resolve_json(ctx, handle).and_then(|doc| value.and_then(|value| set_value(doc, key, value))),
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
                resolve_json(ctx, handle).and_then(|doc| value.and_then(|value| set_at(doc, index, value))),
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
                resolve_json(ctx, handle).and_then(|doc| value.and_then(|value| append_value(doc, value))),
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
    let outcome = resolve_json(ctx, parent).and_then(|parent_doc| {
        resolve_json(ctx, child).and_then(|child_doc| move_into(parent_doc, key, child_doc))
    });
    status(ctx, "BNJson.Json.SetJson", outcome)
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
    let outcome = resolve_json(ctx, parent).and_then(|parent_doc| {
        resolve_json(ctx, child).and_then(|child_doc| move_into_at(parent_doc, index, child_doc))
    });
    status(ctx, "BNJson.Json.SetJsonAt", outcome)
}

/// Appends `child` onto an array, consuming the child handle.
#[allow(unsafe_code)] // C ABI: two opaque handles in, status out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_json_append_json(ctx: *const bn_ctx, parent: u64, child: u64) -> i32 {
    let outcome = resolve_json(ctx, parent).and_then(|parent_doc| {
        resolve_json(ctx, child).and_then(|child_doc| append_moved(parent_doc, child_doc))
    });
    status(ctx, "BNJson.Json.AppendJson", outcome)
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
    string_out(
        ctx,
        "BNJson.Json.GetString",
        out,
        resolve_json(ctx, handle).and_then(|doc| get_string(doc, key)),
    )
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
        resolve_json(ctx, handle)
            .and_then(|doc| get_value(doc, key, "INTEGER", serde_json::Value::as_i64)),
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
        resolve_json(ctx, handle)
            .and_then(|doc| get_value(doc, key, "FLOAT", serde_json::Value::as_f64)),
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
    let outcome = resolve_json(ctx, handle)
        .and_then(|doc| get_value(doc, key, "BOOLEAN", serde_json::Value::as_bool))
        .map(i32::from);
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
    handle_out(
        ctx,
        "BNJson.Json.GetJson",
        out,
        resolve_json(ctx, handle).and_then(|doc| get_json(doc, key)),
    )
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
    let outcome = resolve_json(ctx, handle).and_then(|doc| {
        element(doc, index, "STRING", |value| {
            value.as_str().map(str::to_owned)
        })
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
    let outcome = resolve_json(ctx, handle)
        .and_then(|doc| element(doc, index, "INTEGER", serde_json::Value::as_i64));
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
    let outcome = resolve_json(ctx, handle)
        .and_then(|doc| element(doc, index, "FLOAT", serde_json::Value::as_f64));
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
    let outcome = resolve_json(ctx, handle)
        .and_then(|doc| element(doc, index, "BOOLEAN", serde_json::Value::as_bool))
        .map(i32::from);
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
        resolve_json(ctx, handle).and_then(|doc| get_json_at(doc, index)),
    )
}

#[cfg(test)]
#[path = "json_abi_tests.rs"]
mod tests;
