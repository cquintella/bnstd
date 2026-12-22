// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Statistical and vector reductions for `BNMath`.

use crate::binary64::CompensatedSum;
use crate::sample::{AllocationFailed, Element, Sorted, Values};
use crate::shape::{self, Estimator};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reduction {
    Float(f64),
    Na,
}

/// A descriptive statistic of `BNMath` (bnmath.md, "Descriptive statistics"),
/// named by its `BNMath` member. The native ABI passes it as a code from
/// `bn_types::numeric_abi`, which the runtime turns back into a name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Statistic {
    Mean,
    Median,
    Quartile1,
    Quartile3,
    Range,
    Stdev,
    Variance,
    Mode,
    PopulationVariance,
    PopulationStdev,
    Skewness,
    Kurtosis,
    PopulationSkewness,
    PopulationKurtosis,
}

impl Statistic {
    const ALL: [Self; 14] = [
        Self::Mean,
        Self::Median,
        Self::Quartile1,
        Self::Quartile3,
        Self::Range,
        Self::Stdev,
        Self::Variance,
        Self::Mode,
        Self::PopulationVariance,
        Self::PopulationStdev,
        Self::Skewness,
        Self::Kurtosis,
        Self::PopulationSkewness,
        Self::PopulationKurtosis,
    ];

    /// The `BNMath` member name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Mean => "MEAN",
            Self::Median => "MEDIAN",
            Self::Quartile1 => "QUARTILE1",
            Self::Quartile3 => "QUARTILE3",
            Self::Range => "RANGE",
            Self::Stdev => "STDEV",
            Self::Variance => "VARIANCE",
            Self::Mode => "MODE",
            Self::PopulationVariance => "PVariance",
            Self::PopulationStdev => "PStdev",
            Self::Skewness => "Skewness",
            Self::Kurtosis => "Kurtosis",
            Self::PopulationSkewness => "PSkewness",
            Self::PopulationKurtosis => "PKurtosis",
        }
    }

    /// The statistic a `BNMath` member name denotes.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|statistic| statistic.name() == name)
    }
}

#[must_use]
pub fn vmin_i32(values: &[i32]) -> Option<i32> {
    values.iter().copied().min()
}

#[must_use]
pub fn vmax_i32(values: &[i32]) -> Option<i32> {
    values.iter().copied().max()
}

#[must_use]
pub fn vmin_f64(values: &[f64]) -> Option<f64> {
    vmin_values(values.iter().copied())
}

#[must_use]
pub fn vmax_f64(values: &[f64]) -> Option<f64> {
    vmax_values(values.iter().copied())
}

/// The least `FLOAT` value, `NAN` when any value is `NAN`; `None` when
/// empty.
#[must_use]
pub fn vmin_values(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.reduce(|left, right| {
        if left.is_nan() || right.is_nan() {
            f64::NAN
        } else {
            left.min(right)
        }
    })
}

/// The greatest `FLOAT` value, `NAN` when any value is `NAN`; `None` when
/// empty.
#[must_use]
pub fn vmax_values(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.reduce(|left, right| {
        if left.is_nan() || right.is_nan() {
            f64::NAN
        } else {
            left.max(right)
        }
    })
}

/// One statistic of `INTEGER` values.
///
/// # Errors
///
/// `AllocationFailed` when an order statistic cannot copy the values.
pub fn reduce(statistic: Statistic, values: &[i32]) -> Result<Reduction, AllocationFailed> {
    reduce_elements(statistic, values.iter().copied())
}

/// One statistic of `FLOAT` values.
///
/// # Errors
///
/// `AllocationFailed` when an order statistic cannot copy the values.
pub fn reduce_f64(statistic: Statistic, values: &[f64]) -> Result<Reduction, AllocationFailed> {
    reduce_elements(statistic, values.iter().copied())
}

