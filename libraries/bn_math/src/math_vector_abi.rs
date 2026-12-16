// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI vector statistics and algebraic reductions for `BNMath`
//! (`binding 2`, ABI 0).

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use bn_core_math::{Reduction, Statistic};
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, BN_STOP, bn_ctx};
use bn_provider_abi::host::{
    DIAG_VECTOR_LENGTH_MISMATCH, clear_report, guarded, record_stop, with_validated_ctx,
    write_out_slot,
};
use bn_provider_abi::numeric::{NumericValues, read_numeric_elements};

/// The `NA` flag of a `FLOAT OR NA` result (value-memory-abi.md).
const NA_FLAG_SET: u8 = 1;
/// The flag of a `FLOAT OR NA` result that carries a value.
const NA_FLAG_CLEAR: u8 = 0;

/// Reads `len` elements of `element` at `ptr` via `bn_provider_abi::numeric`.
///
/// # Safety
/// Caller upholds the `read_numeric_elements` readable-buffer contract.
#[allow(unsafe_code, reason = "delegates to audited numeric vector reader")]
pub(crate) unsafe fn read_elements(
    ptr: *const u8,
    len: i32,
    element: i32,
) -> Option<NumericValues> {
    // SAFETY: caller upholds `read_numeric_elements` preconditions.
    unsafe { read_numeric_elements(ptr, len, element) }
}

/// `MODE` of the vector, `FLOAT OR NA`: status `0` with the value in `out`, or
/// with `1` in the `na` flag for `NA`. Any other status is a broken contract
/// the host stops on; it never reads as `NA`.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_mode(
    ctx: *const bn_ctx,
    ptr: *const u8,
    len: i32,
    element: i32,
    out: *mut f64,
    na: *mut u8,
) -> i32 {
    guarded(BN_NULL_ARGUMENT, || {
        // SAFETY: host guarantees `ctx` memory for the duration of this call.
        unsafe {
            with_validated_ctx(ctx, clear_report);
        }
        // SAFETY: host guarantees readable vector slice for this call.
        let Some(elements) = (unsafe { read_elements(ptr, len, element) }) else {
            return BN_NULL_ARGUMENT;
        };
        let values = elements.into_floats();
        let (value, not_available) = match bn_core_math::reduce_f64(Statistic::Mode, &values) {
            Reduction::Na => (0.0, NA_FLAG_SET),
            Reduction::Float(value) => (value, NA_FLAG_CLEAR),
        };
        // SAFETY: `write_out_slot` validates non-null and alignment before writing.
        let status = unsafe { write_out_slot(na, not_available) };
        if status != 0 {
            return status;
        }
        // SAFETY: as above.
        unsafe { write_out_slot(out, value) }
    })
}

/// `Sum` of the vector (`bnmath.md`, "Algebraic reductions").
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_sum(_ctx: *const bn_ctx, ptr: *const u8, len: i32, element: i32) -> f64 {
    guarded(f64::NAN, || {
        // SAFETY: host guarantees readable vector slice for this call.
        let Some(elements) = (unsafe { read_elements(ptr, len, element) }) else {
            return f64::NAN;
        };
        bn_core_math::sum(&elements.into_floats())
    })
}

/// `Product` of the vector (`bnmath.md`, "Algebraic reductions").
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_product(
    _ctx: *const bn_ctx,
    ptr: *const u8,
    len: i32,
    element: i32,
) -> f64 {
    guarded(f64::NAN, || {
        // SAFETY: host guarantees readable vector slice for this call.
        let Some(elements) = (unsafe { read_elements(ptr, len, element) }) else {
            return f64::NAN;
        };
        bn_core_math::product(&elements.into_floats())
    })
}

/// `Quantile` of the vector at `probability`, R type 7 (`bnmath.md`).
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_math_quantile(
    _ctx: *const bn_ctx,
    ptr: *const u8,
    len: i32,
    element: i32,
    probability: f64,
) -> f64 {
    guarded(f64::NAN, || {
        // SAFETY: host guarantees readable vector slice for this call.
        let Some(elements) = (unsafe { read_elements(ptr, len, element) }) else {
            return f64::NAN;
        };
        let values = elements.into_floats();
        bn_core_math::quantile_f64(&values, probability)
    })
}

