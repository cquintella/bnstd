// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The typed members that serve the polymorphic `BNMath` forms (bnmath.md,
//! "Integer and general numeric functions"): `ABS`, `SIGN`, the two-argument
//! `MIN`/`MAX` and their one-vector form, one export per numeric type. The
//! frontend picks the member from the argument types; each member keeps its
//! declared type.
//!
//! Integers cross as `i64` (a `UINT64` as its bits) and floats as `f64` (a
//! `FLOAT32` widened exactly). A member that cannot give its result stops the
//! program through `bn_abi::report_stop` with an id its record declares; the
//! host prints the diagnostic at the call.

use bn_abi::{BN_NULL_ARGUMENT, BN_OK, bn_ctx, report_stop};
use bn_diag::DiagId;

use super::math_vector_abi::{Elements, read_elements};

/// `ABS` of a signed minimum has no value of its type.
const NUMERIC_OVERFLOW: DiagId = DiagId::NUMERIC_OVERFLOW;

/// `MIN`/`MAX` of an empty vector has no element.
const INDEX_OUT_OF_BOUNDS: DiagId = DiagId::INDEX_OUT_OF_BOUNDS;

/// Writes `value` through `out` and returns `BN_OK`, or `BN_NULL_ARGUMENT`
/// for a null `out` (the host always passes its slot).
#[allow(unsafe_code)]
fn value_out<T>(out: *mut T, value: T) -> i32 {
    if out.is_null() {
        return BN_NULL_ARGUMENT;
    }
    // SAFETY: `out` is non-null and points at the caller's result slot.
    unsafe { *out = value };
    BN_OK
}

/// `MIN`/`MAX` of a float vector: `NAN` in the data propagates.
fn float_extreme(values: &[f64], pick: fn(f64, f64) -> f64) -> Option<f64> {
    values.iter().copied().reduce(pick)
}

/// The integer elements of a vector; a float vector has none.
fn integers(elements: Elements) -> Vec<i128> {
    match elements {
        Elements::Integers(values) => values,
        Elements::Floats(_) => Vec::new(),
    }
}

/// The scalar members of one integer type, and its vector forms.
macro_rules! integer_members {
    (
        $ty:ty, signed: $signed:tt,
        $abs:ident, $sign:ident, $min:ident, $max:ident, $vmin:ident, $vmax:ident
    ) => {
        integer_members!(@abs $signed, $ty, $abs);

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "one body for every width; the host passes a value of the declared type, an unsigned 64-bit one as its bits"
        )]
        pub extern "C" fn $sign(_ctx: *const bn_ctx, value: i64) -> i64 {
            let value = value as $ty;
            let sign: $ty = integer_members!(@sign $signed, value);
            sign as i64
        }

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "one body for every width; the host passes values of the declared type, an unsigned 64-bit one as its bits"
        )]
        pub extern "C" fn $min(_ctx: *const bn_ctx, left: i64, right: i64) -> i64 {
            (left as $ty).min(right as $ty) as i64
        }

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "one body for every width; the host passes values of the declared type, an unsigned 64-bit one as its bits"
        )]
        pub extern "C" fn $max(_ctx: *const bn_ctx, left: i64, right: i64) -> i64 {
            (left as $ty).max(right as $ty) as i64
        }

        integer_members!(@vector $ty, $vmin, min);
        integer_members!(@vector $ty, $vmax, max);
    };
    (@sign true, $value:ident) => { $value.signum() };
    (@sign false, $value:ident) => { if $value == 0 { 0 } else { 1 } };
    (@abs true, $ty:ty, $abs:ident) => {
        /// A signed minimum stops with `NUMERIC_OVERFLOW`.
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the host passes a value of the declared type"
        )]
        pub extern "C" fn $abs(ctx: *const bn_ctx, value: i64, out: *mut i64) -> i32 {
            match (value as $ty).checked_abs() {
                Some(magnitude) => value_out(out, i64::from(magnitude)),
                None => report_stop(ctx, NUMERIC_OVERFLOW.code()),
            }
        }
    };
    (@abs false, $ty:ty, $abs:ident) => {
        /// An unsigned value is its own magnitude.
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $abs(_ctx: *const bn_ctx, value: i64) -> i64 {
            value
        }
    };
    (@vector $ty:ty, $export:ident, $pick:ident) => {
        /// The empty vector stops with `INDEX_OUT_OF_BOUNDS`.
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_possible_wrap,
            clippy::cast_lossless,
            reason = "one body for every width; an element of the declared type, an unsigned 64-bit one returned as its bits"
        )]
        pub extern "C" fn $export(
            ctx: *const bn_ctx,
            ptr: *const u8,
            len: i32,
            element: i32,
            out: *mut i64,
        ) -> i32 {
            let Some(elements) = read_elements(ptr, len, element) else {
                return bn_abi::BN_NULL_ARGUMENT;
            };
            match integers(elements).into_iter().$pick() {
                Some(value) => value_out(out, value as $ty as i64),
                None => report_stop(ctx, INDEX_OUT_OF_BOUNDS.code()),
            }
        }
    };
}