/// One statistic of the elements `values` yields in index order, read in
/// place. Any `NAN` gives `NAN` before anything is allocated. `MEAN`,
/// `VARIANCE`, `STDEV`, `RANGE` and the shape statistics walk the values
/// without a copy; the order statistics sort one copy, in the element's own
/// type (bnmath.md, "Order, summation and overflow").
///
/// # Errors
///
/// `AllocationFailed` when an order statistic cannot copy the values.
pub fn reduce_elements<T, I>(statistic: Statistic, values: I) -> Result<Reduction, AllocationFailed>
where
    T: Element,
    I: Iterator<Item = T> + Clone + ExactSizeIterator,
{
    let floats = values.clone().map(T::widen);
    if floats.clone().any(f64::is_nan) {
        return Ok(Reduction::Float(f64::NAN));
    }
    Ok(match statistic {
        Statistic::Mean => Reduction::Float(mean(floats)),
        Statistic::Variance => Reduction::Float(variance(floats, SAMPLE_CORRECTION)),
        Statistic::Stdev => Reduction::Float(variance(floats, SAMPLE_CORRECTION).sqrt()),
        Statistic::PopulationVariance => Reduction::Float(variance(floats, POPULATION_CORRECTION)),
        Statistic::PopulationStdev => {
            Reduction::Float(variance(floats, POPULATION_CORRECTION).sqrt())
        }
        Statistic::Skewness => Reduction::Float(shape::skewness(floats, Estimator::Sample)),
        Statistic::Kurtosis => Reduction::Float(shape::kurtosis(floats, Estimator::Sample)),
        Statistic::PopulationSkewness => {
            Reduction::Float(shape::skewness(floats, Estimator::Population))
        }
        Statistic::PopulationKurtosis => {
            Reduction::Float(shape::kurtosis(floats, Estimator::Population))
        }
        Statistic::Range => Reduction::Float(range(floats)),
        Statistic::Median => Reduction::Float(median_of_elements(values)?),
        Statistic::Quartile1 => Reduction::Float(lower_hinge_of_elements(values)?),
        Statistic::Quartile3 => Reduction::Float(upper_hinge_of_elements(values)?),
        Statistic::Mode => mode_of_elements(values)?,
    })
}

/// In one pass: infinities decide first (`INF` with `-INF` is `NAN`);
/// otherwise the compensated sum of the finite values over `n`.
#[allow(clippy::cast_precision_loss)] // n beyond 2^53 values is not addressable
#[allow(clippy::float_cmp)] // an infinity is one exact value
fn mean(values: impl Values) -> f64 {
    let count = values.len();
    if count == 0 {
        return f64::NAN;
    }
    let mut sum = CompensatedSum::new();
    let (mut positive_infinity, mut negative_infinity) = (false, false);
    for value in values {
        if value == f64::INFINITY {
            positive_infinity = true;
        } else if value == f64::NEG_INFINITY {
            negative_infinity = true;
        } else {
            sum.add(value);
        }
    }
    match (positive_infinity, negative_infinity) {
        (true, true) => f64::NAN,
        (true, false) => f64::INFINITY,
        (false, true) => f64::NEG_INFINITY,
        (false, false) => sum.total() / count as f64,
    }
}

/// Bessel's correction of the sample variance and standard deviation: the
/// divisor is `n - 1`.
const SAMPLE_CORRECTION: usize = 1;

/// The population variance and standard deviation divide by `n`.
const POPULATION_CORRECTION: usize = 0;

/// The variance with divisor `n - correction`: `NAN` unless `n` exceeds
/// `correction`, or with an infinite value; otherwise the corrected
/// two-pass algorithm, and `INF` when any of its sums overflows, as `MEAN`
/// (bnmath.md, "Order, summation and overflow").
fn variance(values: impl Values, correction: usize) -> f64 {
    if values.len() <= correction || values.clone().any(f64::is_infinite) {
        return f64::NAN;
    }
    corrected_two_pass(values, correction).unwrap_or(f64::INFINITY)
}

/// The corrected two-pass variance: with `d = x - mean`,
/// `(Σd² - (Σd)² / n) / (n - correction)`, every sum compensated. The
/// `(Σd)²` term removes the error of the mean. `None` when an intermediate
/// value overflows.
#[allow(clippy::cast_precision_loss)] // n beyond 2^53 values is not addressable
fn corrected_two_pass(values: impl Values, correction: usize) -> Option<f64> {
    // Chan, Golub and LeVeque, "Algorithms for computing the sample
    // variance", The American Statistician 37 (1983).
    let length = values.len();
    let count = length as f64;
    let mut sum = CompensatedSum::new();
    for value in values.clone() {
        sum.add(value);
    }
    let mean = sum.total() / count;
    if !mean.is_finite() {
        return None;
    }
    let mut squares = CompensatedSum::new();
    let mut deviations = CompensatedSum::new();
    for value in values {
        let deviation = value - mean;
        squares.add(deviation * deviation);
        deviations.add(deviation);
    }
    let (squares, deviations) = (squares.total(), deviations.total());
    let deviation_correction = deviations * deviations / count;
    let divisor = (length - correction) as f64;
    (squares.is_finite() && deviation_correction.is_finite())
        .then(|| (squares - deviation_correction) / divisor)
}

/// `MAX - MIN` in one pass, ordered as the sort is (`-0.0` below `0.0`);
/// `NAN` when empty.
fn range(mut values: impl Values) -> f64 {
    let Some(first) = values.next() else {
        return f64::NAN;
    };
    let (minimum, maximum) = values.fold((first, first), |(minimum, maximum), value| {
        (
            if value.total_cmp(&minimum).is_lt() {
                value
            } else {
                minimum
            },
            if value.total_cmp(&maximum).is_gt() {
                value
            } else {
                maximum
            },
        )
    });
    maximum - minimum
}

