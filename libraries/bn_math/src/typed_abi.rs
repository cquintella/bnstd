// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Typed polymorphic exports for `BNMath` (`ABS`, `SIGN`, `MIN`, `MAX`, and
//! one-vector `MIN`/`MAX`) under `binding 2`, ABI 0.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, BN_STOP, bn_ctx};
use bn_provider_abi::host::{
    DIAG_INDEX_OUT_OF_BOUNDS, DIAG_NUMERIC_OVERFLOW, clear_report, guarded, record_stop,
    with_validated_ctx, write_out_slot,
};
use bn_provider_abi::numeric::{NumericElement, NumericValues, read_numeric_elements_of};

fn float_extreme(values: &[f64], pick: fn(f64, f64) -> f64) -> Option<f64> {
    values.iter().copied().reduce(pick)
}

/// Scalar and vector exports for integer types that cross the ABI as `i64`
/// (`BYTE`, `INT8`, `INT16`, `INT64`, `UINT16`, `UINT32`, `UINT64`).
macro_rules! i64_integer_members {
    (
        $ty:ty, $code:ident, signed: $signed:tt,
        $abs:ident, $sign:ident, $min:ident, $max:ident, $vmin:ident, $vmax:ident
    ) => {
        i64_integer_members!(@abs $signed, $ty, $abs);

        #[allow(
            unsafe_code,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "C ABI exported symbol; host passes values of the declared integer type"
        )]
        #[unsafe(no_mangle)]
        pub extern "C" fn $sign(_ctx: *const bn_ctx, value: i64) -> i64 {
            guarded(0, || {
                let value = value as $ty;
                let sign: $ty = i64_integer_members!(@sign $signed, value);
                sign as i64
            })
        }

        #[allow(
            unsafe_code,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "C ABI exported symbol; host passes values of the declared integer type"
        )]
        #[unsafe(no_mangle)]
        pub extern "C" fn $min(_ctx: *const bn_ctx, left: i64, right: i64) -> i64 {
            guarded(0, || (left as $ty).min(right as $ty) as i64)
        }

        #[allow(
            unsafe_code,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "C ABI exported symbol; host passes values of the declared integer type"
        )]
        #[unsafe(no_mangle)]
        pub extern "C" fn $max(_ctx: *const bn_ctx, left: i64, right: i64) -> i64 {
            guarded(0, || (left as $ty).max(right as $ty) as i64)
        }

        i64_integer_members!(@vector $ty, $code, $vmin, min);
        i64_integer_members!(@vector $ty, $code, $vmax, max);
    };
    (@sign true, $value:ident) => { $value.signum() };
    (@sign false, $value:ident) => { if $value == 0 { 0 } else { 1 } };
    (@abs true, $ty:ty, $abs:ident) => {
        #[allow(
            unsafe_code,
            clippy::cast_possible_truncation,
            reason = "C ABI exported symbol; host passes a value of the declared signed integer type"
        )]
        #[unsafe(no_mangle)]
        pub extern "C" fn $abs(ctx: *const bn_ctx, value: i64, out: *mut i64) -> i32 {
            guarded(BN_STOP, || {
                let body = |ctx_ref: Option<&bn_ctx>| {
                    clear_report(ctx_ref);
                    match (value as $ty).checked_abs() {
                        // SAFETY: `write_out_slot` validates non-null and alignment before writing.
                        Some(magnitude) => unsafe { write_out_slot(out, i64::from(magnitude)) },
                        None => record_stop(ctx_ref, DIAG_NUMERIC_OVERFLOW),
                    }
                };
                // SAFETY: host guarantees `ctx` memory for this call.
                unsafe { with_validated_ctx(ctx, body) }
            })
        }
    };
    (@abs false, $ty:ty, $abs:ident) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $abs(_ctx: *const bn_ctx, value: i64) -> i64 {
            value
        }
    };
    (@vector $ty:ty, $code:ident, $export:ident, $pick:ident) => {
        #[allow(
            unsafe_code,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "C ABI exported symbol; returns element of declared integer type in i64 slot"
        )]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const bn_ctx,
            ptr: *const u8,
            len: i32,
            element: i32,
            out: *mut i64,
        ) -> i32 {
            guarded(BN_STOP, || {
                let body = |ctx_ref: Option<&bn_ctx>| {
                    clear_report(ctx_ref);
                    // SAFETY: host guarantees readable vector slice for this call.
                    let Some(NumericValues::Integers(values)) = (unsafe {
                        read_numeric_elements_of(ptr, len, element, NumericElement::$code)
                    }) else {
                        return BN_NULL_ARGUMENT;
                    };
                    match values.into_iter().$pick() {
                        // SAFETY: `write_out_slot` validates non-null and alignment before writing.
                        Some(value) => unsafe { write_out_slot(out, value as $ty as i64) },
                        None => record_stop(ctx_ref, DIAG_INDEX_OUT_OF_BOUNDS),
                    }
                };
                // SAFETY: host guarantees `ctx` memory for this call.
                unsafe { with_validated_ctx(ctx, body) }
            })
        }
    };
}

i64_integer_members!(u8, Byte, signed: false,
    bn_math_abs_byte, bn_math_sign_byte, bn_math_min_byte, bn_math_max_byte,
    bn_math_min_byte_vector, bn_math_max_byte_vector);
