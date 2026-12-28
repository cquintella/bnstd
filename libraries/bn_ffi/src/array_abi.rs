// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The array classes (`bnffi.md`, section 1.5). An array borrows its
//! `POINTER TO T[]` region past the constructor, so every later use of the
//! pointer asks the host whether the region is still alive.

use bn_core_ffi::catalog::generated::ffi as txt;
use bn_core_ffi::ffi::{
    CValuePayload, FfiError, Record, RegionLiveness, TYPE_BYTE_ARRAY, TYPE_DOUBLE_ARRAY,
    TYPE_FLOAT_ARRAY, TYPE_INT8_ARRAY, TYPE_INT16_ARRAY, TYPE_INT32_ARRAY, TYPE_INT64_ARRAY,
    TYPE_UINT16_ARRAY, TYPE_UINT32_ARRAY, TYPE_UINT64_ARRAY, array_read_from_record,
    array_write_to_record, record_handle_ptr,
};
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::host::{
    Outcome, borrowed_region_id, export, export_status, release_arc_handle, retain_arc_handle,
};
use bn_provider_abi::numeric::NumericElement;

use crate::record::{
    ByteArrayClass, DoubleArrayClass, FloatArrayClass, HandleClass, Int8ArrayClass,
    Int16ArrayClass, Int32ArrayClass, Int64ArrayClass, RecordClass, UInt16ArrayClass,
    UInt32ArrayClass, UInt64ArrayClass, failed, invalid, publish_new, resolve,
};

/// Bytes between a compiled region's ARC id and its first element.
const REGION_ID_BYTES: usize = 8;

/// Whether the region `id` still has a strong reference: only a live object
/// can be retained, and the reference is given back at once.
pub(crate) fn region_alive(ctx: &bn_ctx, id: u64) -> bool {
    let alive = retain_arc_handle(ctx, id);
    if alive {
        release_arc_handle(ctx, id);
    }
    alive
}

/// The ARC id stored before `data` by a compiled program.
#[allow(
    unsafe_code,
    reason = "C ABI: reads the ARC id bnc stores before a region's elements"
)]
fn compiled_region_id(ctx: &bn_ctx, data: *mut u8) -> Option<u64> {
    if data.is_null() || !ctx.host_context.is_null() {
        return None;
    }
    // SAFETY: every region a compiled program allocates holds its 64-bit ARC
    // id in the eight bytes before `data`, inside the same allocation.
    let slot = unsafe { data.byte_sub(REGION_ID_BYTES) };
    // SAFETY: `slot` covers eight readable bytes; the read needs no alignment.
    Some(unsafe { slot.cast::<u64>().read_unaligned() })
}

/// The borrowed region `(data, length, element)`, or a broken-contract
/// status when the host passes another element type than the class declares.
fn region_payload(
    ctx: &bn_ctx,
    data: *mut u8,
    length: i32,
    element: i32,
    expected: NumericElement,
) -> Outcome<CValuePayload> {
    if NumericElement::from_code(element) != Some(expected) {
        return Err(BN_NULL_ARGUMENT);
    }
    let count = usize::try_from(length).map_err(|_| BN_NULL_ARGUMENT)?;
    if count > 0 && data.is_null() {
        return Err(BN_NULL_ARGUMENT);
    }
    let region_arc_id = if ctx.host_context.is_null() {
        compiled_region_id(ctx, data).ok_or(BN_NULL_ARGUMENT)?
    } else {
        // Each array constructor has a single binding parameter, the region.
        borrowed_region_id(ctx, 0).ok_or(BN_NULL_ARGUMENT)?
    };
    if !region_alive(ctx, region_arc_id) {
        return Err(BN_NULL_ARGUMENT);
    }
    Ok(CValuePayload::Array {
        data,
        element_size: expected.byte_width(),
        count,
        region_arc_id: Some(region_arc_id),
    })
}

