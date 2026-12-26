// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI scalar and temporal exports for `BNMath` (`binding 2`, ABI 0).
//! Every export returns a status and its value through `out`.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use bn_provider_abi::host::{DIAG_FORMAT_OUT_OF_RANGE, record_stop};

status_export!(bn_math_tohour(milliseconds: i64) -> i64, |ctx| Ok(i64::from(
    bn_core_math::tohour(milliseconds)
)));
status_export!(bn_math_toweekday(milliseconds: i64) -> i64, |ctx| Ok(i64::from(
    bn_core_math::toweekday(milliseconds)
)));
status_export!(bn_math_totimestamp(days: i32, millis: i32) -> i64, |ctx| Ok(
    bn_core_math::civil_totimestamp(days, millis)
));
status_export!(bn_math_todate(timestamp: i64) -> i64, |ctx| bn_core_math::civil_split(timestamp)
    .map(|(days, _)| i64::from(days))
    .ok_or_else(|| record_stop(ctx, DIAG_FORMAT_OUT_OF_RANGE)));
status_export!(bn_math_totime(timestamp: i64) -> i64, |ctx| bn_core_math::civil_split(timestamp)
    .map(|(_, millis)| i64::from(millis))
    .ok_or_else(|| record_stop(ctx, DIAG_FORMAT_OUT_OF_RANGE)));

macro_rules! unary_f64 {
    ($($export:ident => $body:expr;)*) => {$(
        status_export!($export(value: f64) -> f64, |ctx| Ok($body(value)));
    )*};
}

macro_rules! binary_f64 {
    ($($export:ident => $body:expr;)*) => {$(
        status_export!($export(left: f64, right: f64) -> f64, |ctx| Ok($body(left, right)));
    )*};
}

unary_f64! {
    bn_math_abs => f64::abs;
    bn_math_sign => bn_core_math::fsign;
    bn_math_floor => f64::floor;
    bn_math_ceil => f64::ceil;
    bn_math_trunc => f64::trunc;
    bn_math_exp => f64::exp;
    bn_math_tanh => bn_core_math::tanh;
    bn_math_sigmoid => bn_core_math::sigmoid;
    bn_math_erf => bn_core_math::error_function;
    bn_math_gelu => bn_core_math::gelu;
    bn_math_exponential => bn_core_math::exponential;
    bn_math_log => f64::ln;
    bn_math_log10 => f64::log10;
    bn_math_log2 => f64::log2;
    bn_math_sin => f64::sin;
    bn_math_cos => f64::cos;
    bn_math_tan => f64::tan;
    bn_math_asin => f64::asin;
    bn_math_acos => f64::acos;
    bn_math_atan => f64::atan;
    bn_math_sqrt => f64::sqrt;
}

binary_f64! {
    bn_math_pow => f64::powf;
    bn_math_student_t => bn_core_math::student_t_cdf;
    bn_math_student_t_pvalue => bn_core_math::student_t_pvalue;
    bn_math_student_t_quantile => bn_core_math::student_t_quantile;
    bn_math_atan2 => f64::atan2;
    bn_math_hypot => f64::hypot;
    bn_math_min => bn_core_math::fmin;
    bn_math_max => bn_core_math::fmax;
}

status_export!(bn_math_round(value: f64, digits: i32) -> f64, |ctx| Ok(
    bn_core_math::round_ties_even(value, f64::from(digits))
));
status_export!(bn_math_fma(x: f64, y: f64, z: f64) -> f64, |ctx| Ok(x.mul_add(y, z)));
