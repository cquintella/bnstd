// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `exp`, `ln`, `erf` and the sums of two `FLOAT`s under them, for Student's
//! t and the activation functions (bnmath.md).
//!
//! Every step is `+`, `−`, `×`, `÷` or a square root. Nothing here calls the
//! platform `libm`, so both backends and every IEEE-754 platform produce the
//! same bits.

#![allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "zero is an exact value and every index and power is small"
)]

use crate::binary64;

/// Odd powers of the artanh series of `ln`. `|z| ≤ 0.172`, and the wide sum
/// keeps terms through `z^61`, below the low word.
const LN_SERIES_TERMS: usize = 32;

/// Terms of `exp` on an argument already reduced to `|r| ≤ ln(2) / 2`.
const EXP_SERIES_TERMS: usize = 25;

/// Taylor terms of `erf` on `[0, 2]`.
const ERF_TAYLOR_TERMS: usize = 40;

/// `erf` is its Taylor series below this argument and `1 − erfc` from it on.
const ERF_TAYLOR_LIMIT: f64 = 2.0;

/// Lentz steps of the `erfc` continued fraction for `x ≥ 2`.
const ERFC_FRACTION_STEPS: i32 = 60;

/// A Lentz step whose factor is this close to 1 has converged.
pub(crate) const FRACTION_TOLERANCE: f64 = 3.0 * f64::EPSILON;

/// `2^27 + 1`. Splits a factor into two `FLOAT`s whose product is exact.
const WIDE_SPLIT: f64 = 134_217_729.0;

/// The fraction treats a denominator this small as this value, so a step
/// cannot divide by zero.
const FRACTION_FLOOR: f64 = 1.0e-300;

/// `exp` at this argument overflows `FLOAT`.
const EXP_OVERFLOW: f64 = 709.782_712_893_384;

/// `exp` at this argument underflows to zero.
const EXP_UNDERFLOW: f64 = -745.133_219_101_941_2;

/// Cody–Waite / fdlibm pair for `ln(2)`. The high word ends in twelve zero
/// bits, so `n * LN_2_HIGH` is exact for every power `exp` uses, and the
/// sum of the pair is `ln(2)` past double precision.
const LN_2_HIGH: f64 = f64::from_bits(0x3fe6_2e42_fee0_0000);
const LN_2_LOW: f64 = f64::from_bits(0x3dea_39ef_3579_3c76);

/// `1 / ln(2)`, used only to choose the integer power in `exp`.
const INV_LN_2: f64 = std::f64::consts::LOG2_E;

pub(crate) fn pi() -> f64 {
    std::f64::consts::PI
}

/// A sum `high + low`. The low word holds bits a single `FLOAT` drops.
/// Subtracting `ln Γ` values needs those bits; a rounded `ln Γ` is not
/// enough for one unit in the last place of the beta.
#[derive(Clone, Copy)]
pub(crate) struct Wide {
    pub(crate) high: f64,
    pub(crate) low: f64,
}

pub(crate) fn wide(high: f64) -> Wide {
    Wide { high, low: 0.0 }
}

pub(crate) fn two_sum(left: f64, right: f64) -> Wide {
    let sum = left + right;
    let virtual_right = sum - left;
    let virtual_left = sum - virtual_right;
    Wide {
        high: sum,
        low: (left - virtual_left) + (right - virtual_right),
    }
}

fn split_factor(value: f64) -> (f64, f64) {
    let scaled = value * WIDE_SPLIT;
    let high = scaled - (scaled - value);
    (high, value - high)
}

pub(crate) fn exact_product(left: f64, right: f64) -> Wide {
    let product = left * right;
    if !product.is_finite() {
        return wide(product);
    }
    let (left_high, left_low) = split_factor(left);
    let (right_high, right_low) = split_factor(right);
    let error = left_high * right_high - product
        + left_high * right_low
        + left_low * right_high
        + left_low * right_low;
    Wide {
        high: product,
        low: error,
    }
}

pub(crate) fn add_wide(left: Wide, right: Wide) -> Wide {
    let sum = two_sum(left.high, right.high);
    let extra = two_sum(left.low, right.low);
    let merged = two_sum(sum.high, sum.low + extra.high);
    two_sum(merged.high, merged.low + extra.low)
}

pub(crate) fn sub_wide(left: Wide, right: Wide) -> Wide {
    add_wide(
        left,
        Wide {
            high: -right.high,
            low: -right.low,
        },
    )
}

pub(crate) fn mul_f64(value: Wide, factor: f64) -> Wide {
    let product = exact_product(value.high, factor);
    two_sum(product.high, product.low + value.low * factor)
}

pub(crate) fn div_f64(value: Wide, divisor: f64) -> Wide {
    let quotient = value.high / divisor;
    let residual = sub_wide(value, mul_f64(wide(quotient), divisor));
    two_sum(quotient, residual.high / divisor + residual.low / divisor)
}

pub(crate) fn mul_wide(left: Wide, right: Wide) -> Wide {
    let product = exact_product(left.high, right.high);
    two_sum(
        product.high,
        product.low + (left.high * right.low + left.low * right.high),
    )
}

pub(crate) fn rounded(value: Wide) -> f64 {
    two_sum(value.high, value.low).high
}