type Copy = fn(&Record, *mut std::ffi::c_void, RegionLiveness<'_>) -> Result<(), FfiError>;

/// `ReadFrom` and `WriteTo`: runs `copy` between the array and the C memory
/// `handle` points at.
fn copy_region<T: RecordClass>(
    ctx: Option<&bn_ctx>,
    array: u64,
    handle: u64,
    operation: &str,
    copy: Copy,
) -> Outcome<()> {
    let ctx = ctx.ok_or(BN_NULL_ARGUMENT)?;
    let pointer = resolve::<HandleClass>(ctx, handle)
        .ok_or_else(|| invalid(ctx, operation, txt::MSG_INVALID_HANDLE_RECORD))?;
    let array = resolve::<T>(ctx, array)
        .ok_or_else(|| invalid(ctx, operation, txt::MSG_INVALID_ARRAY_HANDLE))?;
    let address = {
        let held = pointer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        record_handle_ptr(&held).map_err(|error| failed(ctx, operation, &error))?
    };
    let region = array
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    copy(
        &region,
        std::ptr::with_exposed_provenance_mut(address),
        &|id| region_alive(ctx, id),
    )
    .map_err(|error| failed(ctx, operation, &error))
}

/// One array class: its constructor, `ReadFrom` and `WriteTo`.
macro_rules! array_class {
    ($class:ident, $code:ident, $element:ident, $new:ident, $read:ident, $write:ident) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $new(
            ctx: *const bn_ctx,
            data: *mut u8,
            length: i32,
            element: i32,
            out: *mut u64,
        ) -> i32 {
            let body = move |ctx: Option<&bn_ctx>| {
                let host = ctx.ok_or(BN_NULL_ARGUMENT)?;
                let region = region_payload(host, data, length, element, NumericElement::$element)?;
                publish_new::<$class>(ctx, $code, region)
            };
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { export(ctx, out, body) }
        }

        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $read(ctx: *const bn_ctx, array: u64, handle: u64) -> i32 {
            let body = move |ctx: Option<&bn_ctx>| {
                copy_region::<$class>(ctx, array, handle, "ReadFrom", array_read_from_record)
            };
            // SAFETY: the host passes a readable context for this call.
            unsafe { export_status(ctx, body) }
        }

        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $write(ctx: *const bn_ctx, array: u64, handle: u64) -> i32 {
            let body = move |ctx: Option<&bn_ctx>| {
                copy_region::<$class>(ctx, array, handle, "WriteTo", array_write_to_record)
            };
            // SAFETY: the host passes a readable context for this call.
            unsafe { export_status(ctx, body) }
        }
    };
}

array_class!(
    ByteArrayClass,
    TYPE_BYTE_ARRAY,
    Byte,
    bn_ffi_byte_array_new,
    bn_ffi_byte_array_read_from,
    bn_ffi_byte_array_write_to
);
array_class!(
    Int8ArrayClass,
    TYPE_INT8_ARRAY,
    Int8,
    bn_ffi_int8_array_new,
    bn_ffi_int8_array_read_from,
    bn_ffi_int8_array_write_to
);
array_class!(
    Int16ArrayClass,
    TYPE_INT16_ARRAY,
    Int16,
    bn_ffi_int16_array_new,
    bn_ffi_int16_array_read_from,
    bn_ffi_int16_array_write_to
);
array_class!(
    Int32ArrayClass,
    TYPE_INT32_ARRAY,
    Int32,
    bn_ffi_int32_array_new,
    bn_ffi_int32_array_read_from,
    bn_ffi_int32_array_write_to
);
array_class!(
    Int64ArrayClass,
    TYPE_INT64_ARRAY,
    Int64,
    bn_ffi_int64_array_new,
    bn_ffi_int64_array_read_from,
    bn_ffi_int64_array_write_to
);
array_class!(
    UInt16ArrayClass,
    TYPE_UINT16_ARRAY,
    UInt16,
    bn_ffi_u_int16_array_new,
    bn_ffi_u_int16_array_read_from,
    bn_ffi_u_int16_array_write_to
);
array_class!(
    UInt32ArrayClass,
    TYPE_UINT32_ARRAY,
    UInt32,
    bn_ffi_u_int32_array_new,
    bn_ffi_u_int32_array_read_from,
    bn_ffi_u_int32_array_write_to
);
array_class!(
    UInt64ArrayClass,
    TYPE_UINT64_ARRAY,
    UInt64,
    bn_ffi_u_int64_array_new,
    bn_ffi_u_int64_array_read_from,
    bn_ffi_u_int64_array_write_to
);
array_class!(
    FloatArrayClass,
    TYPE_FLOAT_ARRAY,
    Float32,
    bn_ffi_float_array_new,
    bn_ffi_float_array_read_from,
    bn_ffi_float_array_write_to
);
array_class!(
    DoubleArrayClass,
    TYPE_DOUBLE_ARRAY,
    Float64,
    bn_ffi_double_array_new,
    bn_ffi_double_array_read_from,
    bn_ffi_double_array_write_to
);