macro_rules! vector_stat_export {
    ($export:ident, $stat:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            _ctx: *const bn_ctx,
            ptr: *const u8,
            len: i32,
            element: i32,
        ) -> f64 {
            guarded(f64::NAN, || {
                // SAFETY: host guarantees readable vector slice for this call.
                let Some(elements) = (unsafe { read_elements(ptr, len, element) }) else {
                    return f64::NAN;
                };
                let values = elements.into_floats();
                match bn_core_math::reduce_f64($stat, &values) {
                    Reduction::Float(value) => value,
                    Reduction::Na => f64::NAN,
                }
            })
        }
    };
}

vector_stat_export!(bn_math_mean, Statistic::Mean);
vector_stat_export!(bn_math_median, Statistic::Median);
vector_stat_export!(bn_math_quartile1, Statistic::Quartile1);
vector_stat_export!(bn_math_quartile3, Statistic::Quartile3);
vector_stat_export!(bn_math_range, Statistic::Range);
vector_stat_export!(bn_math_stdev, Statistic::Stdev);
vector_stat_export!(bn_math_variance, Statistic::Variance);
vector_stat_export!(bn_math_p_variance, Statistic::PopulationVariance);
vector_stat_export!(bn_math_p_stdev, Statistic::PopulationStdev);
vector_stat_export!(bn_math_skewness, Statistic::Skewness);
vector_stat_export!(bn_math_kurtosis, Statistic::Kurtosis);
vector_stat_export!(bn_math_p_skewness, Statistic::PopulationSkewness);
vector_stat_export!(bn_math_p_kurtosis, Statistic::PopulationKurtosis);

#[allow(
    unsafe_code,
    reason = "C ABI: validates bn_ctx, reads two numeric vectors, writes validated out-slot"
)]
fn association(
    ctx: *const bn_ctx,
    statistic: fn(&[f64], &[f64]) -> Result<f64, bn_core_math::LengthMismatch>,
    x: (*const u8, i32, i32),
    y: (*const u8, i32, i32),
    out: *mut f64,
) -> i32 {
    let body = |ctx_ref: Option<&bn_ctx>| {
        clear_report(ctx_ref);
        // SAFETY: host guarantees readable vector slice for this call.
        let Some(x_el) = (unsafe { read_elements(x.0, x.1, x.2) }) else {
            return BN_NULL_ARGUMENT;
        };
        // SAFETY: host guarantees readable vector slice for this call.
        let Some(y_el) = (unsafe { read_elements(y.0, y.1, y.2) }) else {
            return BN_NULL_ARGUMENT;
        };
        let x_vals = x_el.into_floats();
        let y_vals = y_el.into_floats();
        match statistic(&x_vals, &y_vals) {
            // SAFETY: `write_out_slot` validates non-null and alignment before writing.
            Ok(value) => unsafe { write_out_slot(out, value) },
            Err(bn_core_math::LengthMismatch) => record_stop(ctx_ref, DIAG_VECTOR_LENGTH_MISMATCH),
        }
    };
    // SAFETY: host guarantees `ctx` memory for the duration of this call.
    unsafe { with_validated_ctx(ctx, body) }
}

macro_rules! association_export {
    ($export:ident, $statistic:path) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const bn_ctx,
            x_ptr: *const u8,
            x_len: i32,
            x_element: i32,
            y_ptr: *const u8,
            y_len: i32,
            y_element: i32,
            out: *mut f64,
        ) -> i32 {
            guarded(BN_STOP, || {
                association(
                    ctx,
                    $statistic,
                    (x_ptr, x_len, x_element),
                    (y_ptr, y_len, y_element),
                    out,
                )
            })
        }
    };
}

association_export!(bn_math_covariance, bn_core_math::covariance);
association_export!(bn_math_correlation, bn_core_math::correlation);
association_export!(bn_math_dot, bn_core_math::dot);