/// Minimum vector length where a 256-bucket stack histogram beats selection or
/// sort for 8-bit integer domains.
const HISTOGRAM_8_THRESHOLD: usize = 128;

/// Minimum vector length where a 65,536-bucket histogram beats selection/sort
/// for 16-bit integer domains.
const HISTOGRAM_16_THRESHOLD: usize = 16_384;

/// Selects the ordered elements at `low_index` and `high_index` (where
/// `high_index == low_index` or `high_index == low_index + 1`) from an
/// unsorted copy in O(n) time via `select_nth_unstable_by`.
fn select_adjacent<T: Element>(
    values: impl ExactSizeIterator<Item = T>,
    low_index: usize,
    high_index: usize,
) -> Result<(f64, f64), AllocationFailed> {
    if T::HISTOGRAM_BUCKETS == Some(256) && values.len() >= HISTOGRAM_8_THRESHOLD {
        let mut counts = [0usize; 256];
        for value in values {
            counts[value.to_bucket()] += 1;
        }
        return Ok(histogram_select_pair::<T>(&counts, low_index, high_index));
    }
    if T::HISTOGRAM_BUCKETS == Some(65_536) && values.len() >= HISTOGRAM_16_THRESHOLD {
        let mut counts = Vec::new();
        counts
            .try_reserve_exact(65_536)
            .map_err(|_| AllocationFailed)?;
        counts.resize(65_536, 0usize);
        for value in values {
            counts[value.to_bucket()] += 1;
        }
        return Ok(histogram_select_pair::<T>(&counts, low_index, high_index));
    }
    let mut copy = Sorted::copy_unsorted(values)?;
    let (left, pivot, _) = copy.select_nth_unstable_by(high_index, T::order);
    let high = pivot.widen();
    if low_index == high_index {
        return Ok((high, high));
    }
    let low = left
        .iter()
        .copied()
        .reduce(|a, b| if T::order(&a, &b).is_gt() { a } else { b })
        .map_or(high, T::widen);
    Ok((low, high))
}

fn histogram_select_pair<T: Element>(
    counts: &[usize],
    low_index: usize,
    high_index: usize,
) -> (f64, f64) {
    let mut seen = 0usize;
    let mut low = None;
    for (bucket, &count) in counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let next_seen = seen + count;
        if low.is_none() && low_index < next_seen {
            low = Some(T::from_bucket(bucket));
        }
        if high_index < next_seen {
            let high = T::from_bucket(bucket);
            return (low.unwrap_or(high), high);
        }
        seen = next_seen;
    }
    (f64::NAN, f64::NAN)
}

fn histogram_mode<T: Element>(counts: &[usize]) -> Reduction {
    let mut best: Option<(usize, usize)> = None;
    let mut tie = false;
    for (bucket, &count) in counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        match best {
            Some((_, best_count)) if count == best_count => tie = true,
            Some((_, best_count)) if count < best_count => {}
            _ => {
                best = Some((bucket, count));
                tie = false;
            }
        }
    }
    match best {
        Some((bucket, _)) if !tie => Reduction::Float(T::from_bucket(bucket)),
        _ => Reduction::Na,
    }
}

fn median_in_range<T: Element>(
    values: impl ExactSizeIterator<Item = T>,
    start: usize,
    length: usize,
) -> Result<f64, AllocationFailed> {
    if length == 0 {
        return Ok(f64::NAN);
    }
    let middle = start + length / 2;
    if length % 2 == 1 {
        let (mid, _) = select_adjacent(values, middle, middle)?;
        Ok(mid)
    } else {
        let (low, high) = select_adjacent(values, middle - 1, middle)?;
        Ok(low.midpoint(high))
    }
}

fn median_of_elements<T: Element>(
    values: impl ExactSizeIterator<Item = T>,
) -> Result<f64, AllocationFailed> {
    let length = values.len();
    median_in_range(values, 0, length)
}

/// `QUARTILE1`, Tukey's lower hinge: the median of the lower half, which
/// leaves out the overall median when `n` is odd; `NAN` below two values.
fn lower_hinge_of_elements<T: Element>(
    values: impl ExactSizeIterator<Item = T>,
) -> Result<f64, AllocationFailed> {
    let length = values.len();
    if length < 2 {
        return Ok(f64::NAN);
    }
    median_in_range(values, 0, length / 2)
}

