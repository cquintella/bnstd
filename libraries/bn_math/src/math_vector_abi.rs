// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI vector statistics and algebraic reductions for `BNMath`
//! (`binding 2`, ABI 0). Every vector is read in place; only the order
//! statistics copy it, fallibly (bnmath.md, "Order, summation and
//! overflow").

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use bn_core_math::{Element, LengthMismatch, Reduction, Statistic};
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::host::{DIAG_VECTOR_LENGTH_MISMATCH, Outcome, export_or_na, record_stop};
use bn_provider_abi::numeric::Typed;

use crate::vector::{Floats, allocation_stop, each_typed, read};

/// One statistic of the host vector `(ptr, len, element)`.
#[allow(unsafe_code, reason = "C ABI: reads the host vector for one call")]
fn statistic(
    ctx: Option<&bn_ctx>,
    statistic: Statistic,
    (ptr, len, element): (*const u8, i32, i32),
) -> Outcome<Reduction> {
    let reduce = |typed: Typed<'_>| {
        Ok(each_typed!(typed, elements => bn_core_math::reduce_elements(statistic, elements)))
    };
    // SAFETY: the host passes a readable vector for this call.
    unsafe { read(ptr, len, element, reduce) }?.map_err(allocation_stop(ctx))
}

/// A statistic whose result is a `FLOAT`: `NA` is not one of its values, so
/// it would be a broken contract, never data.
fn float_statistic(
    ctx: Option<&bn_ctx>,
    which: Statistic,
    vector: (*const u8, i32, i32),
) -> Outcome<f64> {
    match statistic(ctx, which, vector)? {
        Reduction::Float(value) => Ok(value),
        Reduction::Na => Err(BN_NULL_ARGUMENT),
    }
}

macro_rules! vector_stat_export {
    ($($export:ident => $statistic:expr;)*) => {$(
        status_export!($export(ptr: *const u8, len: i32, element: i32) -> f64, |ctx| {
            float_statistic(ctx, $statistic, (ptr, len, element))
        });
    )*};
}

vector_stat_export! {
    bn_math_mean => Statistic::Mean;
    bn_math_median => Statistic::Median;
    bn_math_quartile1 => Statistic::Quartile1;
    bn_math_quartile3 => Statistic::Quartile3;
    bn_math_range => Statistic::Range;
    bn_math_stdev => Statistic::Stdev;
    bn_math_variance => Statistic::Variance;
    bn_math_p_variance => Statistic::PopulationVariance;
    bn_math_p_stdev => Statistic::PopulationStdev;
    bn_math_skewness => Statistic::Skewness;
    bn_math_kurtosis => Statistic::Kurtosis;
    bn_math_p_skewness => Statistic::PopulationSkewness;
    bn_math_p_kurtosis => Statistic::PopulationKurtosis;
}

/// `MODE` of the vector, `FLOAT OR NA`: `NA` travels through the `na` flag
/// with status `0`; any other failure is a non-zero status, never `NA`.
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
    let body = move |ctx_ref: Option<&bn_ctx>| {
        let ctx_ref = Some(ctx_ref.ok_or(BN_NULL_ARGUMENT)?);
        Ok(
            match statistic(ctx_ref, Statistic::Mode, (ptr, len, element))? {
                Reduction::Float(value) => Some(value),
                Reduction::Na => None,
            },
        )
    };
    // SAFETY: the host passes a readable context, out-slot and flag for this
    // call.
    unsafe { export_or_na(ctx, out, na, body) }
}

status_export!(bn_math_sum(ptr: *const u8, len: i32, element: i32) -> f64, |ctx| {
    // SAFETY: the host passes a readable vector for this call.
    unsafe {
        read(ptr, len, element, |typed| {
            Ok(each_typed!(typed, elements => {
                bn_core_math::sum_values(elements.map(Element::widen))
            }))
        })
    }
});
status_export!(bn_math_norm(ptr: *const u8, len: i32, element: i32) -> f64, |ctx| {
    // SAFETY: the host passes a readable vector for this call.
    unsafe {
        read(ptr, len, element, |typed| {
            Ok(each_typed!(typed, elements => {
                bn_core_math::norm_values(elements.map(Element::widen))
            }))
        })
    }
});
status_export!(bn_math_log_sum_exp(ptr: *const u8, len: i32, element: i32) -> f64, |ctx| {
    // SAFETY: the host passes a readable vector for this call.
    unsafe {
        read(ptr, len, element, |typed| {
            Ok(each_typed!(typed, elements => {
                bn_core_math::log_sum_exp_values(elements.map(Element::widen))
            }))
        })
    }
});
status_export!(bn_math_product(ptr: *const u8, len: i32, element: i32) -> f64, |ctx| {
    // SAFETY: the host passes a readable vector for this call.
    unsafe {
        read(ptr, len, element, |typed| {
            Ok(each_typed!(typed, elements => {
                bn_core_math::product_values(elements.map(Element::widen))
            }))
        })
    }
});

