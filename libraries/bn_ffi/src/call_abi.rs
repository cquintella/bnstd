// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `C.Handle`, `C.HandleResult`, `C.Args` and `C.Call` (`bnffi.md`,
//! sections 1.4 and 1.6).

use bn_core_ffi::catalog::generated::ffi as txt;
use std::ffi::c_char;

use bn_core_ffi::ffi::{
    CValuePayload, TYPE_ARGS, TYPE_HANDLE_RESULT, args_add_record, args_count_record,
    call_c_function_with_args_record, handle_result_child_record, read_c_string, record_handle_ptr,
};
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::host::{
    Outcome, alloc_host_string, export, export_status, export_with, ffi_search_paths,
    read_host_string,
};

use crate::array_abi::region_alive;
use crate::record::{
    ArgsClass, HandleClass, HandleResultClass, failed, invalid, payload, publish, publish_new,
    resolve, resolve_any,
};

const CALL: &str = "Call";
const READ_STRING: &str = "ReadString";

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_handle_read_string(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    let body = move |ctx: Option<&bn_ctx>| {
        let ctx = ctx.ok_or(BN_NULL_ARGUMENT)?;
        let record = resolve::<HandleClass>(ctx, handle)
            .ok_or_else(|| invalid(ctx, READ_STRING, txt::MSG_INVALID_HANDLE_RECORD))?;
        let address = {
            let held = record
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record_handle_ptr(&held).map_err(|error| failed(ctx, READ_STRING, &error))?
        };
        let text = read_c_string(address).map_err(|error| failed(ctx, READ_STRING, &error))?;
        alloc_host_string(ctx, &text)
            .ok_or_else(|| invalid(ctx, READ_STRING, txt::MSG_THE_C_STRING_IS_TOO_LONG_FOR_A))
    };
    // SAFETY: the host passes a readable context and an out-slot for this call.
    unsafe { export_with(ctx, out, std::ptr::null_mut(), body) }
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_handle_result_new(ctx: *const bn_ctx, out: *mut u64) -> i32 {
    let body = |ctx: Option<&bn_ctx>| {
        publish_new::<HandleResultClass>(ctx, TYPE_HANDLE_RESULT, CValuePayload::HandleResult(None))
    };
    // SAFETY: the host passes a readable context and an out-slot for this call.
    unsafe { export(ctx, out, body) }
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_handle_result_is_null(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut i32,
) -> i32 {
    let body = move |ctx: Option<&bn_ctx>| {
        let held = payload::<HandleResultClass>(ctx, handle)?;
        Ok(i32::from(!matches!(
            held,
            CValuePayload::HandleResult(Some(_))
        )))
    };
    // SAFETY: the host passes a readable context and an out-slot for this call.
    unsafe { export(ctx, out, body) }
}

/// The non-null pointer of a `C.HandleResult` as a `C.Handle`; the module
/// calls it only after `IsNull()` answered `FALSE`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_handle_result_pointer(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut u64,
) -> i32 {
    let body = move |ctx: Option<&bn_ctx>| {
        let child = ctx
            .and_then(|ctx| resolve::<HandleResultClass>(ctx, handle))
            .and_then(|record| handle_result_child_record(&record))
            .ok_or(BN_NULL_ARGUMENT)?;
        publish::<HandleClass>(ctx, child)
    };
    // SAFETY: the host passes a readable context and an out-slot for this call.
    unsafe { export(ctx, out, body) }
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_args_new(ctx: *const bn_ctx, out: *mut u64) -> i32 {
    let body = |ctx: Option<&bn_ctx>| {
        publish_new::<ArgsClass>(ctx, TYPE_ARGS, CValuePayload::Args(Vec::new()))
    };
    // SAFETY: the host passes a readable context and an out-slot for this call.
    unsafe { export(ctx, out, body) }
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_args_add(ctx: *const bn_ctx, args: u64, value: u64) -> i32 {
    let body = move |ctx: Option<&bn_ctx>| {
        let ctx = ctx.ok_or(BN_NULL_ARGUMENT)?;
        let list = resolve::<ArgsClass>(ctx, args).ok_or(BN_NULL_ARGUMENT)?;
        let item = resolve_any(ctx, value).ok_or(BN_NULL_ARGUMENT)?;
        if args_add_record(&list, item) {
            Ok(())
        } else {
            Err(BN_NULL_ARGUMENT)
        }
    };
    // SAFETY: the host passes a readable context for this call.
    unsafe { export_status(ctx, body) }
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_args_count(ctx: *const bn_ctx, args: u64, out: *mut i64) -> i32 {
    let body = move |ctx: Option<&bn_ctx>| {
        let list = ctx
            .and_then(|ctx| resolve::<ArgsClass>(ctx, args))
            .ok_or(BN_NULL_ARGUMENT)?;
        i64::try_from(args_count_record(&list)).map_err(|_| BN_NULL_ARGUMENT)
    };
    // SAFETY: the host passes a readable context and an out-slot for this call.
    unsafe { export(ctx, out, body) }
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_call(
    ctx: *const bn_ctx,
    library: *const c_char,
    symbol: *const c_char,
    args: u64,
    result: u64,
) -> i32 {
    let body = move |ctx: Option<&bn_ctx>| -> Outcome<()> {
        let ctx = ctx.ok_or(BN_NULL_ARGUMENT)?;
        let library = read_host_string(ctx, library)
            .ok_or_else(|| invalid(ctx, CALL, txt::MSG_INVALID_LIBRARY_NAME))?;
        let symbol = read_host_string(ctx, symbol)
            .ok_or_else(|| invalid(ctx, CALL, txt::MSG_INVALID_SYMBOL_NAME))?;
        let args = resolve::<ArgsClass>(ctx, args)
            .ok_or_else(|| invalid(ctx, CALL, txt::MSG_INVALID_ARGS_HANDLE))?;
        let paths = ffi_search_paths(ctx)
            .ok_or_else(|| invalid(ctx, CALL, txt::MSG_INVALID_LIBRARY_SEARCH_DIRECTORY))?;
        let result = resolve_any(ctx, result)
            .ok_or_else(|| invalid(ctx, CALL, txt::MSG_INVALID_RESULT_HANDLE))?;
        call_c_function_with_args_record(library, symbol, &paths, &args, &result, &|id| {
            region_alive(ctx, id)
        })
        .map_err(|error| failed(ctx, CALL, &error))
    };
    // SAFETY: the host passes a readable context for this call.
    unsafe { export_status(ctx, body) }
}
