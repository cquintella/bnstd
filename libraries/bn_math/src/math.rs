// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#[must_use]
pub fn parse_val(text: &str) -> f64 {
    bn_core_text::parse_val(text)
}

pub(crate) fn tohour(milliseconds: i64) -> i32 {
    bn_core_math::tohour(milliseconds)
}

pub(crate) fn toweekday(milliseconds: i64) -> i32 {
    bn_core_math::toweekday(milliseconds)
}

#[must_use]
pub fn fsign(value: f64) -> f64 {
    bn_core_math::fsign(value)
}

#[must_use]
pub fn fmin(left: f64, right: f64) -> f64 {
    bn_core_math::fmin(left, right)
}

#[must_use]
pub fn fmax(left: f64, right: f64) -> f64 {
    bn_core_math::fmax(left, right)
}

#[must_use]
pub fn round_ties_even(value: f64, digits: f64) -> f64 {
    bn_core_math::round_ties_even(value, digits)
}
