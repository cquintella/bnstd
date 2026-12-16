// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The reductions read their values in place and sort order statistics in
//! the element's own type. This suite proves both give, bit for bit, what
//! bnmath.md defines on values converted to `FLOAT` element by element:
//!
//! 1. every statistic of typed elements equals the same statistic of their
//!    `FLOAT` conversions;
//! 2. every order statistic equals a naive reference written from the
//!    specification text: convert, sort with `total_cmp`, index.
//!
//! Exhaustive for `BYTE` and `INT8` up to two elements, over boundary
//! alphabets up to three, and over seeded random vectors of every element
//! type.

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_lossless,
    reason = "test oracle: exact comparison and deliberate conversions"
)]

use bn_core_math::{Element, Reduction, Statistic, quantile_elements, reduce_elements};

const EVERY_STATISTIC: [Statistic; 14] = [
    Statistic::Mean,
    Statistic::Median,
    Statistic::Quartile1,
    Statistic::Quartile3,
    Statistic::Range,
    Statistic::Stdev,
    Statistic::Variance,
    Statistic::Mode,
    Statistic::PopulationVariance,
    Statistic::PopulationStdev,
    Statistic::Skewness,
    Statistic::Kurtosis,
    Statistic::PopulationSkewness,
    Statistic::PopulationKurtosis,
];

/// The probabilities a `Quantile` is checked at: the ends, the hinges and
/// values between order statistics.
const PROBABILITIES: [f64; 7] = [0.0, 0.1, 0.25, 0.29, 0.5, 0.75, 1.0];

/// Two results are the same `FLOAT` bit for bit, or both `NAN`, or both `NA`.
fn same(left: Reduction, right: Reduction) -> bool {
    match (left, right) {
        (Reduction::Na, Reduction::Na) => true,
        (Reduction::Float(left), Reduction::Float(right)) => same_float(left, right),
        _ => false,
    }
}

fn same_float(left: f64, right: f64) -> bool {
    (left.is_nan() && right.is_nan()) || left.to_bits() == right.to_bits()
}

/// The specification's definitions of the order statistics, written
/// directly: convert to `FLOAT`, sort a copy with `total_cmp`, index.
mod reference {
    use super::Reduction;

    pub(super) fn sorted(values: &[f64]) -> Vec<f64> {
        let mut copy = values.to_vec();
        copy.sort_by(f64::total_cmp);
        copy
    }

    pub(super) fn median(sorted: &[f64]) -> f64 {
        let n = sorted.len();
        if n == 0 {
            f64::NAN
        } else if n % 2 == 1 {
            sorted[n / 2]
        } else {
            sorted[n / 2 - 1].midpoint(sorted[n / 2])
        }
    }

    pub(super) fn lower_hinge(sorted: &[f64]) -> f64 {
        if sorted.len() < 2 {
            f64::NAN
        } else {
            median(&sorted[..sorted.len() / 2])
        }
    }

    pub(super) fn upper_hinge(sorted: &[f64]) -> f64 {
        if sorted.len() < 2 {
            f64::NAN
        } else {
            median(&sorted[sorted.len().div_ceil(2)..])
        }
    }

    /// The unique most frequent value by `FLOAT` `==`, counted pairwise.
    pub(super) fn mode(values: &[f64]) -> Reduction {
        let count = |value: f64| values.iter().filter(|other| **other == value).count();
        let Some(best) = values.iter().map(|value| count(*value)).max() else {
            return Reduction::Na;
        };
        let mut winners = values
            .iter()
            .copied()
            .filter(|value| count(*value) == best)
            .collect::<Vec<_>>();
        winners.sort_by(f64::total_cmp);
        winners.dedup_by(|left, right| left == right);
        match winners.as_slice() {
            [only] => Reduction::Float(
                sorted(
                    &values
                        .iter()
                        .copied()
                        .filter(|value| value == only)
                        .collect::<Vec<_>>(),
                )[0],
            ),
            _ => Reduction::Na,
        }
    }

    /// R type 7, as bnmath.md states it.
    pub(super) fn quantile(sorted: &[f64], p: f64) -> f64 {
        if sorted.is_empty() || !(0.0..=1.0).contains(&p) {
            return f64::NAN;
        }
        let index = 1.0 + (sorted.len() - 1) as f64 * p;
        let (lower, upper) = (index.floor() as usize, index.ceil() as usize);
        let (low, high) = (sorted[lower - 1], sorted[upper - 1]);
        if index > lower as f64 && high != low {
            let weight = index - lower as f64;
            (1.0 - weight) * low + weight * high
        } else {
            low
        }
    }
}