i64_integer_members!(i8, Int8, signed: true,
    bn_math_abs_int8, bn_math_sign_int8, bn_math_min_int8, bn_math_max_int8,
    bn_math_min_int8_vector, bn_math_max_int8_vector);
i64_integer_members!(i16, Int16, signed: true,
    bn_math_abs_int16, bn_math_sign_int16, bn_math_min_int16, bn_math_max_int16,
    bn_math_min_int16_vector, bn_math_max_int16_vector);
i64_integer_members!(i64, Int64, signed: true,
    bn_math_abs_int64, bn_math_sign_int64, bn_math_min_int64, bn_math_max_int64,
    bn_math_min_int64_vector, bn_math_max_int64_vector);
i64_integer_members!(u16, UInt16, signed: false,
    bn_math_abs_uint16, bn_math_sign_uint16, bn_math_min_uint16, bn_math_max_uint16,
    bn_math_min_uint16_vector, bn_math_max_uint16_vector);
i64_integer_members!(u32, UInt32, signed: false,
    bn_math_abs_uint32, bn_math_sign_uint32, bn_math_min_uint32, bn_math_max_uint32,
    bn_math_min_uint32_vector, bn_math_max_uint32_vector);
i64_integer_members!(u64, UInt64, signed: false,
    bn_math_abs_uint64, bn_math_sign_uint64, bn_math_min_uint64, bn_math_max_uint64,
    bn_math_min_uint64_vector, bn_math_max_uint64_vector);

// `INT32` parameters cross as `i32` under `binding 2`; infallible scalar
// returns cross as `i32`, while `ValueOrStop` results cross in `out: *mut i64`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_abs_int32(ctx: *const bn_ctx, value: i32, out: *mut i64) -> i32 {
    guarded(BN_STOP, || {
        let body = |ctx_ref: Option<&bn_ctx>| {
            clear_report(ctx_ref);
            match value.checked_abs() {
                // SAFETY: `write_out_slot` validates non-null and alignment before writing.
                Some(magnitude) => unsafe { write_out_slot(out, i64::from(magnitude)) },
                None => record_stop(ctx_ref, DIAG_NUMERIC_OVERFLOW),
            }
        };
        // SAFETY: host guarantees `ctx` memory for this call.
        unsafe { with_validated_ctx(ctx, body) }
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_sign_int32(_ctx: *const bn_ctx, value: i32) -> i32 {
    guarded(0, || value.signum())
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_min_int32(_ctx: *const bn_ctx, left: i32, right: i32) -> i32 {
    guarded(0, || left.min(right))
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_max_int32(_ctx: *const bn_ctx, left: i32, right: i32) -> i32 {
    guarded(0, || left.max(right))
}

i64_integer_members!(@vector i32, Int32, bn_math_min_int32_vector, min);
i64_integer_members!(@vector i32, Int32, bn_math_max_int32_vector, max);

macro_rules! float_members {
    ($code:ident, $abs:ident, $sign:ident, $min:ident, $max:ident, $vmin:ident, $vmax:ident) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $abs(_ctx: *const bn_ctx, value: f64) -> f64 {
            guarded(f64::NAN, || value.abs())
        }

        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $sign(_ctx: *const bn_ctx, value: f64) -> f64 {
            guarded(f64::NAN, || bn_core_math::fsign(value))
        }

        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $min(_ctx: *const bn_ctx, left: f64, right: f64) -> f64 {
            guarded(f64::NAN, || bn_core_math::fmin(left, right))
        }

        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $max(_ctx: *const bn_ctx, left: f64, right: f64) -> f64 {
            guarded(f64::NAN, || bn_core_math::fmax(left, right))
        }

        float_members!(@vector $code, $vmin, fmin);
        float_members!(@vector $code, $vmax, fmax);
    };
    (@vector $code:ident, $export:ident, $pick:ident) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const bn_ctx,
            ptr: *const u8,
            len: i32,
            element: i32,
            out: *mut f64,
        ) -> i32 {
            guarded(BN_STOP, || {
                let body = |ctx_ref: Option<&bn_ctx>| {
                    clear_report(ctx_ref);
                    // SAFETY: host guarantees readable vector slice for this call.
                    let Some(elements) = (unsafe {
                        read_numeric_elements_of(ptr, len, element, NumericElement::$code)
                    }) else {
                        return BN_NULL_ARGUMENT;
                    };
                    let values = elements.into_floats();
                    match float_extreme(&values, bn_core_math::$pick) {
                        // SAFETY: `write_out_slot` validates non-null and alignment before writing.
                        Some(value) => unsafe { write_out_slot(out, value) },
                        None => record_stop(ctx_ref, DIAG_INDEX_OUT_OF_BOUNDS),
                    }
                };
                // SAFETY: host guarantees `ctx` memory for this call.
                unsafe { with_validated_ctx(ctx, body) }
            })
        }
    };
}

float_members!(
    Float32,
    bn_math_abs_float32,
    bn_math_sign_float32,
    bn_math_min_float32,
    bn_math_max_float32,
    bn_math_min_float32_vector,
    bn_math_max_float32_vector
);
float_members!(
    Float64,
    bn_math_abs_float64,
    bn_math_sign_float64,
    bn_math_min_float64,
    bn_math_max_float64,
    bn_math_min_float64_vector,
    bn_math_max_float64_vector
);
