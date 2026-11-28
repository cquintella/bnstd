// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI exports for `BNFfi` standard module native calls.

#![allow(unsafe_code)]
#![allow(
    clippy::missing_safety_doc,
    clippy::match_same_arms,
    clippy::manual_let_else,
    clippy::cast_possible_truncation,
    clippy::allow_attributes_without_reason,
    reason = "C ABI exports for libffi record payloads"
)]

use std::ffi::{CStr, c_char, c_void};

use bn_core_ffi::ffi::{
    CValuePayload, ERROR_INVALID_ARGUMENT, Record, SharedRecord, TYPE_ARGS, TYPE_BOOL,
    TYPE_BYTE_ARRAY, TYPE_DOUBLE, TYPE_DOUBLE_ARRAY, TYPE_FLOAT, TYPE_FLOAT_ARRAY, TYPE_HANDLE,
    TYPE_HANDLE_RESULT, TYPE_INT, TYPE_INT8, TYPE_INT8_ARRAY, TYPE_INT16, TYPE_INT16_ARRAY,
    TYPE_INT32, TYPE_INT32_ARRAY, TYPE_INT64, TYPE_INT64_ARRAY, TYPE_LONG, TYPE_SIZE_T,
    TYPE_STRING, TYPE_UINT, TYPE_UINT8, TYPE_UINT16, TYPE_UINT16_ARRAY, TYPE_UINT32,
    TYPE_UINT32_ARRAY, TYPE_UINT64, TYPE_UINT64_ARRAY, TYPE_ULONG, TYPE_VOID, args_add_record,
    args_count_record, array_read_from_record, array_write_to_record,
    call_c_function_with_args_record, handle_result_child_record, read_c_string, record_handle_ptr,
};

const FFI_ARC_CLASSES: &[&CStr] = &[
    c"BNFfi.Int8",
    c"BNFfi.UInt8",
    c"BNFfi.Int16",
    c"BNFfi.UInt16",
    c"BNFfi.Int32",
    c"BNFfi.UInt32",
    c"BNFfi.Int64",
    c"BNFfi.UInt64",
    c"BNFfi.Int",
    c"BNFfi.UInt",
    c"BNFfi.Long",
    c"BNFfi.ULong",
    c"BNFfi.SizeT",
    c"BNFfi.Float",
    c"BNFfi.Double",
    c"BNFfi.Bool",
    c"BNFfi.String",
    c"BNFfi.Void",
    c"BNFfi.Handle",
    c"BNFfi.HandleResult",
    c"BNFfi.ByteArray",
    c"BNFfi.Int8Array",
    c"BNFfi.Int16Array",
    c"BNFfi.Int32Array",
    c"BNFfi.Int64Array",
    c"BNFfi.UInt16Array",
    c"BNFfi.UInt32Array",
    c"BNFfi.UInt64Array",
    c"BNFfi.FloatArray",
    c"BNFfi.DoubleArray",
    c"BNFfi.Args",
];

