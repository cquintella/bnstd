// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A host vector read in place for one call: typed, or as the `FLOAT`
//! values bnmath.md converts integers to element by element.

use bn_core_math::{AllocationFailed, Element};
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::host::{DIAG_ALLOCATION_TOO_LARGE, Outcome, record_stop};
use bn_provider_abi::numeric::{NumericElement, Typed, with_elements, with_elements_of};

/// Expands `$body` once per element type, with `$elements` bound to that
/// type's in-place elements.
macro_rules! each_typed {
    ($typed:expr, $elements:ident => $body:expr) => {
        match $typed {
            ::bn_provider_abi::numeric::Typed::Byte($elements) => $body,
            ::bn_provider_abi::numeric::Typed::Int8($elements) => $body,
            ::bn_provider_abi::numeric::Typed::Int16($elements) => $body,
            ::bn_provider_abi::numeric::Typed::Int32($elements) => $body,
            ::bn_provider_abi::numeric::Typed::Int64($elements) => $body,
            ::bn_provider_abi::numeric::Typed::UInt16($elements) => $body,
            ::bn_provider_abi::numeric::Typed::UInt32($elements) => $body,
            ::bn_provider_abi::numeric::Typed::UInt64($elements) => $body,
            ::bn_provider_abi::numeric::Typed::Float32($elements) => $body,
            ::bn_provider_abi::numeric::Typed::Float64($elements) => $body,
        }
    };
}

pub(crate) use each_typed;

/// The elements of a vector as `FLOAT`, read in place in index order.
#[derive(Clone, Debug)]
pub(crate) struct Floats<'a>(pub(crate) Typed<'a>);

impl Iterator for Floats<'_> {
    type Item = f64;

    fn next(&mut self) -> Option<f64> {
        each_typed!(&mut self.0, elements => elements.next().map(Element::widen))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.0.len();
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for Floats<'_> {}

/// Runs `body` on the host vector `(ptr, len, element)`. A vector the host
/// could not have passed (no element code, a negative length, a null
/// pointer with elements) is a broken contract, never an empty vector.
///
/// # Safety
///
/// The host contract of `with_elements`: `ptr` covers `len` elements of
/// `element` for this call.
#[allow(unsafe_code, reason = "C ABI: borrows the host vector for one call")]
pub(crate) unsafe fn read<R>(
    ptr: *const u8,
    len: i32,
    element: i32,
    body: impl FnOnce(Typed<'_>) -> Outcome<R>,
) -> Outcome<R> {
    // SAFETY: the caller upholds the host vector contract.
    unsafe { with_elements(ptr, len, element, body) }.unwrap_or(Err(BN_NULL_ARGUMENT))
}

/// [`read`] for a vector whose element type the member declares.
///
/// # Safety
///
/// As [`read`].
#[allow(unsafe_code, reason = "C ABI: borrows the host vector for one call")]
pub(crate) unsafe fn read_of<R>(
    ptr: *const u8,
    len: i32,
    element: i32,
    expected: NumericElement,
    body: impl FnOnce(Typed<'_>) -> Outcome<R>,
) -> Outcome<R> {
    // SAFETY: the caller upholds the host vector contract.
    unsafe { with_elements_of(ptr, len, element, expected, body) }.unwrap_or(Err(BN_NULL_ARGUMENT))
}

/// The stop of an order statistic whose copy cannot be allocated.
pub(crate) fn allocation_stop(ctx: Option<&bn_ctx>) -> impl FnOnce(AllocationFailed) -> i32 + '_ {
    move |AllocationFailed| record_stop(ctx, DIAG_ALLOCATION_TOO_LARGE)
}
