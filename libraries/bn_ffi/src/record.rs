// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The host handle classes of `BNFfi`. Each class owns one [`SharedRecord`];
//! the class name is what tells a `C.Int32` handle from a `C.Double` one.

use bn_core_ffi::catalog::generated::ffi as txt;
use bn_core_ffi::ffi::{CValuePayload, ERROR_INVALID_ARGUMENT, FfiError, Record, SharedRecord};
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::arc::{ImmutableArcClass, publish_immutable_arc, with_immutable_arc};
use bn_provider_abi::define_immutable_arc_class;
use bn_provider_abi::host::{Outcome, record_error};

/// A `BNFfi` class: its handle holds one record of its own C type.
pub(crate) trait RecordClass: ImmutableArcClass {
    fn holding(record: SharedRecord) -> Self;
    fn record(&self) -> &SharedRecord;
}

/// Declares the handle classes and the list a `C.Value` argument, whose
/// class is known only at run time, is resolved against.
macro_rules! record_classes {
    ($($wrapper:ident, $name:expr, $destroy:ident;)*) => {
        $(
            define_immutable_arc_class!(pub $wrapper(SharedRecord), $name, $destroy);

            impl RecordClass for $wrapper {
                fn holding(record: SharedRecord) -> Self {
                    Self(record)
                }

                fn record(&self) -> &SharedRecord {
                    &self.0
                }
            }
        )*

        const RESOLVERS: &[fn(&bn_ctx, u64) -> Option<SharedRecord>] =
            &[$(resolve::<$wrapper>),*];
    };
}

record_classes! {
    Int8Class, bn_provider_abi::c_text!(txt::CLASS_INT8), bn_ffi_int8_destroy;
    UInt8Class, bn_provider_abi::c_text!(txt::CLASS_U_INT8), bn_ffi_u_int8_destroy;
    Int16Class, bn_provider_abi::c_text!(txt::CLASS_INT16), bn_ffi_int16_destroy;
    UInt16Class, bn_provider_abi::c_text!(txt::CLASS_U_INT16), bn_ffi_u_int16_destroy;
    Int32Class, bn_provider_abi::c_text!(txt::CLASS_INT32), bn_ffi_int32_destroy;
    UInt32Class, bn_provider_abi::c_text!(txt::CLASS_U_INT32), bn_ffi_u_int32_destroy;
    Int64Class, bn_provider_abi::c_text!(txt::CLASS_INT64), bn_ffi_int64_destroy;
    UInt64Class, bn_provider_abi::c_text!(txt::CLASS_U_INT64), bn_ffi_u_int64_destroy;
    IntClass, bn_provider_abi::c_text!(txt::CLASS_INT), bn_ffi_int_destroy;
    UIntClass, bn_provider_abi::c_text!(txt::CLASS_U_INT), bn_ffi_u_int_destroy;
    LongClass, bn_provider_abi::c_text!(txt::CLASS_LONG), bn_ffi_long_destroy;
    ULongClass, bn_provider_abi::c_text!(txt::CLASS_U_LONG), bn_ffi_u_long_destroy;
    SizeTClass, bn_provider_abi::c_text!(txt::CLASS_SIZE_T), bn_ffi_size_t_destroy;
    FloatClass, bn_provider_abi::c_text!(txt::CLASS_FLOAT), bn_ffi_float32_destroy;
    DoubleClass, bn_provider_abi::c_text!(txt::CLASS_DOUBLE), bn_ffi_double_destroy;
    BoolClass, bn_provider_abi::c_text!(txt::CLASS_BOOL), bn_ffi_bool_destroy;
    StringClass, bn_provider_abi::c_text!(txt::CLASS_STRING), bn_ffi_string_destroy;
    VoidClass, bn_provider_abi::c_text!(txt::CLASS_VOID), bn_ffi_void_destroy;
    HandleClass, bn_provider_abi::c_text!(txt::CLASS_HANDLE), bn_ffi_handle_destroy;
    HandleResultClass, bn_provider_abi::c_text!(txt::CLASS_HANDLE_RESULT), bn_ffi_handle_result_destroy;
    ByteArrayClass, bn_provider_abi::c_text!(txt::CLASS_BYTE_ARRAY), bn_ffi_byte_array_destroy;
    Int8ArrayClass, bn_provider_abi::c_text!(txt::CLASS_INT8_ARRAY), bn_ffi_int8_array_destroy;
    Int16ArrayClass, bn_provider_abi::c_text!(txt::CLASS_INT16_ARRAY), bn_ffi_int16_array_destroy;
    Int32ArrayClass, bn_provider_abi::c_text!(txt::CLASS_INT32_ARRAY), bn_ffi_int32_array_destroy;
    Int64ArrayClass, bn_provider_abi::c_text!(txt::CLASS_INT64_ARRAY), bn_ffi_int64_array_destroy;
    UInt16ArrayClass, bn_provider_abi::c_text!(txt::CLASS_U_INT16_ARRAY), bn_ffi_u_int16_array_destroy;
    UInt32ArrayClass, bn_provider_abi::c_text!(txt::CLASS_U_INT32_ARRAY), bn_ffi_u_int32_array_destroy;
    UInt64ArrayClass, bn_provider_abi::c_text!(txt::CLASS_U_INT64_ARRAY), bn_ffi_u_int64_array_destroy;
    FloatArrayClass, bn_provider_abi::c_text!(txt::CLASS_FLOAT_ARRAY), bn_ffi_float_array_destroy;
    DoubleArrayClass, bn_provider_abi::c_text!(txt::CLASS_DOUBLE_ARRAY), bn_ffi_double_array_destroy;
    ArgsClass, bn_provider_abi::c_text!(txt::CLASS_ARGS), bn_ffi_args_destroy;
}

