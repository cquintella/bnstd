// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNMath.Norm`, `CosineSimilarity` and `EuclideanDistance` (bnmath.md,
//! "Vectors of an embedding"). A vector is scaled by an exact power of two
//! before its squares are summed, so no square overflows or is lost.

use crate::association::{LengthMismatch, axis_scale_exponent, unscale_product};
use crate::binary64::CompensatedSum;
use crate::sample::Values;

/// The square root of the sum of the squares. An empty vector is `0.0`. Any
/// `NAN` is `NAN`; otherwise an infinity is `INF`.
#[must_use]
pub fn norm_values(values: impl Values) -> f64 {
    let mut infinite = false;
    for value in values.clone() {
        if value.is_nan() {
            return f64::NAN;
        }
        infinite |= value.is_infinite();
    }
    if infinite {
        return f64::INFINITY;
    }
    let exponent = axis_scale_exponent(values.clone());
    unscale_product(scaled_norm(values, 2f64.powi(exponent)), exponent, 0)
}

/// The norm of finite `values · scale`; `+0.0` when every one is zero.
fn scaled_norm(values: impl Values, scale: f64) -> f64 {
    let mut squares = CompensatedSum::new();
    for value in values {
        let scaled = value * scale;
        squares.add(scaled * scaled);
    }
    squares.total().sqrt().abs()
}

/// The cosine of the angle between two vectors, in `[-1, 1]`. `NAN` when a
/// vector is zero or empty, or has a `NAN` or an infinity.
///
/// # Errors
///
/// `LengthMismatch` when the vectors have different lengths.
pub fn cosine_similarity_values(
    left: impl Values,
    right: impl Values,
) -> Result<f64, LengthMismatch> {
    if left.len() != right.len() {
        return Err(LengthMismatch);
    }
    if !left.clone().chain(right.clone()).all(f64::is_finite) {
        return Ok(f64::NAN);
    }
    let left_scale = 2f64.powi(axis_scale_exponent(left.clone()));
    let right_scale = 2f64.powi(axis_scale_exponent(right.clone()));
    let norms = scaled_norm(left.clone(), left_scale) * scaled_norm(right.clone(), right_scale);
    if norms == 0.0 {
        return Ok(f64::NAN);
    }
    let mut products = CompensatedSum::new();
    for (left, right) in left.zip(right) {
        products.add((left * left_scale) * (right * right_scale));
    }
    // Rounding alone can pass 1 by a unit in the last place.
    Ok((products.total() / norms).clamp(-1.0, 1.0))
}

/// The norm of the differences. Infinities of the same sign at one position
/// differ by `NAN`.
///
/// # Errors
///
/// `LengthMismatch` when the vectors have different lengths.
pub fn euclidean_distance_values(
    left: impl Values,
    right: impl Values,
) -> Result<f64, LengthMismatch> {
    if left.len() != right.len() {
        return Err(LengthMismatch);
    }
    Ok(norm_values(
        left.zip(right).map(|(left, right)| left - right),
    ))
}
