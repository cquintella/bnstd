// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Exported `extern "C"` ABI-0 symbols for `BNLog`.
//!
//! Every entry point is guarded with [`std::panic::catch_unwind`] so no panic
//! can unwind across the C ABI boundary.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};

use bn_core_log::{Level, LogFailure, Logger, Operation, catalog, wire};

use crate::abi_types::{BN_OK, bn_ctx};
use crate::host::{
    HostSink, clear_report, destroy_arc_payload, read_host_string, record_error,
    register_arc_payload, release_arc_handle, resolve_arc_ref, with_validated_ctx,
};
use bn_provider_abi::host::write_handle_out;

/// Qualified ARC class name for `BNLog.Logger`.
const LOGGER_ARC_CLASS: &CStr = c"BNLog.Logger";

fn failed(ctx: Option<&bn_ctx>, operation: &str, failure: &LogFailure) -> i32 {
    record_error(
        ctx,
        failure.code(),
        operation,
        &failure.message(),
        &failure.cause(),
    )
}

#[allow(unsafe_code, reason = "C ABI: validates a call-scoped context")]
fn guard(ctx: *const bn_ctx, body: impl FnOnce(Option<&bn_ctx>) -> i32) -> i32 {
    match catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the ABI caller keeps its context alive for this native call.
        unsafe {
            with_validated_ctx(ctx, |ctx_ref| {
                clear_report(ctx_ref);
                body(ctx_ref)
            })
        }
    })) {
        Ok(status) => status,
        Err(_) => catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: the ABI caller keeps its context alive for this native call.
            unsafe {
                with_validated_ctx(ctx, |ctx_ref| {
                    failed(
                        ctx_ref,
                        catalog::text("op.logger.panic"),
                        &LogFailure::Unavailable(catalog::text("error.panic.cause")),
                    )
                })
            }
        }))
        .unwrap_or(bn_core_log::codes::UNAVAILABLE),
    }
}

fn with_logger(
    ctx: Option<&bn_ctx>,
    handle: u64,
    operation: &str,
    body: impl FnOnce(&mut Logger) -> Result<(), LogFailure>,
) -> i32 {
    let Some(ctx_ref) = ctx else {
        return failed(ctx, operation, &LogFailure::InvalidHandle);
    };
    let Some(mutex) = resolve_arc_ref::<Mutex<Logger>>(ctx_ref, handle, LOGGER_ARC_CLASS) else {
        return failed(ctx, operation, &LogFailure::InvalidHandle);
    };
    let mut logger = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    match body(&mut logger) {
        Ok(()) => BN_OK,
        Err(failure) => failed(ctx, operation, &failure),
    }
}

/// ARC destructor for `BNLog.Logger` payloads. Null is a no-op.
#[allow(unsafe_code, reason = "C ABI exported ARC destructor")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_destroy(payload: *mut c_void) {
    if catch_unwind(AssertUnwindSafe(|| {
        destroy_arc_payload::<Mutex<Logger>>(payload);
    }))
    .is_err()
    {
        // Never unwind across the C ABI boundary.
    }
}

/// `BNLog.Logger.New(label, format, destination) AS Logger OR Error`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_new(
    ctx: *const bn_ctx,
    label: *const c_char,
    format: *const c_char,
    destination: *const c_char,
    out: *mut u64,
) -> i32 {
    guard(ctx, |ctx| {
        let op = Operation::New.name();
        // SAFETY: the ABI caller provides a writable output slot; the helper checks alignment.
        if !unsafe { write_handle_out(out, 0) } {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        }
        let Some(ctx_ref) = ctx else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(sink) = HostSink::from_ctx(ctx_ref) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(label_text) = read_host_string(ctx_ref, label) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(format_text) = read_host_string(ctx_ref, format) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(destination_text) = read_host_string(ctx_ref, destination) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let logger = match Logger::open(
            label_text,
            format_text,
            destination_text,
            sink.imports(),
            &sink,
        ) {
            Ok(logger) => logger,
            Err(failure) => return failed(ctx, op, &failure),
        };
        let Some(handle) = register_arc_payload(
            ctx_ref,
            LOGGER_ARC_CLASS,
            Mutex::new(logger),
            bn_log_logger_destroy,
        ) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        // SAFETY: the ABI caller provides a writable output slot; the helper checks alignment.
        if !unsafe { write_handle_out(out, handle) } {
            release_arc_handle(ctx_ref, handle);
            return failed(ctx, op, &LogFailure::InvalidHandle);
        }
        BN_OK
    })
}

