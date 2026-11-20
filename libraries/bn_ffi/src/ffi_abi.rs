// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI exports for `BNFfi` standard module native calls.

#![allow(unsafe_code)]
#![allow(clippy::missing_safety_doc)]
#![allow(clippy::match_same_arms)]
#![allow(clippy::manual_let_else)]
#![allow(clippy::cast_possible_truncation)]

use std::ffi::{c_char, c_void};

use bn_core_ffi::ffi::{
    CValuePayload, ERROR_INVALID_ARGUMENT, TYPE_ARGS, allocate_record, args_add, args_count,
    array_read_from, array_write_to, call_c_function_with_args, get_handle_ptr, get_record,
    handle_result_child_handle, read_c_string, release_record, update_record_payload,
};

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_new_record(type_code: u32) -> u64 {
    let payload = match type_code {
        bn_core_ffi::ffi::TYPE_INT8 => CValuePayload::Int8(0),
        bn_core_ffi::ffi::TYPE_UINT8 => CValuePayload::UInt8(0),
        bn_core_ffi::ffi::TYPE_INT16 => CValuePayload::Int16(0),
        bn_core_ffi::ffi::TYPE_UINT16 => CValuePayload::UInt16(0),
        bn_core_ffi::ffi::TYPE_INT32 | bn_core_ffi::ffi::TYPE_INT => CValuePayload::Int32(0),
        bn_core_ffi::ffi::TYPE_UINT32 | bn_core_ffi::ffi::TYPE_UINT => CValuePayload::UInt32(0),
        bn_core_ffi::ffi::TYPE_INT64 => CValuePayload::Int64(0),
        bn_core_ffi::ffi::TYPE_UINT64 => CValuePayload::UInt64(0),
        bn_core_ffi::ffi::TYPE_LONG => CValuePayload::Long(0),
        bn_core_ffi::ffi::TYPE_ULONG => CValuePayload::ULong(0),
        bn_core_ffi::ffi::TYPE_SIZE_T => CValuePayload::SizeT(0),
        bn_core_ffi::ffi::TYPE_FLOAT => CValuePayload::Float(0.0),
        bn_core_ffi::ffi::TYPE_DOUBLE => CValuePayload::Double(0.0),
        bn_core_ffi::ffi::TYPE_BOOL => CValuePayload::Bool(false),
        bn_core_ffi::ffi::TYPE_STRING => CValuePayload::String(String::new()),
        bn_core_ffi::ffi::TYPE_VOID => CValuePayload::Void,
        bn_core_ffi::ffi::TYPE_HANDLE => CValuePayload::Handle(std::ptr::null_mut()),
        bn_core_ffi::ffi::TYPE_HANDLE_RESULT => CValuePayload::HandleResult(None),
        TYPE_ARGS => CValuePayload::Args(Vec::new()),
        _ => CValuePayload::Void,
    };
    allocate_record(type_code, payload)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_retain(handle: u64) {
    bn_core_ffi::ffi::retain_record(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_release(handle: u64) {
    release_record(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int8_new(val: i32) -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_INT8, CValuePayload::Int8(val as i8))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint8_new(val: i32) -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_UINT8,
        CValuePayload::UInt8(val as u8),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int16_new(val: i32) -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_INT16,
        CValuePayload::Int16(val as i16),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint16_new(val: i32) -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_UINT16,
        CValuePayload::UInt16(val as u16),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int32_new(val: i32) -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_INT32, CValuePayload::Int32(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint32_new(val: i32) -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_UINT32,
        CValuePayload::UInt32(val as u32),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int64_new(val: i64) -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_INT64, CValuePayload::Int64(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint64_new(val: i64) -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_UINT64,
        CValuePayload::UInt64(val as u64),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int_new(val: i32) -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_INT, CValuePayload::Int(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint_new(val: i32) -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_UINT, CValuePayload::UInt(val as u32))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_long_new(val: i64) -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_LONG, CValuePayload::Long(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_ulong_new(val: i64) -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_ULONG,
        CValuePayload::ULong(val as u64),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_sizet_new(val: i64) -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_SIZE_T,
        CValuePayload::SizeT(val as u64),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_float_new(val: f64) -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_FLOAT,
        CValuePayload::Float(val as f32),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_double_new(val: f64) -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_DOUBLE, CValuePayload::Double(val))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_bool_new(val: i32) -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_BOOL, CValuePayload::Bool(val != 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_string_new(text: *const c_char) -> u64 {
    let s = bn_rt::string::string_text(text).unwrap_or_default();
    allocate_record(bn_core_ffi::ffi::TYPE_STRING, CValuePayload::String(s))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_void_new() -> u64 {
    allocate_record(bn_core_ffi::ffi::TYPE_VOID, CValuePayload::Void)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_handle_result_new() -> u64 {
    allocate_record(
        bn_core_ffi::ffi::TYPE_HANDLE_RESULT,
        CValuePayload::HandleResult(None),
    )
}

fn new_array_record(type_code: u32, data_ptr: *mut u8, element_size: usize, count: i32) -> u64 {
    let handle = allocate_record(type_code, CValuePayload::Void);
    bn_rt_ffi_set_array(handle, data_ptr, element_size, count.max(0) as usize);
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_byte_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_BYTE_ARRAY, data_ptr, 1, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int8_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_INT8_ARRAY, data_ptr, 1, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int16_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_INT16_ARRAY, data_ptr, 2, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int32_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_INT32_ARRAY, data_ptr, 4, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_int64_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_INT64_ARRAY, data_ptr, 8, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint16_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_UINT16_ARRAY, data_ptr, 2, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint32_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_UINT32_ARRAY, data_ptr, 4, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_uint64_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_UINT64_ARRAY, data_ptr, 8, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_float_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_FLOAT_ARRAY, data_ptr, 4, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_double_array_new(data_ptr: *mut u8, count: i32, _elem: i32) -> u64 {
    new_array_record(bn_core_ffi::ffi::TYPE_DOUBLE_ARRAY, data_ptr, 8, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_int8(handle: u64, val: i8) {
    update_record_payload(handle, CValuePayload::Int8(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_uint8(handle: u64, val: u8) {
    update_record_payload(handle, CValuePayload::UInt8(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_int16(handle: u64, val: i16) {
    update_record_payload(handle, CValuePayload::Int16(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_uint16(handle: u64, val: u16) {
    update_record_payload(handle, CValuePayload::UInt16(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_int32(handle: u64, val: i32) {
    update_record_payload(handle, CValuePayload::Int32(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_uint32(handle: u64, val: u32) {
    update_record_payload(handle, CValuePayload::UInt32(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_int64(handle: u64, val: i64) {
    update_record_payload(handle, CValuePayload::Int64(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_uint64(handle: u64, val: u64) {
    update_record_payload(handle, CValuePayload::UInt64(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_float(handle: u64, val: f32) {
    update_record_payload(handle, CValuePayload::Float(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_double(handle: u64, val: f64) {
    update_record_payload(handle, CValuePayload::Double(val));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_bool(handle: u64, val: i32) {
    update_record_payload(handle, CValuePayload::Bool(val != 0));
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_string(handle: u64, text: *const c_char) {
    if let Some(text_str) = bn_rt::string::string_text(text) {
        update_record_payload(handle, CValuePayload::String(text_str));
    } else {
        update_record_payload(handle, CValuePayload::Void);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_set_array(
    handle: u64,
    data_ptr: *mut u8,
    element_size: usize,
    count: usize,
) {
    if element_size.checked_mul(count).is_none() || count > isize::MAX as usize {
        update_record_payload(handle, CValuePayload::Void);
        return;
    }
    let region_arc_id = if data_ptr.is_null() {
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
    update_record_payload(
        handle,
        CValuePayload::Array {
            data: data_ptr,
            element_size,
            count,
            region_arc_id,
        },
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_int8(handle: u64) -> i32 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::Int8(v)) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_uint8(handle: u64) -> i32 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::UInt8(v)) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_int16(handle: u64) -> i32 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::Int16(v)) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_uint16(handle: u64) -> i32 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::UInt16(v)) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_int32(handle: u64) -> i32 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::Int32(v) | CValuePayload::Int(v)) => v,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_uint32(handle: u64) -> i32 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::UInt32(v) | CValuePayload::UInt(v)) => v as i32,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_int64(handle: u64) -> i64 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::Int64(v) | CValuePayload::Long(v)) => v,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_uint64(handle: u64) -> i64 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::UInt64(v) | CValuePayload::ULong(v) | CValuePayload::SizeT(v)) => {
            v as i64
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_float(handle: u64) -> f64 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::Float(v)) => f64::from(v),
        _ => 0.0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_double(handle: u64) -> f64 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::Double(v)) => v,
        _ => 0.0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_get_bool(handle: u64) -> i32 {
    match get_record(handle).map(|r| r.payload) {
        Some(CValuePayload::Bool(v)) => i32::from(v),
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_args_new() -> u64 {
    allocate_record(TYPE_ARGS, CValuePayload::Args(Vec::new()))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_args_add(args_handle: u64, item_handle: u64) {
    args_add(args_handle, item_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_args_count(args_handle: u64) -> i32 {
    i32::try_from(args_count(args_handle)).unwrap_or(i32::MAX)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_call(
    library: *const c_char,
    symbol: *const c_char,
    args_handle: u64,
    result_handle: u64,
) -> i32 {
    let lib_str = match bn_rt::string::string_text(library) {
        Some(s) => s,
        None => {
            bn_rt::set_error_report(
                ERROR_INVALID_ARGUMENT,
                "Call",
                "invalid null or non-UTF8 library name",
                "",
            );
            return ERROR_INVALID_ARGUMENT;
        }
    };
    let sym_str = match bn_rt::string::string_text(symbol) {
        Some(s) => s,
        None => {
            bn_rt::set_error_report(
                ERROR_INVALID_ARGUMENT,
                "Call",
                "invalid null or non-UTF8 symbol name",
                "",
            );
            return ERROR_INVALID_ARGUMENT;
        }
    };

    match call_c_function_with_args(&lib_str, &sym_str, &[], args_handle, result_handle) {
        Ok(()) => 0,
        Err(err) => {
            bn_rt::set_error_report(
                err.code,
                "Call",
                &err.message,
                err.cause.as_deref().unwrap_or(""),
            );
            err.code
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_handle_result_value(handle: u64) -> u64 {
    handle_result_child_handle(handle).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_handle_read_string(handle: u64, out_ptr: *mut *mut c_char) -> i32 {
    if out_ptr.is_null() {
        return ERROR_INVALID_ARGUMENT;
    }
    // SAFETY: out_ptr verified non-null.
    unsafe { *out_ptr = std::ptr::null_mut() };

    let ptr = match get_handle_ptr(handle) {
        Ok(p) => p,
        Err(e) => {
            bn_rt::set_error_report(
                e.code,
                "ReadString",
                &e.message,
                e.cause.as_deref().unwrap_or(""),
            );
            return e.code;
        }
    };

    match read_c_string(ptr) {
        Ok(s) => {
            let str_ptr = bn_rt::string::c_string_from_bytes(s.as_bytes());
            if str_ptr.is_null() {
                bn_rt::set_error_report(1, "ReadString", "out of memory", "");
                return 1;
            }
            // SAFETY: out_ptr verified non-null.
            unsafe { *out_ptr = str_ptr };
            0
        }
        Err(e) => {
            bn_rt::set_error_report(
                e.code,
                "ReadString",
                &e.message,
                e.cause.as_deref().unwrap_or(""),
            );
            e.code
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_array_read_from(array_handle: u64, handle_h: u64) -> i32 {
    let ptr = match get_handle_ptr(handle_h) {
        Ok(p) => p as *mut c_void,
        Err(e) => {
            bn_rt::set_error_report(
                e.code,
                "ReadFrom",
                &e.message,
                e.cause.as_deref().unwrap_or(""),
            );
            return e.code;
        }
    };

    match array_read_from(array_handle, ptr) {
        Ok(()) => 0,
        Err(e) => {
            bn_rt::set_error_report(
                e.code,
                "ReadFrom",
                &e.message,
                e.cause.as_deref().unwrap_or(""),
            );
            e.code
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_ffi_array_write_to(array_handle: u64, handle_h: u64) -> i32 {
    let ptr = match get_handle_ptr(handle_h) {
        Ok(p) => p as *mut c_void,
        Err(e) => {
            bn_rt::set_error_report(
                e.code,
                "WriteTo",
                &e.message,
                e.cause.as_deref().unwrap_or(""),
            );
            return e.code;
        }
    };

    match array_write_to(array_handle, ptr) {
        Ok(()) => 0,
        Err(e) => {
            bn_rt::set_error_report(
                e.code,
                "WriteTo",
                &e.message,
                e.cause.as_deref().unwrap_or(""),
            );
            e.code
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_set_array_overflow_transitions_to_void() {
        let dummy_ptr = std::ptr::without_provenance_mut(0x1000);
        let h = allocate_record(bn_core_ffi::ffi::TYPE_INT32_ARRAY, CValuePayload::Void);
        bn_rt_ffi_set_array(h, std::ptr::null_mut(), 4, (-1isize).cast_unsigned());
        assert!(matches!(
            get_record(h).expect("record").payload,
            CValuePayload::Void
        ));
        assert!(array_read_from(h, dummy_ptr).is_err());
        release_record(h);
    }
}
