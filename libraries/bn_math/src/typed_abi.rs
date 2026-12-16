// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Typed polymorphic exports for `BNMath` (`ABS`, `SIGN`, `MIN`, `MAX`, and
//! one-vector `MIN`/`MAX`) under `binding 2`, ABI 0. Every export returns a
//! status and its value through `out`; an integer crosses in an `i64` slot.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::host::{
    DIAG_INDEX_OUT_OF_BOUNDS, DIAG_NUMERIC_OVERFLOW, Outcome, record_stop,
};
use bn_provider_abi::numeric::{NumericElement, Typed};

use crate::vector::read_of;

/// The least or greatest element of a declared-type vector read in place;
/// an empty vector stops with `INDEX_OUT_OF_BOUNDS` (bnmath.md).
#[allow(unsafe_code, reason = "C ABI: reads the host vector for one call")]
fn extreme<T>(
    ctx: Option<&bn_ctx>,
    (ptr, len, element): (*const u8, i32, i32),
    expected: NumericElement,
    pick: impl FnOnce(Typed<'_>) -> Option<Option<T>>,
) -> Outcome<T> {
    let choose = |typed: Typed<'_>| match pick(typed) {
        Some(Some(value)) => Ok(value),
        Some(None) => Err(record_stop(ctx, DIAG_INDEX_OUT_OF_BOUNDS)),
        // `read_of` passes only the declared element type.
        None => Err(BN_NULL_ARGUMENT),
    };
    // SAFETY: the host passes a readable vector for this call.
    unsafe { read_of(ptr, len, element, expected, choose) }
}

/// Scalar and vector exports for an integer type that crosses as `i64`.
macro_rules! integer_members {
    (
        $ty:ty, $variant:ident, signed: $signed:tt,
        $abs:ident, $sign:ident, $min:ident, $max:ident, $vmin:ident, $vmax:ident
    ) => {
        integer_members!(@abs $signed, $ty, $abs);
        integer_members!(@scalars $ty, $sign, $min, $max, $signed);
        integer_members!(@vector $ty, $variant, $vmin, min);
        integer_members!(@vector $ty, $variant, $vmax, max);
    };
    (@scalars $ty:ty, $sign:ident, $min:ident, $max:ident, $signed:tt) => {
        status_export!($sign(value: i64) -> i64, |ctx| {
            let value = narrow!($ty, value);
            Ok(widen!(integer_members!(@sign $signed, value)))
        });
        status_export!($min(left: i64, right: i64) -> i64, |ctx| {
            Ok(widen!(narrow!($ty, left).min(narrow!($ty, right))))
        });
        status_export!($max(left: i64, right: i64) -> i64, |ctx| {
            Ok(widen!(narrow!($ty, left).max(narrow!($ty, right))))
        });
    };
    (@sign true, $value:ident) => { $value.signum() };
    (@sign false, $value:ident) => { if $value == 0 { 0 } else { 1 } };
    (@abs true, $ty:ty, $abs:ident) => {
        status_export!($abs(value: i64) -> i64, |ctx| narrow!($ty, value)
            .checked_abs()
            .map(|magnitude| widen!(magnitude))
            .ok_or_else(|| record_stop(ctx, DIAG_NUMERIC_OVERFLOW)));
    };
    (@abs false, $ty:ty, $abs:ident) => {
        status_export!($abs(value: i64) -> i64, |ctx| Ok(widen!(narrow!($ty, value))));
    };
    (@vector $ty:ty, $variant:ident, $export:ident, $pick:ident) => {
        status_export!($export(ptr: *const u8, len: i32, element: i32) -> i64, |ctx| {
            extreme(ctx, (ptr, len, element), NumericElement::$variant, |typed| match typed {
                Typed::$variant(elements) => Some(elements.$pick().map(|value| widen!(value))),
                _ => None,
            })
        });
    };
}

/// The host passes a value of the declared integer type in an `i64` slot.
macro_rules! narrow {
    ($ty:ty, $value:expr) => {{
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the host passes a value of the declared integer type"
        )]
        let narrowed = $value as $ty;
        narrowed
    }};
}