/// `BNLog.Logger.Error` .. `Silly`: writes one event record at `level` (`0..6`).
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_native_write(
    ctx: *const bn_ctx,
    handle: u64,
    level: i32,
    message: *const c_char,
    fields: *const c_char,
) -> i32 {
    guard(ctx, |ctx| {
        let Some(level) = Level::from_i64(i64::from(level)) else {
            return failed(
                ctx,
                catalog::text("op.logger.info"),
                &LogFailure::OutOfRange {
                    what: catalog::text("what.level"),
                    value: i128::from(level),
                    min: Level::Error as i128,
                    max: Level::Silly as i128,
                },
            );
        };
        let op = level.operation();
        let Some(ctx_ref) = ctx else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(sink) = HostSink::from_ctx(ctx_ref) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(message_text) = read_host_string(ctx_ref, message) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(fields_wire) = read_host_string(ctx_ref, fields) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let event = match wire::decode_event(fields_wire) {
            Ok(event) => event,
            Err(failure) => return failed(ctx, op, &failure),
        };
        let event_map = event.fields();
        with_logger(ctx, handle, op, |logger| {
            logger.write_event(&sink, level, message_text, &event_map)
        })
    })
}

/// `BNLog.Logger.Access(request AS Apache) AS VOID OR Error`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_native_access(
    ctx: *const bn_ctx,
    handle: u64,
    fields: *const c_char,
) -> i32 {
    guard(ctx, |ctx| {
        let op = Operation::Access.name();
        let Some(ctx_ref) = ctx else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(sink) = HostSink::from_ctx(ctx_ref) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(fields_wire) = read_host_string(ctx_ref, fields) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let request = match wire::decode_apache(fields_wire) {
            Ok(request) => request,
            Err(failure) => return failed(ctx, op, &failure),
        };
        let request_map = request.fields();
        with_logger(ctx, handle, op, |logger| {
            logger.write_access(&sink, &request_map)
        })
    })
}

/// `BNLog.Logger.SetLevel(minimum AS INTEGER) AS VOID OR Error`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_set_level(ctx: *const bn_ctx, handle: u64, minimum: i32) -> i32 {
    guard(ctx, |ctx| {
        let op = Operation::SetLevel.name();
        with_logger(ctx, handle, op, |logger| {
            logger.set_level(i128::from(minimum))
        })
    })
}

/// `BNLog.Logger.SetDefaults(defaults AS Event) AS VOID OR Error`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_native_set_defaults(
    ctx: *const bn_ctx,
    handle: u64,
    fields: *const c_char,
) -> i32 {
    guard(ctx, |ctx| {
        let op = Operation::SetDefaults.name();
        let Some(ctx_ref) = ctx else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(fields_wire) = read_host_string(ctx_ref, fields) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let defaults = match wire::decode_event(fields_wire) {
            Ok(defaults) => defaults,
            Err(failure) => return failed(ctx, op, &failure),
        };
        let map = defaults.fields();
        with_logger(ctx, handle, op, |logger| logger.set_event_defaults(map))
    })
}

/// `BNLog.Logger.SetAccessDefaults(defaults AS Apache) AS VOID OR Error`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_native_set_access_defaults(
    ctx: *const bn_ctx,
    handle: u64,
    fields: *const c_char,
) -> i32 {
    guard(ctx, |ctx| {
        let op = Operation::SetAccessDefaults.name();
        let Some(ctx_ref) = ctx else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(fields_wire) = read_host_string(ctx_ref, fields) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let defaults = match wire::decode_apache(fields_wire) {
            Ok(defaults) => defaults,
            Err(failure) => return failed(ctx, op, &failure),
        };
        let map = defaults.fields();
        with_logger(ctx, handle, op, |logger| logger.set_access_defaults(map))
    })
}

/// `BNLog.Logger.Flush(timeoutMs AS INTEGER) AS VOID OR Error`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_flush(ctx: *const bn_ctx, handle: u64, timeout_ms: i32) -> i32 {
    guard(ctx, |ctx| {
        let op = Operation::Flush.name();
        let Some(ctx_ref) = ctx else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(sink) = HostSink::from_ctx(ctx_ref) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        with_logger(ctx, handle, op, |logger| {
            logger.flush(&sink, i128::from(timeout_ms))
        })
    })
}

/// `BNLog.Logger.Close(timeoutMs AS INTEGER) AS VOID OR Error`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_log_logger_close(ctx: *const bn_ctx, handle: u64, timeout_ms: i32) -> i32 {
    guard(ctx, |ctx| {
        let op = Operation::Close.name();
        let Some(ctx_ref) = ctx else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        let Some(sink) = HostSink::from_ctx(ctx_ref) else {
            return failed(ctx, op, &LogFailure::InvalidHandle);
        };
        with_logger(ctx, handle, op, |logger| {
            logger.close(&sink, i128::from(timeout_ms))
        })
    })
}

#[cfg(test)]
#[path = "ffi_tests.rs"]
mod tests;