integer_members!(u8, signed: false,
    bn_rt_math_abs_byte, bn_rt_math_sign_byte, bn_rt_math_min_byte, bn_rt_math_max_byte,
    bn_rt_math_min_byte_vector, bn_rt_math_max_byte_vector);
integer_members!(i8, signed: true,
    bn_rt_math_abs_int8, bn_rt_math_sign_int8, bn_rt_math_min_int8, bn_rt_math_max_int8,
    bn_rt_math_min_int8_vector, bn_rt_math_max_int8_vector);
integer_members!(i16, signed: true,
    bn_rt_math_abs_int16, bn_rt_math_sign_int16, bn_rt_math_min_int16, bn_rt_math_max_int16,
    bn_rt_math_min_int16_vector, bn_rt_math_max_int16_vector);
integer_members!(i32, signed: true,
    bn_rt_math_abs_int32, bn_rt_math_sign_int32, bn_rt_math_min_int32, bn_rt_math_max_int32,
    bn_rt_math_min_int32_vector, bn_rt_math_max_int32_vector);
integer_members!(i64, signed: true,
    bn_rt_math_abs_int64, bn_rt_math_sign_int64, bn_rt_math_min_int64, bn_rt_math_max_int64,
    bn_rt_math_min_int64_vector, bn_rt_math_max_int64_vector);
integer_members!(u16, signed: false,
    bn_rt_math_abs_uint16, bn_rt_math_sign_uint16, bn_rt_math_min_uint16, bn_rt_math_max_uint16,
    bn_rt_math_min_uint16_vector, bn_rt_math_max_uint16_vector);
integer_members!(u32, signed: false,
    bn_rt_math_abs_uint32, bn_rt_math_sign_uint32, bn_rt_math_min_uint32, bn_rt_math_max_uint32,
    bn_rt_math_min_uint32_vector, bn_rt_math_max_uint32_vector);
integer_members!(u64, signed: false,
    bn_rt_math_abs_uint64, bn_rt_math_sign_uint64, bn_rt_math_min_uint64, bn_rt_math_max_uint64,
    bn_rt_math_min_uint64_vector, bn_rt_math_max_uint64_vector);

/// The members of one float type: exact in `f64` for a `FLOAT32` operand,
/// so both types share the arithmetic and keep their own exports.
macro_rules! float_members {
    ($abs:ident, $sign:ident, $min:ident, $max:ident, $vmin:ident, $vmax:ident) => {
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $abs(_ctx: *const bn_ctx, value: f64) -> f64 {
            value.abs()
        }

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $sign(_ctx: *const bn_ctx, value: f64) -> f64 {
            bn_core_math::fsign(value)
        }

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $min(_ctx: *const bn_ctx, left: f64, right: f64) -> f64 {
            bn_core_math::fmin(left, right)
        }

        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $max(_ctx: *const bn_ctx, left: f64, right: f64) -> f64 {
            bn_core_math::fmax(left, right)
        }

        float_members!(@vector $vmin, fmin);
        float_members!(@vector $vmax, fmax);
    };
    (@vector $export:ident, $pick:ident) => {
        /// The empty vector stops with `INDEX_OUT_OF_BOUNDS`.
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const bn_ctx,
            ptr: *const u8,
            len: i32,
            element: i32,
            out: *mut f64,
        ) -> i32 {
            let Some(elements) = read_elements(ptr, len, element) else {
                return bn_abi::BN_NULL_ARGUMENT;
            };
            let values = elements.into_floats();
            match float_extreme(&values, bn_core_math::$pick) {
                Some(value) => value_out(out, value),
                None => report_stop(ctx, INDEX_OUT_OF_BOUNDS.code()),
            }
        }
    };
}

float_members!(
    bn_rt_math_abs_float32,
    bn_rt_math_sign_float32,
    bn_rt_math_min_float32,
    bn_rt_math_max_float32,
    bn_rt_math_min_float32_vector,
    bn_rt_math_max_float32_vector
);
float_members!(
    bn_rt_math_abs_float64,
    bn_rt_math_sign_float64,
    bn_rt_math_min_float64,
    bn_rt_math_max_float64,
    bn_rt_math_min_float64_vector,
    bn_rt_math_max_float64_vector
);
