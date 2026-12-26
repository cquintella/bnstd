// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Statistics of two vectors for `BNMath`: `Covariance` and `Correlation`
//! (bnmath.md, "Descriptive statistics", and its overflow rules),
//! on the corrected two-pass kernel of `VARIANCE`.

use crate::binary64::CompensatedSum;
use crate::sample::Values;

/// The two vectors of a covariance or correlation differ in length; the
/// backends report `VECTOR_LENGTH_MISMATCH`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LengthMismatch;

/// Biased binary64 exponent bounds whose squares and cross-products neither
/// overflow nor underflow for any addressable vector length (`|v| in [2^-250, 2^250]`).
const SAFE_MIN_BIASED_EXPONENT: i32 = 1023 - 250;
const SAFE_MAX_BIASED_EXPONENT: i32 = 1023 + 250;
const MAX_EXACT_SCALE_EXPONENT: i32 = 1022;

/// Exact power-of-two exponent bringing `values` into normal magnitude without
/// rounding, or `0` when all values already sit in `[2^-250, 2^250]` (or zero).
pub(crate) fn axis_scale_exponent(values: impl Values) -> i32 {
    let max_abs = values.fold(0.0_f64, |acc, v| acc.max(v.abs()));
    if max_abs == 0.0 || !max_abs.is_finite() {
        return 0;
    }
    let biased = i32::try_from((max_abs.to_bits() >> 52) & 0x7FF).unwrap_or(0);
    if (SAFE_MIN_BIASED_EXPONENT..=SAFE_MAX_BIASED_EXPONENT).contains(&biased) {
        return 0;
    }
    if biased == 0 {
        MAX_EXACT_SCALE_EXPONENT
    } else {
        (1023 - biased).clamp(-MAX_EXACT_SCALE_EXPONENT, MAX_EXACT_SCALE_EXPONENT)
    }
}

/// Restores `value` after scaling `x` by `2^exp_x` and `y` by `2^exp_y`.
pub(crate) fn unscale_product(value: f64, exp_x: i32, exp_y: i32) -> f64 {
    let restore = -(exp_x + exp_y);
    if restore == 0 {
        return value;
    }
    let half = restore / 2;
    let rest = restore - half;
    value * 2f64.powi(half) * 2f64.powi(rest)
}

/// The compensated sums of the corrected two-pass algorithm for `x · scale_x`
/// and `y · scale_y`, with `d = x · scale_x - mean(x · scale_x)` and
/// `e = y · scale_y - mean(y · scale_y)`.
struct CoMoments {
    count: f64,
    deviation_x_sum: f64,
    deviation_y_sum: f64,
    cross_sum: f64,
    square_x_sum: f64,
    square_y_sum: f64,
}

impl CoMoments {
    /// The sums, or `None` when one of them overflows.
    #[allow(clippy::cast_precision_loss)] // n beyond 2^53 values is not addressable
    fn of(x: impl Values, y: impl Values, scale_x: f64, scale_y: f64) -> Option<Self> {
        let count = x.len() as f64;
        let (mean_x, mean_y) = (
            scaled_mean(x.clone(), scale_x, count),
            scaled_mean(y.clone(), scale_y, count),
        );
        if !mean_x.is_finite() || !mean_y.is_finite() {
            return None;
        }
        let mut sums = [(); 5].map(|()| CompensatedSum::new());
        for (x, y) in x.zip(y) {
            let d = x * scale_x - mean_x;
            let e = y * scale_y - mean_y;
            for (sum, term) in sums.iter_mut().zip([d, e, d * e, d * d, e * e]) {
                sum.add(term);
            }
        }
        // In the order of the terms above: Σd, Σe, Σde, Σd², Σe².
        let totals = sums.map(|sum| sum.total());
        totals.iter().all(|sum| sum.is_finite()).then_some(Self {
            count,
            deviation_x_sum: totals[0],
            deviation_y_sum: totals[1],
            cross_sum: totals[2],
            square_x_sum: totals[3],
            square_y_sum: totals[4],
        })
    }

    /// `Σde - Σd · Σe / n`, the co-moment with the error of the means removed.
    fn co_moment(&self) -> f64 {
        self.cross_sum - self.deviation_x_sum * self.deviation_y_sum / self.count
    }

    fn spread_x(&self) -> f64 {
        self.square_x_sum - self.deviation_x_sum * self.deviation_x_sum / self.count
    }

    fn spread_y(&self) -> f64 {
        self.square_y_sum - self.deviation_y_sum * self.deviation_y_sum / self.count
    }
}

