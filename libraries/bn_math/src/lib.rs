// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNMath` on Basic Next ABI 0 (`binding 2`).
//!
//! At run time this crate depends only on `bn_core_math` and `bn_provider_abi`,
//! defining or importing zero `bn_rt_*` or host-owned ABI symbols.

use bn_provider_abi::abi_types;

/// One export whose result travels through `out` under the shared protocol
/// (`bn_provider_abi::host::export`): `$body` sees the validated context as
/// `$ctx` and yields an `Outcome` of the value.
macro_rules! status_export {
    ($export:ident ( $($arg:ident : $ty:ty),* ) -> $out:ty, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const crate::abi_types::bn_ctx,
            $($arg: $ty,)*
            out: *mut $out,
        ) -> i32 {
            #[allow(unused_variables, reason = "not every body reads the context")]
            let body = move |given: Option<&crate::abi_types::bn_ctx>| {
                let $ctx = Some(given.ok_or(crate::abi_types::BN_NULL_ARGUMENT)?);
                $body
            };
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { bn_provider_abi::host::export(ctx, out, body) }
        }
    };
}

mod math_abi;
mod math_vector_abi;
mod matrix_abi;
mod stats;
mod typed_abi;
mod vector;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};

pub use math_abi::{
    bn_math_abs, bn_math_acos, bn_math_acos_float32, bn_math_asin, bn_math_asin_float32,
    bn_math_atan, bn_math_atan_float32, bn_math_atan2, bn_math_atan2_float32, bn_math_ceil,
    bn_math_ceil_float32, bn_math_cos, bn_math_cos_float32, bn_math_erf, bn_math_erf_float32,
    bn_math_exp, bn_math_exp_float32, bn_math_exponential, bn_math_floor, bn_math_floor_float32,
    bn_math_fma, bn_math_fma_float32, bn_math_gelu, bn_math_gelu_float32, bn_math_hypot,
    bn_math_hypot_float32, bn_math_log, bn_math_log_float32, bn_math_log2, bn_math_log2_float32,
    bn_math_log10, bn_math_log10_float32, bn_math_max, bn_math_min, bn_math_pow,
    bn_math_pow_float32, bn_math_round, bn_math_round_float32, bn_math_sigmoid,
    bn_math_sigmoid_float32, bn_math_sign, bn_math_sin, bn_math_sin_float32, bn_math_sqrt,
    bn_math_sqrt_float32, bn_math_student_t, bn_math_student_t_float32, bn_math_student_t_pvalue,
    bn_math_student_t_pvalue_float32, bn_math_student_t_quantile,
    bn_math_student_t_quantile_float32, bn_math_tan, bn_math_tan_float32, bn_math_tanh,
    bn_math_tanh_float32, bn_math_todate, bn_math_tohour, bn_math_totime, bn_math_totimestamp,
    bn_math_toweekday, bn_math_trunc, bn_math_trunc_float32,
};
pub use math_vector_abi::{
    bn_math_correlation, bn_math_cosine_similarity, bn_math_covariance, bn_math_dot,
    bn_math_euclidean_distance, bn_math_kurtosis, bn_math_log_sum_exp, bn_math_mean,
    bn_math_median, bn_math_mode, bn_math_norm, bn_math_p_kurtosis, bn_math_p_skewness,
    bn_math_p_stdev, bn_math_p_variance, bn_math_product, bn_math_quantile, bn_math_quartile1,
    bn_math_quartile3, bn_math_range, bn_math_skewness, bn_math_stdev, bn_math_sum,
    bn_math_variance,
};
pub use matrix_abi::{
    bn_math_layer_norm_sizes, bn_math_mat_mul_sizes, bn_math_mean_pool_sizes, bn_math_multiply_rows,
};
pub use typed_abi::{
    bn_math_abs_byte, bn_math_abs_float32, bn_math_abs_float64, bn_math_abs_int8,
    bn_math_abs_int16, bn_math_abs_int32, bn_math_abs_int64, bn_math_abs_uint16,
    bn_math_abs_uint32, bn_math_abs_uint64, bn_math_max_byte, bn_math_max_byte_vector,
    bn_math_max_float32, bn_math_max_float32_vector, bn_math_max_float64,
    bn_math_max_float64_vector, bn_math_max_int8, bn_math_max_int8_vector, bn_math_max_int16,
    bn_math_max_int16_vector, bn_math_max_int32, bn_math_max_int32_vector, bn_math_max_int64,
    bn_math_max_int64_vector, bn_math_max_uint16, bn_math_max_uint16_vector, bn_math_max_uint32,
    bn_math_max_uint32_vector, bn_math_max_uint64, bn_math_max_uint64_vector, bn_math_min_byte,
    bn_math_min_byte_vector, bn_math_min_float32, bn_math_min_float32_vector, bn_math_min_float64,
    bn_math_min_float64_vector, bn_math_min_int8, bn_math_min_int8_vector, bn_math_min_int16,
    bn_math_min_int16_vector, bn_math_min_int32, bn_math_min_int32_vector, bn_math_min_int64,
    bn_math_min_int64_vector, bn_math_min_uint16, bn_math_min_uint16_vector, bn_math_min_uint32,
    bn_math_min_uint32_vector, bn_math_min_uint64, bn_math_min_uint64_vector, bn_math_sign_byte,
    bn_math_sign_float32, bn_math_sign_float64, bn_math_sign_int8, bn_math_sign_int16,
    bn_math_sign_int32, bn_math_sign_int64, bn_math_sign_uint16, bn_math_sign_uint32,
    bn_math_sign_uint64,
};

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
include!(concat!(env!("OUT_DIR"), "/signature_checks.rs"));
