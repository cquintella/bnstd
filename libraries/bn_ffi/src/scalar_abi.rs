// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Constructors and `Value()` of the scalar classes (`bnffi.md`, section
//! 1.2), `C.String` and `C.Void`.
//!
//! The host passes each integer in a wider signed carrier, a `UINT64` as its
//! bits; a value outside the class's type is a broken host contract, never a
//! wrapped value.

use std::ffi::c_char;

use bn_core_ffi::ffi::{
    CValuePayload, TYPE_BOOL, TYPE_DOUBLE, TYPE_FLOAT, TYPE_INT, TYPE_INT8, TYPE_INT16, TYPE_INT32,
    TYPE_INT64, TYPE_LONG, TYPE_SIZE_T, TYPE_STRING, TYPE_UINT, TYPE_UINT8, TYPE_UINT16,
    TYPE_UINT32, TYPE_UINT64, TYPE_ULONG, TYPE_VOID,
};
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::host::{Outcome, export, read_host_string};

use crate::record::{
    BoolClass, DoubleClass, FloatClass, Int8Class, Int16Class, Int32Class, Int64Class, IntClass,
    LongClass, SizeTClass, StringClass, UInt8Class, UInt16Class, UInt32Class, UInt64Class,
    UIntClass, ULongClass, VoidClass, payload, publish_new,
};

/// The value a carrier holds, in the class's own type.
fn narrow<C, V: TryFrom<C>>(carrier: C) -> Outcome<V> {
    V::try_from(carrier).map_err(|_| BN_NULL_ARGUMENT)
}

/// One scalar class: `$new` stores the carrier, `$value` reads it back.
macro_rules! scalar_class {
    ($class:ident, $variant:ident, $code:ident, $new:ident, $value:ident,
     $carrier:ty, |$raw:ident| $store:expr, $out:ty, |$held:ident| $load:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $new(ctx: *const bn_ctx, $raw: $carrier, out: *mut u64) -> i32 {
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe {
                export(ctx, out, move |ctx| {
                    publish_new::<$class>(ctx, $code, CValuePayload::$variant($store))
                })
            }
        }

        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $value(ctx: *const bn_ctx, handle: u64, out: *mut $out) -> i32 {
            // SAFETY: as in the constructor.
            unsafe {
                export(ctx, out, move |ctx| match payload::<$class>(ctx, handle)? {
                    CValuePayload::$variant($held) => Ok($load),
                    _ => Err(BN_NULL_ARGUMENT),
                })
            }
        }
    };
}

/// An integer class whose values fit the signed carrier.
macro_rules! integer_class {
    ($class:ident, $variant:ident, $code:ident, $new:ident, $value:ident, $carrier:ty) => {
        scalar_class!(
            $class,
            $variant,
            $code,
            $new,
            $value,
            $carrier,
            |raw| narrow(raw)?,
            i64,
            |held| i64::from(held)
        );
    };
}

/// A 64-bit unsigned class, carried as its bits.
macro_rules! unsigned_wide_class {
    ($class:ident, $variant:ident, $code:ident, $new:ident, $value:ident) => {
        scalar_class!(
            $class,
            $variant,
            $code,
            $new,
            $value,
            i64,
            |raw| raw.cast_unsigned(),
            i64,
            |held| held.cast_signed()
        );
    };
}

integer_class!(
    Int8Class,
    Int8,
    TYPE_INT8,
    bn_ffi_int8_new,
    bn_ffi_int8_value,
    i64
);
integer_class!(
    UInt8Class,
    UInt8,
    TYPE_UINT8,
    bn_ffi_u_int8_new,
    bn_ffi_u_int8_value,
    i64
);
integer_class!(
    Int16Class,
    Int16,
    TYPE_INT16,
    bn_ffi_int16_new,
    bn_ffi_int16_value,
    i64
);
integer_class!(
    UInt16Class,
    UInt16,
    TYPE_UINT16,
    bn_ffi_u_int16_new,
    bn_ffi_u_int16_value,
    i64
);
integer_class!(
    Int32Class,
    Int32,
    TYPE_INT32,
    bn_ffi_int32_new,
    bn_ffi_int32_value,
    i32
);
integer_class!(
    UInt32Class,
    UInt32,
    TYPE_UINT32,
    bn_ffi_u_int32_new,
    bn_ffi_u_int32_value,
    i64
);
integer_class!(
    Int64Class,
    Int64,
    TYPE_INT64,
    bn_ffi_int64_new,
    bn_ffi_int64_value,
    i64
);
integer_class!(
    IntClass,
    Int,
    TYPE_INT,
    bn_ffi_int_new,
    bn_ffi_int_value,
    i32
);
integer_class!(
    UIntClass,
    UInt,
    TYPE_UINT,
    bn_ffi_u_int_new,
    bn_ffi_u_int_value,
    i64
);
integer_class!(
    LongClass,
    Long,
    TYPE_LONG,
    bn_ffi_long_new,
    bn_ffi_long_value,
    i64
);
unsigned_wide_class!(
    UInt64Class,
    UInt64,
    TYPE_UINT64,
    bn_ffi_u_int64_new,
    bn_ffi_u_int64_value
);
unsigned_wide_class!(
    ULongClass,
    ULong,
    TYPE_ULONG,
    bn_ffi_u_long_new,
    bn_ffi_u_long_value
);
unsigned_wide_class!(
    SizeTClass,
    SizeT,
    TYPE_SIZE_T,
    bn_ffi_size_t_new,
    bn_ffi_size_t_value
);
scalar_class!(
    FloatClass,
    Float,
    TYPE_FLOAT,
    bn_ffi_float32_new,
    bn_ffi_float32_value,
    f64,
    |raw| nearest_float32(raw),
    f64,
    |held| f64::from(held)
);
scalar_class!(
    DoubleClass,
    Double,
    TYPE_DOUBLE,
    bn_ffi_double_new,
    bn_ffi_double_value,
    f64,
    |raw| raw,
    f64,
    |held| held
);
scalar_class!(
    BoolClass,
    Bool,
    TYPE_BOOL,
    bn_ffi_bool_new,
    bn_ffi_bool_value,
    i32,
    |raw| raw != 0,
    i32,
    |held| i32::from(held)
);

/// The `FLOAT32` the host widened to a `double` carrier.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the carrier holds a FLOAT32, so rounding to FLOAT32 is exact"
)]
const fn nearest_float32(carrier: f64) -> f32 {
    carrier as f32
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_string_new(ctx: *const bn_ctx, text: *const c_char, out: *mut u64) -> i32 {
    let body = move |ctx: Option<&bn_ctx>| {
        let text = ctx
            .and_then(|ctx| read_host_string(ctx, text))
            .ok_or(BN_NULL_ARGUMENT)?;
        publish_new::<StringClass>(ctx, TYPE_STRING, CValuePayload::String(text.to_owned()))
    };
    // SAFETY: the host passes a readable context and an out-slot for this call.
    unsafe { export(ctx, out, body) }
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_ffi_void_new(ctx: *const bn_ctx, out: *mut u64) -> i32 {
    let body = |ctx: Option<&bn_ctx>| publish_new::<VoidClass>(ctx, TYPE_VOID, CValuePayload::Void);
    // SAFETY: the host passes a readable context and an out-slot for this call.
    unsafe { export(ctx, out, body) }
}