/// The mean of `values · scale` over `count`, compensated.
fn scaled_mean(values: impl Values, scale: f64, count: f64) -> f64 {
    let mut sum = CompensatedSum::new();
    for value in values {
        sum.add(value * scale);
    }
    sum.total() / count
}

/// `NAN` unless both vectors hold at least two values, all finite.
fn defined(x: impl Values, y: impl Values) -> bool {
    x.len() >= 2 && x.chain(y).all(f64::is_finite)
}

/// `BNMath.Covariance`, the sample covariance (`n - 1`). An overflow is
/// taken again on scaled values, so the result is the true value, or
/// `±INF` with its sign beyond `MAX`.
///
/// # Errors
///
/// `LengthMismatch` when `x` and `y` differ in length.
///
/// # Panics
///
/// Never: values scaled by `2^-540` cannot overflow the sums.
pub fn covariance(x: &[f64], y: &[f64]) -> Result<f64, LengthMismatch> {
    covariance_values(x.iter().copied(), y.iter().copied())
}

/// [`covariance`] of values read in place.
///
/// # Errors
///
/// `LengthMismatch` when `x` and `y` differ in length.
///
/// # Panics
///
/// Never: values scaled by `2^-540` cannot overflow the sums.
#[allow(
    clippy::expect_used,
    reason = "proved: independently normalized axes keep every product within normal binary64 range"
)]
pub fn covariance_values(x: impl Values, y: impl Values) -> Result<f64, LengthMismatch> {
    if x.len() != y.len() {
        return Err(LengthMismatch);
    }
    if !defined(x.clone(), y.clone()) {
        return Ok(f64::NAN);
    }
    let exp_x = axis_scale_exponent(x.clone());
    let exp_y = axis_scale_exponent(y.clone());
    let moments = CoMoments::of(x, y, 2f64.powi(exp_x), 2f64.powi(exp_y))
        .expect("normalized axes cannot overflow the sums");
    let scaled = moments.co_moment() / (moments.count - 1.0);
    Ok(unscale_product(scaled, exp_x, exp_y))
}

/// `BNMath.Correlation`, Pearson's, held in `[-1, 1]` as R's `cor`. A
/// constant vector gives `NAN`. An overflow is taken again on scaled
/// values, which do not change a correlation.
///
/// # Errors
///
/// `LengthMismatch` when `x` and `y` differ in length.
///
/// # Panics
///
/// Never: values scaled by `2^-540` cannot overflow the sums.
pub fn correlation(x: &[f64], y: &[f64]) -> Result<f64, LengthMismatch> {
    correlation_values(x.iter().copied(), y.iter().copied())
}

/// [`correlation`] of values read in place.
///
/// # Errors
///
/// `LengthMismatch` when `x` and `y` differ in length.
///
/// # Panics
///
/// Never: values scaled by `2^-540` cannot overflow the sums.
#[allow(
    clippy::expect_used,
    reason = "proved: independently normalized axes keep every product within normal binary64 range"
)]
pub fn correlation_values(x: impl Values, y: impl Values) -> Result<f64, LengthMismatch> {
    if x.len() != y.len() {
        return Err(LengthMismatch);
    }
    if !defined(x.clone(), y.clone()) || constant(x.clone()) || constant(y.clone()) {
        return Ok(f64::NAN);
    }
    let exp_x = axis_scale_exponent(x.clone());
    let exp_y = axis_scale_exponent(y.clone());
    let moments = CoMoments::of(x, y, 2f64.powi(exp_x), 2f64.powi(exp_y))
        .expect("normalized axes cannot overflow the sums");
    let (spread_x, spread_y) = (moments.spread_x(), moments.spread_y());
    if spread_x <= 0.0 || spread_y <= 0.0 {
        return Ok(f64::NAN);
    }
    // One square root of the product rounds once less than two; the product
    // is used only while it is a normal number.
    let product = spread_x * spread_y;
    let scale = if product.is_finite() && product >= f64::MIN_POSITIVE {
        product.sqrt()
    } else {
        spread_x.sqrt() * spread_y.sqrt()
    };
    let correlation = moments.co_moment() / scale;
    Ok(correlation.clamp(-1.0, 1.0))
}

/// Whether every value equals the first: the variance is zero.
#[allow(clippy::float_cmp)] // equal values are exactly equal
fn constant(mut values: impl Values) -> bool {
    let Some(first) = values.next() else {
        return true;
    };
    values.all(|value| value == first)
}