/// Checks one vector of typed elements against both oracles.
fn check<T: Element + std::fmt::Debug>(values: &[T]) {
    let floats = values.iter().map(|value| value.widen()).collect::<Vec<_>>();
    let has_nan = floats.iter().any(|value| value.is_nan());
    let sorted = reference::sorted(&floats);
    for statistic in EVERY_STATISTIC {
        let typed = reduce_elements(statistic, values.iter().copied()).expect("typed copy");
        let widened = reduce_elements(statistic, floats.iter().copied()).expect("float copy");
        assert!(
            same(typed, widened),
            "{statistic:?} {values:?}: typed {typed:?}, widened {widened:?}"
        );
        if has_nan {
            assert!(
                matches!(typed, Reduction::Float(value) if value.is_nan()),
                "{statistic:?} {values:?}: NAN propagates"
            );
            continue;
        }
        let expected = match statistic {
            Statistic::Median => Reduction::Float(reference::median(&sorted)),
            Statistic::Quartile1 => Reduction::Float(reference::lower_hinge(&sorted)),
            Statistic::Quartile3 => Reduction::Float(reference::upper_hinge(&sorted)),
            Statistic::Mode => reference::mode(&floats),
            _ => continue,
        };
        assert!(
            same(typed, expected),
            "{statistic:?} {values:?}: {typed:?}, reference {expected:?}"
        );
    }
    for p in PROBABILITIES {
        let typed = quantile_elements(values.iter().copied(), p).expect("typed copy");
        let expected = if has_nan {
            f64::NAN
        } else {
            reference::quantile(&sorted, p)
        };
        assert!(
            same_float(typed, expected),
            "Quantile {p} {values:?}: {typed}, reference {expected}"
        );
    }
}

#[test]
fn every_byte_and_int8_vector_of_up_to_two_elements_matches_the_oracles() {
    check::<u8>(&[]);
    for first in u8::MIN..=u8::MAX {
        check(&[first]);
        check(&[first as i8]);
        for second in u8::MIN..=u8::MAX {
            check(&[first, second]);
            check(&[first as i8, second as i8]);
        }
    }
}

/// Every vector of up to three elements over `alphabet`.
fn every_triple<T: Element + std::fmt::Debug>(alphabet: &[T]) {
    for a in alphabet {
        for b in alphabet {
            check(&[*a, *b]);
            for c in alphabet {
                check(&[*a, *b, *c]);
            }
        }
    }
}

#[test]
fn boundary_alphabets_of_every_element_type_match_the_oracles() {
    every_triple(&[0_u8, 1, 2, 127, 128, 254, 255]);
    every_triple(&[i8::MIN, -1, 0, 1, i8::MAX]);
    every_triple(&[i16::MIN, -1, 0, 1, i16::MAX]);
    every_triple(&[0_u16, 1, u16::MAX - 1, u16::MAX]);
    every_triple(&[i32::MIN, -1, 0, 1, i32::MAX]);
    every_triple(&[0_u32, 1, u32::MAX]);
    // Above 2^53 distinct integers convert to the same FLOAT: MODE counts
    // FLOAT equality, so they are one run.
    every_triple(&[
        i64::MIN,
        -1,
        0,
        (1 << 53) + 1,
        1 << 53,
        i64::MAX - 1,
        i64::MAX,
    ]);
    every_triple(&[0_u64, 1, (1 << 53) + 1, 1 << 53, u64::MAX - 1, u64::MAX]);
    every_triple(&[
        f32::NEG_INFINITY,
        f32::MIN,
        -0.0,
        0.0,
        f32::MIN_POSITIVE / 2.0,
        1.5,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
    ]);
    every_triple(&[
        f64::NEG_INFINITY,
        f64::MIN,
        -0.0,
        0.0,
        f64::MIN_POSITIVE / 2.0,
        1.5,
        f64::MAX,
        f64::INFINITY,
        f64::NAN,
    ]);
}

/// xorshift64*, seeded: reproducible vectors without a dependency.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// A value from a small range most of the time, so a mode often exists,
    /// otherwise any bit pattern.
    fn bits(&mut self) -> u64 {
        let raw = self.next();
        if raw.is_multiple_of(4) { raw } else { raw % 7 }
    }
}

#[test]
fn seeded_random_vectors_of_every_element_type_match_the_oracles() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..400 {
        let length = (random.next() % 40) as usize;
        let bits = (0..length).map(|_| random.bits()).collect::<Vec<_>>();
        check(&bits.iter().map(|bits| *bits as u8).collect::<Vec<_>>());
        check(&bits.iter().map(|bits| *bits as i8).collect::<Vec<_>>());
        check(&bits.iter().map(|bits| *bits as i16).collect::<Vec<_>>());
        check(&bits.iter().map(|bits| *bits as u16).collect::<Vec<_>>());
        check(&bits.iter().map(|bits| *bits as i32).collect::<Vec<_>>());
        check(&bits.iter().map(|bits| *bits as u32).collect::<Vec<_>>());
        check(&bits.iter().map(|bits| *bits as i64).collect::<Vec<_>>());
        check(&bits.clone());
        check(
            &bits
                .iter()
                .map(|bits| f32::from_bits(*bits as u32))
                .collect::<Vec<_>>(),
        );
        check(
            &bits
                .iter()
                .map(|bits| f64::from_bits(*bits))
                .collect::<Vec<_>>(),
        );
    }
}