/// `Quantile` of the vector at `probability`, R type 7 (`bnmath.md`).
#[allow(unsafe_code, reason = "C ABI: reads the host vector for one call")]
fn quantile(ctx: Option<&bn_ctx>, vector: (*const u8, i32, i32), probability: f64) -> Outcome<f64> {
    let (ptr, len, element) = vector;
    let at = |typed: Typed<'_>| {
        Ok(each_typed!(typed, elements => bn_core_math::quantile_elements(elements, probability)))
    };
    // SAFETY: the host passes a readable vector for this call.
    unsafe { read(ptr, len, element, at) }?.map_err(allocation_stop(ctx))
}

status_export!(
    bn_math_quantile(ptr: *const u8, len: i32, element: i32, probability: f64) -> f64,
    |ctx| quantile(ctx, (ptr, len, element), probability)
);

/// A statistic of two vectors read in place; their lengths must agree.
/// Fast-paths the common `Float64 × Float64` case to eliminate per-element enum
/// dispatch inside the inner loop.
#[allow(unsafe_code, reason = "C ABI: reads two host vectors for one call")]
fn association(
    ctx: Option<&bn_ctx>,
    kind: AssociationKind,
    x: (*const u8, i32, i32),
    y: (*const u8, i32, i32),
) -> Outcome<f64> {
    let pair = |x_typed: Typed<'_>| {
        let with_y = |y_typed: Typed<'_>| {
            let result = match (x_typed, y_typed) {
                (Typed::Float64(xs), Typed::Float64(ys)) => match kind {
                    AssociationKind::Covariance => bn_core_math::covariance_values(xs, ys),
                    AssociationKind::Correlation => bn_core_math::correlation_values(xs, ys),
                    AssociationKind::Dot => bn_core_math::dot_values(xs, ys),
                    AssociationKind::Cosine => bn_core_math::cosine_similarity_values(xs, ys),
                    AssociationKind::Distance => bn_core_math::euclidean_distance_values(xs, ys),
                },
                (xs, ys) => match kind {
                    AssociationKind::Covariance => {
                        bn_core_math::covariance_values(Floats(xs), Floats(ys))
                    }
                    AssociationKind::Correlation => {
                        bn_core_math::correlation_values(Floats(xs), Floats(ys))
                    }
                    AssociationKind::Dot => bn_core_math::dot_values(Floats(xs), Floats(ys)),
                    AssociationKind::Cosine => {
                        bn_core_math::cosine_similarity_values(Floats(xs), Floats(ys))
                    }
                    AssociationKind::Distance => {
                        bn_core_math::euclidean_distance_values(Floats(xs), Floats(ys))
                    }
                },
            };
            result.map_err(|LengthMismatch| record_stop(ctx, DIAG_VECTOR_LENGTH_MISMATCH))
        };
        // SAFETY: the host passes a readable vector for this call.
        unsafe { read(y.0, y.1, y.2, with_y) }
    };
    // SAFETY: the host passes a readable vector for this call.
    unsafe { read(x.0, x.1, x.2, pair) }
}

#[derive(Clone, Copy)]
enum AssociationKind {
    Covariance,
    Correlation,
    Dot,
    Cosine,
    Distance,
}

macro_rules! association_export {
    ($($export:ident => $kind:expr;)*) => {$(
        status_export!(
            $export(
                x_ptr: *const u8,
                x_len: i32,
                x_element: i32,
                y_ptr: *const u8,
                y_len: i32,
                y_element: i32
            ) -> f64,
            |ctx| association(ctx, $kind, (x_ptr, x_len, x_element), (y_ptr, y_len, y_element))
        );
    )*};
}

association_export! {
    bn_math_covariance => AssociationKind::Covariance;
    bn_math_correlation => AssociationKind::Correlation;
    bn_math_dot => AssociationKind::Dot;
    bn_math_cosine_similarity => AssociationKind::Cosine;
    bn_math_euclidean_distance => AssociationKind::Distance;
}