/// `QUARTILE3`, Tukey's upper hinge; `NAN` below two values.
fn upper_hinge_of_elements<T: Element>(
    values: impl ExactSizeIterator<Item = T>,
) -> Result<f64, AllocationFailed> {
    let length = values.len();
    if length < 2 {
        return Ok(f64::NAN);
    }
    let start = length.div_ceil(2);
    median_in_range(values, start, length - start)
}

fn mode_of_elements<T: Element>(
    values: impl ExactSizeIterator<Item = T>,
) -> Result<Reduction, AllocationFailed> {
    if values.len() == 0 {
        return Ok(Reduction::Na);
    }
    if T::HISTOGRAM_BUCKETS == Some(256) && values.len() >= HISTOGRAM_8_THRESHOLD {
        let mut counts = [0usize; 256];
        for value in values {
            counts[value.to_bucket()] += 1;
        }
        return Ok(histogram_mode::<T>(&counts));
    }
    if T::HISTOGRAM_BUCKETS == Some(65_536) && values.len() >= HISTOGRAM_16_THRESHOLD {
        let mut counts = Vec::new();
        counts
            .try_reserve_exact(65_536)
            .map_err(|_| AllocationFailed)?;
        counts.resize(65_536, 0usize);
        for value in values {
            counts[value.to_bucket()] += 1;
        }
        return Ok(histogram_mode::<T>(&counts));
    }
    Ok(mode_of_sorted(&Sorted::of(values)?))
}

/// The unique most frequent value of `sorted` (no `NAN`), or `NA` on a tie
/// or when empty, in one pass over its runs of equal values. Equality is
/// FLOAT `==` on the widened values, so `-0.0` and `0.0` are one run, and
/// so are integers that convert to the same `FLOAT` (bnmath.md: "counts
/// exact FLOAT equality"); the conversion is monotonic, so such integers are
/// adjacent. A run is represented by its first value.
#[allow(clippy::float_cmp)] // exact FLOAT equality is the MODE contract
fn mode_of_sorted<T: Element>(sorted: &Sorted<T>) -> Reduction {
    let length = sorted.len();
    let mut best: Option<(f64, usize)> = None;
    let mut tie = false;
    let mut index = 0;
    while index < length {
        let value = sorted.at(index);
        let mut run = 1;
        while index + run < length && sorted.at(index + run) == value {
            run += 1;
        }
        match best {
            Some((_, count)) if run == count => tie = true,
            Some((_, count)) if run < count => {}
            _ => {
                best = Some((value, run));
                tie = false;
            }
        }
        index += run;
    }
    match best {
        Some((value, _)) if !tie => Reduction::Float(value),
        _ => Reduction::Na,
    }
}

/// `BNMath.Quantile` of `INTEGER` values (bnmath.md, R type 7).
///
/// # Errors
///
/// `AllocationFailed` when the values cannot be copied.
pub fn quantile(values: &[i32], p: f64) -> Result<f64, AllocationFailed> {
    quantile_elements(values.iter().copied(), p)
}

/// `BNMath.Quantile` of `FLOAT` values: `NAN` when a value is `NAN`.
///
/// # Errors
///
/// `AllocationFailed` when the values cannot be copied.
pub fn quantile_f64(values: &[f64], p: f64) -> Result<f64, AllocationFailed> {
    quantile_elements(values.iter().copied(), p)
}

/// R's type 7 (`quantile.default`, R 4.5.1, whose fuzz is 0 for type 7):
/// `index = 1 + (n - 1) p`, `lo = floor(index)`, `hi = ceil(index)`, and
/// `(1 - h) x[lo] + h x[hi]` when the two differ; `NAN` for a `NAN` value,
/// an empty vector or a `p` outside `[0, 1]`, decided before the copy.
///
/// # Errors
///
/// `AllocationFailed` when the values cannot be copied.
#[allow(clippy::cast_precision_loss)] // n beyond 2^53 values is not addressable
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // whole numbers in 1..=n
#[allow(clippy::float_cmp)] // R compares the two order statistics exactly
pub fn quantile_elements<T, I>(values: I, p: f64) -> Result<f64, AllocationFailed>
where
    T: Element,
    I: Iterator<Item = T> + Clone + ExactSizeIterator,
{
    if values.clone().any(|value| value.widen().is_nan())
        || values.len() == 0
        || !(0.0..=1.0).contains(&p)
    {
        return Ok(f64::NAN);
    }
    let length = values.len();
    let index = 1.0 + (length - 1) as f64 * p;
    let lower = index.floor() as usize;
    let upper = index.ceil() as usize;
    let (low, high) = select_adjacent(values, lower - 1, upper - 1)?;
    Ok(if index > lower as f64 && high != low {
        let weight = index - lower as f64;
        (1.0 - weight) * low + weight * high
    } else {
        low
    })
}