/// An integer of the declared type in its `i64` slot (`UINT64` by its bits).
macro_rules! widen {
    ($value:expr) => {{
        #[allow(
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "an integer crosses in an i64 slot, UINT64 by its bits"
        )]
        let widened = $value as i64;
        widened
    }};
}

integer_members!(u8, Byte, signed: false,
    bn_math_abs_byte, bn_math_sign_byte, bn_math_min_byte, bn_math_max_byte,
    bn_math_min_byte_vector, bn_math_max_byte_vector);
integer_members!(i8, Int8, signed: true,
    bn_math_abs_int8, bn_math_sign_int8, bn_math_min_int8, bn_math_max_int8,
    bn_math_min_int8_vector, bn_math_max_int8_vector);
integer_members!(i16, Int16, signed: true,
    bn_math_abs_int16, bn_math_sign_int16, bn_math_min_int16, bn_math_max_int16,
    bn_math_min_int16_vector, bn_math_max_int16_vector);
integer_members!(i64, Int64, signed: true,
    bn_math_abs_int64, bn_math_sign_int64, bn_math_min_int64, bn_math_max_int64,
    bn_math_min_int64_vector, bn_math_max_int64_vector);
integer_members!(u16, UInt16, signed: false,
    bn_math_abs_uint16, bn_math_sign_uint16, bn_math_min_uint16, bn_math_max_uint16,
    bn_math_min_uint16_vector, bn_math_max_uint16_vector);
integer_members!(u32, UInt32, signed: false,
    bn_math_abs_uint32, bn_math_sign_uint32, bn_math_min_uint32, bn_math_max_uint32,
    bn_math_min_uint32_vector, bn_math_max_uint32_vector);
integer_members!(u64, UInt64, signed: false,
    bn_math_abs_uint64, bn_math_sign_uint64, bn_math_min_uint64, bn_math_max_uint64,
    bn_math_min_uint64_vector, bn_math_max_uint64_vector);

// `INT32` parameters cross as `i32`; every result crosses in an `i64` slot.
status_export!(bn_math_abs_int32(value: i32) -> i64, |ctx| value
    .checked_abs()
    .map(i64::from)
    .ok_or_else(|| record_stop(ctx, DIAG_NUMERIC_OVERFLOW)));
status_export!(bn_math_sign_int32(value: i32) -> i64, |ctx| Ok(i64::from(value.signum())));
status_export!(bn_math_min_int32(left: i32, right: i32) -> i64, |ctx| Ok(i64::from(left.min(right))));
status_export!(bn_math_max_int32(left: i32, right: i32) -> i64, |ctx| Ok(i64::from(left.max(right))));
integer_members!(@vector i32, Int32, bn_math_min_int32_vector, min);
integer_members!(@vector i32, Int32, bn_math_max_int32_vector, max);

/// Scalar and vector exports for a floating type, which crosses as `f64`.
macro_rules! float_members {
    ($variant:ident, $abs:ident, $sign:ident, $min:ident, $max:ident, $vmin:ident, $vmax:ident) => {
        status_export!($abs(value: f64) -> f64, |ctx| Ok(value.abs()));
        status_export!($sign(value: f64) -> f64, |ctx| Ok(bn_core_math::fsign(value)));
        status_export!($min(left: f64, right: f64) -> f64, |ctx| Ok(bn_core_math::fmin(left, right)));
        status_export!($max(left: f64, right: f64) -> f64, |ctx| Ok(bn_core_math::fmax(left, right)));
        float_members!(@vector $variant, $vmin, fmin);
        float_members!(@vector $variant, $vmax, fmax);
    };
    (@vector $variant:ident, $export:ident, $pick:ident) => {
        status_export!($export(ptr: *const u8, len: i32, element: i32) -> f64, |ctx| {
            extreme(ctx, (ptr, len, element), NumericElement::$variant, |typed| match typed {
                Typed::$variant(elements) => Some(
                    elements.map(bn_core_math::Element::widen).reduce(bn_core_math::$pick),
                ),
                _ => None,
            })
        });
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
