// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI exports for `BNMath` functions and vector reductions.

use bn_abi::bn_ctx;
use std::ffi::c_char;

use super::{civil, math};

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_tohour(_ctx: *const bn_ctx, milliseconds: i64) -> i32 {
    math::tohour(milliseconds)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_toweekday(_ctx: *const bn_ctx, milliseconds: i64) -> i32 {
    math::toweekday(milliseconds)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_val(_ctx: *const bn_ctx, text: *const c_char) -> f64 {
    // One contract: a STRING payload. Null or any other pointer is 0, never
    // a guessed C string.
    crate::string::slice_from_raw(text)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .map_or(0.0, math::parse_val)
}

macro_rules! unary_f64 {
    ($export:ident, $body:expr) => {
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(_ctx: *const bn_ctx, value: f64) -> f64 {
            $body(value)
        }
    };
}

macro_rules! binary_f64 {
    ($export:ident, $body:expr) => {
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(_ctx: *const bn_ctx, left: f64, right: f64) -> f64 {
            $body(left, right)
        }
    };
}

unary_f64!(bn_rt_math_fabs, f64::abs);
unary_f64!(bn_rt_math_fsign, math::fsign);
unary_f64!(bn_rt_math_floor, f64::floor);
unary_f64!(bn_rt_math_ceil, f64::ceil);
unary_f64!(bn_rt_math_trunc, f64::trunc);
unary_f64!(bn_rt_math_exp, f64::exp);
unary_f64!(bn_rt_math_log, f64::ln);
unary_f64!(bn_rt_math_log10, f64::log10);
unary_f64!(bn_rt_math_log2, f64::log2);
unary_f64!(bn_rt_math_sin, f64::sin);
unary_f64!(bn_rt_math_cos, f64::cos);
unary_f64!(bn_rt_math_tan, f64::tan);
unary_f64!(bn_rt_math_asin, f64::asin);
unary_f64!(bn_rt_math_acos, f64::acos);
unary_f64!(bn_rt_math_atan, f64::atan);
unary_f64!(bn_rt_math_sqrt, f64::sqrt);
unary_f64!(bn_rt_math_degree_to_rad, bn_core_math::degrees_to_radians);
unary_f64!(bn_rt_math_rad_to_degree, bn_core_math::radians_to_degrees);

binary_f64!(bn_rt_math_pow, f64::powf);
binary_f64!(bn_rt_math_student_t, bn_core_math::student_t_cdf);
binary_f64!(bn_rt_math_student_t_pvalue, bn_core_math::student_t_pvalue);
binary_f64!(
    bn_rt_math_student_t_quantile,
    bn_core_math::student_t_quantile
);
binary_f64!(bn_rt_math_atan2, f64::atan2);
binary_f64!(bn_rt_math_hypot, f64::hypot);
binary_f64!(bn_rt_math_fmin, math::fmin);
binary_f64!(bn_rt_math_fmax, math::fmax);
binary_f64!(bn_rt_math_round, math::round_ties_even);

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_round_i64(_ctx: *const bn_ctx, value: f64, digits: i64) -> f64 {
    math::round_ties_even(value, digits as f64)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_fma(_ctx: *const bn_ctx, x: f64, y: f64, z: f64) -> f64 {
    x.mul_add(y, z)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_todate(ctx: *const bn_ctx, timestamp: i64, out: *mut i64) -> i32 {
    civil_part(ctx, timestamp, out, |(days, _)| i64::from(days))
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_totime(ctx: *const bn_ctx, timestamp: i64, out: *mut i64) -> i32 {
    civil_part(ctx, timestamp, out, |(_, millis)| i64::from(millis))
}

/// The part `pick` takes of `timestamp`'s UTC date and time, written through
/// `out`; outside the years 0001 through 9999 the member stops with
/// `FORMAT_OUT_OF_RANGE`, which the host prints at the call.
#[allow(unsafe_code)]
fn civil_part(
    ctx: *const bn_ctx,
    timestamp: i64,
    out: *mut i64,
    pick: fn((i32, u32)) -> i64,
) -> i32 {
    let Some(parts) = bn_core_text::civil::split(timestamp) else {
        return bn_abi::report_stop(ctx, bn_diag::DiagId::FORMAT_OUT_OF_RANGE.code());
    };
    if out.is_null() {
        return bn_abi::BN_NULL_ARGUMENT;
    }
    // SAFETY: `out` is non-null and points at the caller's result slot.
    unsafe { *out = pick(parts) };
    bn_abi::BN_OK
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_totimestamp(_ctx: *const bn_ctx, days: i32, millis: i32) -> i64 {
    civil::totimestamp(days, millis)
}

#[cfg(test)]
mod tests {
    /// A NUL-terminated text after 16 bytes that are no STRING header.
    #[repr(C, align(8))]
    struct ForeignText([u8; 32]);

    /// `VAL` reads a STRING payload; any other pointer is 0, never a guessed
    /// C string.
    #[test]
    fn val_of_a_pointer_that_is_not_a_string_is_zero() {
        let mut bytes = [0_u8; 32];
        bytes[..16].fill(0xFE);
        bytes[16..20].copy_from_slice(b"3.5\0");
        let foreign = ForeignText(bytes);
        let pointer = foreign.0[16..].as_ptr().cast::<std::ffi::c_char>();
        assert!(super::bn_rt_math_val(std::ptr::null(), pointer).abs() < f64::EPSILON);
        let real = crate::c_string("3.5");
        assert!((super::bn_rt_math_val(std::ptr::null(), real) - 3.5).abs() < f64::EPSILON);
    }
}