fn class_for_type_code(type_code: u32) -> &'static CStr {
    match type_code {
        TYPE_INT8 => c"BNFfi.Int8",
        TYPE_UINT8 => c"BNFfi.UInt8",
        TYPE_INT16 => c"BNFfi.Int16",
        TYPE_UINT16 => c"BNFfi.UInt16",
        TYPE_INT32 => c"BNFfi.Int32",
        TYPE_UINT32 => c"BNFfi.UInt32",
        TYPE_INT64 => c"BNFfi.Int64",
        TYPE_UINT64 => c"BNFfi.UInt64",
        TYPE_INT => c"BNFfi.Int",
        TYPE_UINT => c"BNFfi.UInt",
        TYPE_LONG => c"BNFfi.Long",
        TYPE_ULONG => c"BNFfi.ULong",
        TYPE_SIZE_T => c"BNFfi.SizeT",
        TYPE_FLOAT => c"BNFfi.Float",
        TYPE_DOUBLE => c"BNFfi.Double",
        TYPE_BOOL => c"BNFfi.Bool",
        TYPE_STRING => c"BNFfi.String",
        TYPE_HANDLE => c"BNFfi.Handle",
        TYPE_HANDLE_RESULT => c"BNFfi.HandleResult",
        TYPE_BYTE_ARRAY => c"BNFfi.ByteArray",
        TYPE_INT8_ARRAY => c"BNFfi.Int8Array",
        TYPE_INT16_ARRAY => c"BNFfi.Int16Array",
        TYPE_INT32_ARRAY => c"BNFfi.Int32Array",
        TYPE_INT64_ARRAY => c"BNFfi.Int64Array",
        TYPE_UINT16_ARRAY => c"BNFfi.UInt16Array",
        TYPE_UINT32_ARRAY => c"BNFfi.UInt32Array",
        TYPE_UINT64_ARRAY => c"BNFfi.UInt64Array",
        TYPE_FLOAT_ARRAY => c"BNFfi.FloatArray",
        TYPE_DOUBLE_ARRAY => c"BNFfi.DoubleArray",
        TYPE_ARGS => c"BNFfi.Args",
        _ => c"BNFfi.Void",
    }
}

