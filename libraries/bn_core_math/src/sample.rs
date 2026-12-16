// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The values a reduction reads, and the one copy an order statistic makes.
//!
//! bnmath.md, "Order, summation and overflow": `MEAN`, `VARIANCE`, `STDEV`
//! and `RANGE` read the values in index order and neither sort nor copy
//! them; only the order statistics sort a copy. A reduction therefore takes
//! an iterator it may walk more than once ([`Values`]), never a slice it
//! would have to be given by a copy.
//!
//! Integers are converted to `FLOAT` element by element before a reduction
//! (bnmath.md). The conversion is monotonic, so sorting the elements in
//! their own type and converting afterwards gives the same sorted sequence
//! as sorting the converted values: [`Sorted`] keeps the copy in the
//! element's own type, at most as wide as the `FLOAT` copy would be.

use std::cmp::Ordering;

/// Values in index order, as `FLOAT`, that a reduction may walk more than
/// once (by cloning) and whose count it knows.
pub trait Values: Iterator<Item = f64> + Clone + ExactSizeIterator {}

impl<I: Iterator<Item = f64> + Clone + ExactSizeIterator> Values for I {}

/// One element of a numeric vector: its `FLOAT` value and the order the
/// sort of an order statistic uses.
pub trait Element: Copy {
    /// The element converted to `FLOAT` (bnmath.md).
    fn widen(self) -> f64;
    /// The order of the sort: total, and agreeing with [`f64::total_cmp`]
    /// on the widened values (`-0.0` below `0.0`).
    fn order(&self, other: &Self) -> Ordering;
}

macro_rules! integer_element {
    ($($ty:ty),*) => {$(
        impl Element for $ty {
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_lossless,
                reason = "bnmath.md converts integers to FLOAT element by element"
            )]
            fn widen(self) -> f64 {
                self as f64
            }

            fn order(&self, other: &Self) -> Ordering {
                self.cmp(other)
            }
        }
    )*};
}

integer_element!(u8, i8, i16, u16, i32, u32, i64, u64);

impl Element for f32 {
    fn widen(self) -> f64 {
        f64::from(self)
    }

    fn order(&self, other: &Self) -> Ordering {
        self.total_cmp(other)
    }
}

impl Element for f64 {
    fn widen(self) -> f64 {
        self
    }

    fn order(&self, other: &Self) -> Ordering {
        self.total_cmp(other)
    }
}

/// The copy of an order statistic could not be allocated
/// (`ALLOCATION_TOO_LARGE`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AllocationFailed;

/// The elements of a vector sorted in their own type, read as `FLOAT`.
#[derive(Debug)]
pub struct Sorted<T>(Vec<T>);

impl<T: Element> Sorted<T> {
    /// Copies and sorts `values`.
    ///
    /// # Errors
    ///
    /// `AllocationFailed` when the copy cannot be allocated: the allocation
    /// is fallible, and its size is the count `values` reports.
    pub fn of(values: impl ExactSizeIterator<Item = T>) -> Result<Self, AllocationFailed> {
        let count = values.len();
        let mut copy = Vec::new();
        copy.try_reserve_exact(count)
            .map_err(|_| AllocationFailed)?;
        // At most the reserved count, so the copy never grows past what was
        // allocated even if the iterator miscounted.
        copy.extend(values.take(count));
        copy.sort_unstable_by(T::order);
        Ok(Self(copy))
    }

    /// The number of elements.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no elements.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The `FLOAT` value of the element at `index` in sorted order.
    ///
    /// # Panics
    ///
    /// When `index` is not below [`Self::len`]: every caller computes its
    /// index from the length, so a panic is a defect, never a value.
    #[must_use]
    pub fn at(&self, index: usize) -> f64 {
        self.0[index].widen()
    }
}
