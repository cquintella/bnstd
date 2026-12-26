// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNMath.Tanh`, `Sigmoid`, `Erf` and `Gelu` (bnmath.md, "Activation
//! functions"), with the same bits on every platform.

use crate::elementary::{add_wide, div_wide, erf, erfc, exp_wide, rounded, sub_wide, wide};

/// Below this magnitude `tanh x` rounds to `x`: the next term is `x³ / 3`.
const TANH_IDENTITY: f64 = 1.0e-8;

/// From this magnitude `tanh x` rounds to `±1`.
const TANH_ONE: f64 = 20.0;

/// The hyperbolic tangent, `(e^2x − 1) / (e^2x + 1)`. Keeps the sign of zero.
#[must_use]
pub fn tanh(value: f64) -> f64 {
    let magnitude = value.abs();
    if value.is_nan() || magnitude < TANH_IDENTITY {
        return value;
    }
    if magnitude >= TANH_ONE {
        return 1.0_f64.copysign(value);
    }
    let power = exp_wide(wide(2.0 * magnitude));
    let one = wide(1.0);
    rounded(div_wide(sub_wide(power, one), add_wide(power, one))).copysign(value)
}

/// The logistic function, `1 / (1 + e^−x)`.
#[must_use]
pub fn sigmoid(value: f64) -> f64 {
    // The power of a magnitude is at most 1, so nothing overflows.
    let power = exp_wide(wide(-value.abs()));
    let below = div_wide(power, add_wide(wide(1.0), power));
    rounded(if value > 0.0 {
        sub_wide(wide(1.0), below)
    } else {
        below
    })
}

/// The error function. Keeps the sign of zero.
#[must_use]
pub fn error_function(value: f64) -> f64 {
    if value == 0.0 { value } else { erf(value) }
}

/// `x · (1 + erf(x / √2)) / 2`, the Gaussian error linear unit. A negative
/// `x` uses the equal `x · erfc(−x / √2) / 2`, which does not cancel.
#[must_use]
pub fn gelu(value: f64) -> f64 {
    if value == f64::NEG_INFINITY {
        return -0.0;
    }
    let argument = value / std::f64::consts::SQRT_2;
    let weight = if value < 0.0 {
        erfc(-argument)
    } else {
        1.0 + erf(argument)
    };
    value * (0.5 * weight)
}