fn effective_ctx(ctx: *const bn_abi::bn_ctx) -> *const bn_abi::bn_ctx {
    if ctx.is_null() {
        bn_rt::bn_abi_program_context()
    } else {
        ctx
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_destroy(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }
    // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(SharedRecord))`.
    drop(unsafe { Box::from_raw(payload.cast::<SharedRecord>()) });
}

fn register_shared_record(ctx: *const bn_abi::bn_ctx, class: &CStr, record: SharedRecord) -> u64 {
    let ctx = effective_ctx(ctx);
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: `ctx` is non-null and valid for the active call.
    let host = unsafe { (*ctx).host };
    // SAFETY: `ctx` is valid.
    let host_context = unsafe { (*ctx).host_context };
    if host.is_null() {
        return 0;
    }
    // SAFETY: `host` is a live `bn_host_v1`.
    let arc_register = unsafe { (*host).arc_register };
    let payload = Box::into_raw(Box::new(record)).cast::<c_void>();
    arc_register(
        host_context,
        class.as_ptr(),
        payload,
        Some(bn_rt_ffi_destroy),
    )
}

fn allocate_record(ctx: *const bn_abi::bn_ctx, type_code: u32, payload: CValuePayload) -> u64 {
    register_shared_record(
        ctx,
        class_for_type_code(type_code),
        Record::shared(type_code, payload),
    )
}

fn resolve_record(ctx: *const bn_abi::bn_ctx, handle: u64, class: &CStr) -> Option<SharedRecord> {
    let ctx = effective_ctx(ctx);
    if ctx.is_null() || handle == 0 {
        return None;
    }
    // SAFETY: `ctx` is non-null and valid for the active call.
    let host = unsafe { (*ctx).host };
    // SAFETY: `ctx` is valid.
    let host_context = unsafe { (*ctx).host_context };
    if host.is_null() {
        return None;
    }
    // SAFETY: `host` is a live `bn_host_v1`.
    let arc_resolve = unsafe { (*host).arc_resolve };
    let ptr = arc_resolve(host_context, handle, class.as_ptr());
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `ptr` points at a live `SharedRecord` registered under `class`.
    Some(std::sync::Arc::clone(unsafe {
        &*ptr.cast::<SharedRecord>()
    }))
}

fn resolve_any_record(ctx: *const bn_abi::bn_ctx, handle: u64) -> Option<SharedRecord> {
    FFI_ARC_CLASSES
        .iter()
        .find_map(|class| resolve_record(ctx, handle, class))
}

fn failed(
    ctx: *const bn_abi::bn_ctx,
    code: i32,
    operation: &str,
    message: &str,
    cause: &str,
) -> i32 {
    if ctx.is_null() {
        bn_rt::set_error_report(code, operation, message, cause);
        code
    } else {
        bn_abi::report_failure(ctx, code, operation, message, cause)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int8_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_INT8, CValuePayload::Int8(val as i8))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint8_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_UINT8, CValuePayload::UInt8(low_byte(val)))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int16_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_INT16, CValuePayload::Int16(val as i16))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint16_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_UINT16, CValuePayload::UInt16(low_u16(val)))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int32_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_INT32, CValuePayload::Int32(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint32_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_UINT32, CValuePayload::UInt32(val.cast_unsigned()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int64_new(ctx: *const bn_abi::bn_ctx, val: i64) -> u64 {
    allocate_record(ctx, TYPE_INT64, CValuePayload::Int64(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint64_new(ctx: *const bn_abi::bn_ctx, val: i64) -> u64 {
    allocate_record(ctx, TYPE_UINT64, CValuePayload::UInt64(val.cast_unsigned()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_INT, CValuePayload::Int(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_UINT, CValuePayload::UInt(val.cast_unsigned()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_long_new(ctx: *const bn_abi::bn_ctx, val: i64) -> u64 {
    allocate_record(ctx, TYPE_LONG, CValuePayload::Long(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_ulong_new(ctx: *const bn_abi::bn_ctx, val: i64) -> u64 {
    allocate_record(ctx, TYPE_ULONG, CValuePayload::ULong(val.cast_unsigned()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_sizet_new(ctx: *const bn_abi::bn_ctx, val: i64) -> u64 {
    allocate_record(ctx, TYPE_SIZE_T, CValuePayload::SizeT(val.cast_unsigned()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_float_new(ctx: *const bn_abi::bn_ctx, val: f64) -> u64 {
    allocate_record(ctx, TYPE_FLOAT, CValuePayload::Float(val as f32))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_double_new(ctx: *const bn_abi::bn_ctx, val: f64) -> u64 {
    allocate_record(ctx, TYPE_DOUBLE, CValuePayload::Double(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_bool_new(ctx: *const bn_abi::bn_ctx, val: i32) -> u64 {
    allocate_record(ctx, TYPE_BOOL, CValuePayload::Bool(val != 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_string_new(ctx: *const bn_abi::bn_ctx, text: *const c_char) -> u64 {
    let s = bn_rt::string::string_text(text).unwrap_or_default();
    allocate_record(ctx, TYPE_STRING, CValuePayload::String(s))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_void_new(ctx: *const bn_abi::bn_ctx) -> u64 {
    allocate_record(ctx, TYPE_VOID, CValuePayload::Void)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_handle_result_new(ctx: *const bn_abi::bn_ctx) -> u64 {
    allocate_record(ctx, TYPE_HANDLE_RESULT, CValuePayload::HandleResult(None))
}

fn new_array_record(
    ctx: *const bn_abi::bn_ctx,
    type_code: u32,
    data_ptr: *mut u8,
    element_size: usize,
    count: i32,
) -> u64 {
    let payload = build_array_payload(
        ctx,
        data_ptr,
        element_size,
        usize::try_from(count).unwrap_or(0),
    );
    allocate_record(ctx, type_code, payload)
}

fn build_array_payload(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    element_size: usize,
    count: usize,
) -> CValuePayload {
    if element_size.checked_mul(count).is_none() || count > isize::MAX as usize {
        return CValuePayload::Void;
    }
    let region_arc_id = if data_ptr.is_null() || !bn_abi::has_machine_regions(ctx) {
        None
    } else {
        // SAFETY: every native region allocated by `bnc` stores its 64-bit ARC
        // ObjectId at offset -8 (`REGION_HEADER_BYTES - ID_OFFSET`), immediately
        // before `data_ptr`, inside the same allocation.
        let id_slot = unsafe { data_ptr.byte_sub(8) };
        // SAFETY: eight readable bytes at `id_slot`; `read_unaligned` needs no
        // alignment.
        let arc_id = unsafe { id_slot.cast::<u64>().read_unaligned() };
        if !bn_rt::arc_abi::is_object_alive(arc_id) {
            bn_rt::arc_abi::abort_use_after_release();
        }
        Some(arc_id)
    };
    CValuePayload::Array {
        data: data_ptr,
        element_size,
        count,
        region_arc_id,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_byte_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_BYTE_ARRAY, data_ptr, 1, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int8_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_INT8_ARRAY, data_ptr, 1, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int16_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_INT16_ARRAY, data_ptr, 2, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int32_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_INT32_ARRAY, data_ptr, 4, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int64_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_INT64_ARRAY, data_ptr, 8, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint16_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_UINT16_ARRAY, data_ptr, 2, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint32_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_UINT32_ARRAY, data_ptr, 4, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint64_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_UINT64_ARRAY, data_ptr, 8, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_float_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_FLOAT_ARRAY, data_ptr, 4, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_double_array_new(
    ctx: *const bn_abi::bn_ctx,
    data_ptr: *mut u8,
    count: i32,
    _elem: i32,
) -> u64 {
    new_array_record(ctx, TYPE_DOUBLE_ARRAY, data_ptr, 8, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_int8(ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.Int8") else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::Int8(v) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_uint8(ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.UInt8") else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::UInt8(v) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_int16(ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.Int16") else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::Int16(v) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_uint16(ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.UInt16") else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::UInt16(v) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_int32(ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.Int32")
        .or_else(|| resolve_record(ctx, handle, c"BNFfi.Int"))
    else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::Int32(v) | CValuePayload::Int(v) => v,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_uint32(ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.UInt32")
        .or_else(|| resolve_record(ctx, handle, c"BNFfi.UInt"))
    else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::UInt32(v) | CValuePayload::UInt(v) => v.cast_signed(),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_int64(ctx: *const bn_abi::bn_ctx, handle: u64) -> i64 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.Int64")
        .or_else(|| resolve_record(ctx, handle, c"BNFfi.Long"))
    else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::Int64(v) | CValuePayload::Long(v) => v,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_uint64(ctx: *const bn_abi::bn_ctx, handle: u64) -> i64 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.UInt64")
        .or_else(|| resolve_record(ctx, handle, c"BNFfi.ULong"))
        .or_else(|| resolve_record(ctx, handle, c"BNFfi.SizeT"))
    else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::UInt64(v) | CValuePayload::ULong(v) | CValuePayload::SizeT(v) => {
            v.cast_signed()
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_float(ctx: *const bn_abi::bn_ctx, handle: u64) -> f64 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.Float") else {
        return 0.0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::Float(v) => f64::from(v),
        _ => 0.0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_double(ctx: *const bn_abi::bn_ctx, handle: u64) -> f64 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.Double") else {
        return 0.0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::Double(v) => v,
        _ => 0.0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_bool(ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.Bool") else {
        return 0;
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.payload {
        CValuePayload::Bool(v) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_args_new(ctx: *const bn_abi::bn_ctx) -> u64 {
    allocate_record(ctx, TYPE_ARGS, CValuePayload::Args(Vec::new()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_args_add(
    ctx: *const bn_abi::bn_ctx,
    args_handle: u64,
    item_handle: u64,
) {
    let Some(args_rec) = resolve_record(ctx, args_handle, c"BNFfi.Args") else {
        return;
    };
    let Some(item_rec) = resolve_any_record(ctx, item_handle) else {
        return;
    };
    args_add_record(&args_rec, item_rec);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_args_count(ctx: *const bn_abi::bn_ctx, args_handle: u64) -> i32 {
    let Some(args_rec) = resolve_record(ctx, args_handle, c"BNFfi.Args") else {
        return 0;
    };
    i32::try_from(args_count_record(&args_rec)).unwrap_or(i32::MAX)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_call(
    ctx: *const bn_abi::bn_ctx,
    library: *const c_char,
    symbol: *const c_char,
    args_handle: u64,
    result_handle: u64,
) -> i32 {
    let lib_str = match bn_rt::string::string_text(library) {
        Some(s) => s,
        None => {
            return failed(
                ctx,
                ERROR_INVALID_ARGUMENT,
                "Call",
                "invalid null or non-UTF8 library name",
                "",
            );
        }
    };
    let sym_str = match bn_rt::string::string_text(symbol) {
        Some(s) => s,
        None => {
            return failed(
                ctx,
                ERROR_INVALID_ARGUMENT,
                "Call",
                "invalid null or non-UTF8 symbol name",
                "",
            );
        }
    };
    let Some(args_rec) = resolve_record(ctx, args_handle, c"BNFfi.Args") else {
        return failed(
            ctx,
            ERROR_INVALID_ARGUMENT,
            "Call",
            "invalid args handle",
            "",
        );
    };
    let Some(result_rec) = resolve_any_record(ctx, result_handle) else {
        return failed(
            ctx,
            ERROR_INVALID_ARGUMENT,
            "Call",
            "invalid result handle",
            "",
        );
    };

    let paths = crate::search_paths();
    match call_c_function_with_args_record(&lib_str, &sym_str, &paths, &args_rec, &result_rec) {
        Ok(()) => 0,
        Err(err) => failed(
            ctx,
            err.code,
            "Call",
            &err.message,
            err.cause.as_deref().unwrap_or(""),
        ),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_handle_result_value(ctx: *const bn_abi::bn_ctx, handle: u64) -> u64 {
    let Some(res_rec) = resolve_record(ctx, handle, c"BNFfi.HandleResult") else {
        return 0;
    };
    let Some(child) = handle_result_child_record(&res_rec) else {
        return 0;
    };
    register_shared_record(ctx, c"BNFfi.Handle", child)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_handle_read_string(
    ctx: *const bn_abi::bn_ctx,
    handle: u64,
    out_ptr: *mut *mut c_char,
) -> i32 {
    if out_ptr.is_null() {
        return ERROR_INVALID_ARGUMENT;
    }
    // SAFETY: out_ptr verified non-null.
    unsafe { *out_ptr = std::ptr::null_mut() };

    let Some(rec) = resolve_record(ctx, handle, c"BNFfi.Handle")
        .or_else(|| resolve_record(ctx, handle, c"BNFfi.HandleResult"))
    else {
        return failed(
            ctx,
            ERROR_INVALID_ARGUMENT,
            "ReadString",
            "invalid handle record",
            "",
        );
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let ptr = match record_handle_ptr(&guard) {
        Ok(p) => p,
        Err(e) => {
            return failed(
                ctx,
                e.code,
                "ReadString",
                &e.message,
                e.cause.as_deref().unwrap_or(""),
            );
        }
    };
    drop(guard);

    match read_c_string(ptr) {
        Ok(s) => {
            let str_ptr = bn_rt::string::c_string_from_bytes(s.as_bytes());
            if str_ptr.is_null() {
                return failed(ctx, 1, "ReadString", "out of memory", "");
            }
            // SAFETY: out_ptr verified non-null.
            unsafe { *out_ptr = str_ptr };
            0
        }
        Err(e) => failed(
            ctx,
            e.code,
            "ReadString",
            &e.message,
            e.cause.as_deref().unwrap_or(""),
        ),
    }
}

fn resolve_handle_ptr(
    ctx: *const bn_abi::bn_ctx,
    handle_h: u64,
    operation: &str,
) -> Result<*mut c_void, i32> {
    let Some(rec) = resolve_record(ctx, handle_h, c"BNFfi.Handle")
        .or_else(|| resolve_record(ctx, handle_h, c"BNFfi.HandleResult"))
    else {
        return Err(failed(
            ctx,
            ERROR_INVALID_ARGUMENT,
            operation,
            "invalid handle record",
            "",
        ));
    };
    let guard = rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match record_handle_ptr(&guard) {
        Ok(p) => Ok(p as *mut c_void),
        Err(e) => Err(failed(
            ctx,
            e.code,
            operation,
            &e.message,
            e.cause.as_deref().unwrap_or(""),
        )),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_array_read_from(
    ctx: *const bn_abi::bn_ctx,
    array_handle: u64,
    handle_h: u64,
) -> i32 {
    let ptr = match resolve_handle_ptr(ctx, handle_h, "ReadFrom") {
        Ok(p) => p,
        Err(code) => return code,
    };
    let Some(array_rec) = resolve_any_record(ctx, array_handle) else {
        return failed(
            ctx,
            ERROR_INVALID_ARGUMENT,
            "ReadFrom",
            "invalid array handle",
            "",
        );
    };
    let guard = array_rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match array_read_from_record(&guard, ptr) {
        Ok(()) => 0,
        Err(e) => failed(
            ctx,
            e.code,
            "ReadFrom",
            &e.message,
            e.cause.as_deref().unwrap_or(""),
        ),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_array_write_to(
    ctx: *const bn_abi::bn_ctx,
    array_handle: u64,
    handle_h: u64,
) -> i32 {
    let ptr = match resolve_handle_ptr(ctx, handle_h, "WriteTo") {
        Ok(p) => p,
        Err(code) => return code,
    };
    let Some(array_rec) = resolve_any_record(ctx, array_handle) else {
        return failed(
            ctx,
            ERROR_INVALID_ARGUMENT,
            "WriteTo",
            "invalid array handle",
            "",
        );
    };
    let guard = array_rec
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match array_write_to_record(&guard, ptr) {
        Ok(()) => 0,
        Err(e) => failed(
            ctx,
            e.code,
            "WriteTo",
            &e.message,
            e.cause.as_deref().unwrap_or(""),
        ),
    }
}

/// The `BYTE` a constructor receives: the ABI passes it zero-extended in an
/// `i32`, so its low byte is the value.
fn low_byte(val: i32) -> u8 {
    val.to_le_bytes()[0]
}

/// The `UINT16` a constructor receives: the ABI passes it zero-extended in
/// an `i32`, so its two low bytes are the value.
fn low_u16(val: i32) -> u16 {
    let bytes = val.to_le_bytes();
    u16::from_le_bytes([bytes[0], bytes[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each unsigned constructor keeps its value through the ABI carrier: a
    /// BYTE or UINT16 zero-extended in an `i32`, a UINT32 or UINT64 as the
    /// bits of the signed carrier, read back by its getter.
    #[test]
    fn unsigned_values_round_trip_through_their_carriers() {
        let ctx = std::ptr::null();
        let byte = bn_rt_ffi_uint8_new(ctx, 255);
        assert_eq!(bn_rt_ffi_get_uint8(ctx, byte), 255);
        let word = bn_rt_ffi_uint16_new(ctx, 65_535);
        assert_eq!(bn_rt_ffi_get_uint16(ctx, word), 65_535);
        let carrier = 4_000_000_000_u32.cast_signed();
        let wide = bn_rt_ffi_uint32_new(ctx, carrier);
        assert_eq!(bn_rt_ffi_get_uint32(ctx, wide), carrier);
        let long_carrier = u64::MAX.cast_signed();
        let longest = bn_rt_ffi_uint64_new(ctx, long_carrier);
        assert_eq!(bn_rt_ffi_get_uint64(ctx, longest), long_carrier);
        for handle in [byte, word, wide, longest] {
            assert_eq!(bn_rt::arc_abi::bn_rt_arc_release(handle, 0, 0), 0);
        }
    }

    #[test]
    fn test_array_overflow_transitions_to_void() {
        let dummy_ptr = std::ptr::without_provenance_mut(0x1000);
        let payload = build_array_payload(
            std::ptr::null(),
            std::ptr::null_mut(),
            4,
            (-1isize).cast_unsigned(),
        );
        let rec = Record::new(TYPE_INT32_ARRAY, payload);
        assert!(matches!(rec.payload, CValuePayload::Void));
        assert!(array_read_from_record(&rec, dummy_ptr).is_err());
    }
}
