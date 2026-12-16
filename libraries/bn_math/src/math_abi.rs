// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI scalar and temporal exports for `BNMath` (`binding 2`, ABI 0).

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, BN_STOP, bn_ctx};
use bn_provider_abi::host::{
    DIAG_FORMAT_OUT_OF_RANGE, clear_report, guarded, record_stop, with_validated_ctx,
    write_out_slot,
};

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_tohour(_ctx: *const bn_ctx, milliseconds: i64) -> i32 {
    guarded(0, || bn_core_math::tohour(milliseconds))
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_toweekday(_ctx: *const bn_ctx, milliseconds: i64) -> i32 {
    guarded(4, || bn_core_math::toweekday(milliseconds))
}

macro_rules! unary_f64 {
    ($export:ident, $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(_ctx: *const bn_ctx, value: f64) -> f64 {
            guarded(f64::NAN, || $body(value))
        }
    };
}

macro_rules! binary_f64 {
    ($export:ident, $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(_ctx: *const bn_ctx, left: f64, right: f64) -> f64 {
            guarded(f64::NAN, || $body(left, right))
        }
    };
}

unary_f64!(bn_math_abs, f64::abs);
unary_f64!(bn_math_sign, bn_core_math::fsign);
unary_f64!(bn_math_floor, f64::floor);
unary_f64!(bn_math_ceil, f64::ceil);
unary_f64!(bn_math_trunc, f64::trunc);
unary_f64!(bn_math_exp, f64::exp);
unary_f64!(bn_math_log, f64::ln);
unary_f64!(bn_math_log10, f64::log10);
unary_f64!(bn_math_log2, f64::log2);
unary_f64!(bn_math_sin, f64::sin);
unary_f64!(bn_math_cos, f64::cos);
unary_f64!(bn_math_tan, f64::tan);
unary_f64!(bn_math_asin, f64::asin);
unary_f64!(bn_math_acos, f64::acos);
unary_f64!(bn_math_atan, f64::atan);
unary_f64!(bn_math_sqrt, f64::sqrt);

binary_f64!(bn_math_pow, f64::powf);
binary_f64!(bn_math_student_t, bn_core_math::student_t_cdf);
binary_f64!(bn_math_student_t_pvalue, bn_core_math::student_t_pvalue);
binary_f64!(bn_math_student_t_quantile, bn_core_math::student_t_quantile);
binary_f64!(bn_math_atan2, f64::atan2);
binary_f64!(bn_math_hypot, f64::hypot);
binary_f64!(bn_math_min, bn_core_math::fmin);
binary_f64!(bn_math_max, bn_core_math::fmax);

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_round(_ctx: *const bn_ctx, value: f64, digits: i32) -> f64 {
    guarded(f64::NAN, || {
        bn_core_math::round_ties_even(value, f64::from(digits))
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_fma(_ctx: *const bn_ctx, x: f64, y: f64, z: f64) -> f64 {
    guarded(f64::NAN, || x.mul_add(y, z))
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_todate(ctx: *const bn_ctx, timestamp: i64, out: *mut i64) -> i32 {
    guarded(BN_STOP, || {
        civil_part(ctx, timestamp, out, |(days, _)| i64::from(days))
    })
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_totime(ctx: *const bn_ctx, timestamp: i64, out: *mut i64) -> i32 {
    guarded(BN_STOP, || {
        civil_part(ctx, timestamp, out, |(_, millis)| i64::from(millis))
    })
}

#[allow(
    unsafe_code,
    reason = "C ABI: validates bn_ctx and writes civil component to caller out-slot"
)]
fn civil_part(
    ctx: *const bn_ctx,
    timestamp: i64,
    out: *mut i64,
    pick: fn((i32, u32)) -> i64,
) -> i32 {
    let body = |ctx_ref: Option<&bn_ctx>| {
        clear_report(ctx_ref);
        let Some(parts) = bn_core_math::civil_split(timestamp) else {
            return record_stop(ctx_ref, DIAG_FORMAT_OUT_OF_RANGE);
        };
        // SAFETY: `write_out_slot` validates non-null and alignment before writing.
        let status = unsafe { write_out_slot(out, pick(parts)) };
        if status != 0 { BN_NULL_ARGUMENT } else { 0 }
    };
    // SAFETY: host guarantees `ctx` memory for the duration of this call.
    unsafe { with_validated_ctx(ctx, body) }
}

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_totimestamp(_ctx: *const bn_ctx, days: i32, millis: i32) -> i64 {
    guarded(0, || bn_core_math::civil_totimestamp(days, millis))
}