/// The record of `handle` when it is a live handle of class `T`.
pub(crate) fn resolve<T: RecordClass>(ctx: &bn_ctx, handle: u64) -> Option<SharedRecord> {
    with_immutable_arc::<T, _, ()>(
        ctx,
        handle,
        || (),
        |held| Ok(SharedRecord::clone(held.record())),
    )
    .ok()
}

/// The record of a `C.Value` argument, whatever its class.
pub(crate) fn resolve_any(ctx: &bn_ctx, handle: u64) -> Option<SharedRecord> {
    RESOLVERS.iter().find_map(|resolver| resolver(ctx, handle))
}

/// Registers `record` as a new handle of class `T`; the record is dropped
/// when the host refuses it.
pub(crate) fn publish<T: RecordClass>(ctx: Option<&bn_ctx>, record: SharedRecord) -> Outcome<u64> {
    ctx.and_then(|ctx| publish_immutable_arc(ctx, T::holding(record)))
        .ok_or(BN_NULL_ARGUMENT)
}

/// A new handle of class `T` holding `payload` of C type `type_code`.
pub(crate) fn publish_new<T: RecordClass>(
    ctx: Option<&bn_ctx>,
    type_code: u32,
    payload: CValuePayload,
) -> Outcome<u64> {
    publish::<T>(ctx, Record::shared(type_code, payload))
}

/// A copy of the payload of `handle`, of class `T`.
pub(crate) fn payload<T: RecordClass>(ctx: Option<&bn_ctx>, handle: u64) -> Outcome<CValuePayload> {
    let record = ctx
        .and_then(|ctx| resolve::<T>(ctx, handle))
        .ok_or(BN_NULL_ARGUMENT)?;
    let held = record
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(held.payload.clone())
}

/// Reports `error` as the `Error` of `operation` and returns its code.
pub(crate) fn failed(ctx: &bn_ctx, operation: &str, error: &FfiError) -> i32 {
    record_error(
        Some(ctx),
        error.code,
        operation,
        &error.message,
        error.cause.as_deref().unwrap_or(""),
    )
}

/// The `Error` of an argument the host could not have passed.
pub(crate) fn invalid(ctx: &bn_ctx, operation: &str, message: &str) -> i32 {
    failed(
        ctx,
        operation,
        &FfiError::new(ERROR_INVALID_ARGUMENT, message),
    )
}