/// `ln`, reduced to the artanh series on `(√2 / 2, √2]`.
pub(crate) fn ln(value: f64) -> f64 {
    if value.is_nan() || value < 0.0 {
        return f64::NAN;
    }
    if value == 0.0 {
        return f64::NEG_INFINITY;
    }
    if value.is_infinite() {
        return f64::INFINITY;
    }
    rounded(ln_wide(wide(value)))
}

/// `ln(value)` with a low word. `value.high` is positive and finite.
pub(crate) fn ln_wide(value: Wide) -> Wide {
    let main = ln_reduced(value.high);
    if value.low == 0.0 {
        return main;
    }
    let slope = value.low / value.high;
    add_wide(
        main,
        Wide {
            high: slope,
            low: -0.5 * slope * slope,
        },
    )
}

pub(crate) fn ln_reduced(value: f64) -> Wide {
    let (mut magnitude, mut exponent) = binary64::decompose(value);
    if magnitude > std::f64::consts::SQRT_2 {
        magnitude *= 0.5;
        exponent += 1;
    }
    // `magnitude` is in `(1/√2, √2]`, so both factors are exact.
    let ratio = div_f64(wide(magnitude - 1.0), magnitude + 1.0);
    let square = mul_wide(ratio, ratio);
    let mut power = ratio;
    let mut sum = ratio;
    for term in 1..LN_SERIES_TERMS {
        power = mul_wide(power, square);
        sum = add_wide(sum, div_f64(power, (2 * term + 1) as f64));
    }
    let doubled = mul_f64(sum, 2.0);
    let power = exponent as f64;
    let scaled_ln2 = add_wide(wide(power * LN_2_HIGH), mul_f64(wide(LN_2_LOW), power));
    add_wide(doubled, scaled_ln2)
}

/// `exp`, reduced by the Cody–Waite split of `ln(2)`.
pub(crate) fn exp(value: f64) -> f64 {
    rounded(exp_wide(wide(value)))
}

pub(crate) fn exp_wide(value: Wide) -> Wide {
    if value.high.is_nan() {
        return wide(value.high);
    }
    if value.high > EXP_OVERFLOW {
        return wide(f64::INFINITY);
    }
    if value.high < EXP_UNDERFLOW {
        return wide(0.0);
    }
    let power = (value.high * INV_LN_2).round_ties_even();
    let scaled_ln2 = add_wide(wide(power * LN_2_HIGH), mul_f64(wide(LN_2_LOW), power));
    let reduced = sub_wide(value, scaled_ln2);
    let mut term = wide(1.0);
    let mut sum = term;
    for index in 1..EXP_SERIES_TERMS {
        term = div_f64(mul_wide(term, reduced), index as f64);
        sum = add_wide(sum, term);
    }
    scale_wide(sum, power as i64)
}

fn scale_wide(value: Wide, power: i64) -> Wide {
    two_sum(scale_pow2(value.high, power), scale_pow2(value.low, power))
}

/// `value · 2^power`, rounded once below the normal range.
fn scale_pow2(value: f64, power: i64) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    let (magnitude, own_power) = binary64::decompose(value.abs());
    binary64::compose(magnitude, own_power + power).copysign(value)
}

pub(crate) fn guarded_denominator(value: f64) -> f64 {
    if value.abs() < FRACTION_FLOOR {
        FRACTION_FLOOR.copysign(value)
    } else {
        value
    }
}

/// `erf` by Taylor on `[0, 2]` and the complementary continued fraction
/// beyond that.
pub(crate) fn erf(value: f64) -> f64 {
    if value < 0.0 {
        return -erf(-value);
    }
    if value.is_infinite() {
        return 1.0;
    }
    if value < ERF_TAYLOR_LIMIT {
        let square = value * value;
        let mut term = value;
        let mut sum = 0.0;
        for index in 0..ERF_TAYLOR_TERMS {
            sum += term / (2 * index + 1) as f64;
            term *= -square / (index + 1) as f64;
        }
        return sum * 2.0 / pi().sqrt();
    }
    1.0 - erfc_large(value)
}

/// `erfc` for `x ≥ 2`: `exp(-x²) / (x √π)` times Lentz's fraction
/// `1/(1 + v/(1 + 2v/(1 + …)))`, `v = 1/(2x²)`.
fn erfc_large(value: f64) -> f64 {
    let reciprocal_square = 0.5 / (value * value);
    let mut convergent = 1.0;
    let mut denominator = 0.0;
    let mut approximant = 1.0;
    for index in 1..ERFC_FRACTION_STEPS {
        let coefficient = f64::from(index) * reciprocal_square;
        denominator = guarded_denominator(1.0 + coefficient * denominator);
        convergent = guarded_denominator(1.0 + coefficient / convergent);
        denominator = 1.0 / denominator;
        let delta = denominator * convergent;
        approximant *= delta;
        if (delta - 1.0).abs() < FRACTION_TOLERANCE {
            break;
        }
    }
    exp(-value * value) / (value * pi().sqrt()) * (1.0 / approximant)
}

/// `1 − erf` for `x ≥ 0`, without the cancellation beyond 2.
pub(crate) fn erfc(value: f64) -> f64 {
    if value < ERF_TAYLOR_LIMIT {
        1.0 - erf(value)
    } else {
        erfc_large(value)
    }
}

/// The quotient of two sums; one correction step after the high words.
pub(crate) fn div_wide(value: Wide, divisor: Wide) -> Wide {
    let quotient = value.high / divisor.high;
    let residual = sub_wide(value, mul_f64(divisor, quotient));
    two_sum(quotient, residual.high / divisor.high)
}
