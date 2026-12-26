// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Numeric vectors read in place across the Basic Next ABI-0 boundary
//! (`value-memory-abi.md`: the callee borrows the buffer for the call and
//! neither retains nor frees it).
//!
//! Invariant: a vector is handed to a provider only as [`Typed`] elements
//! borrowed for the closure of [`with_elements`], decoded from bytes one
//! element at a time. Nothing is copied or allocated, so no element count
//! needs a cap beyond what the ABI types allow (`len: i32`, so at most
//! `i32::MAX` elements, `16 GiB` of bytes); no typed reference to the host
//! memory is formed, so its alignment does not matter; every bit pattern is
//! a valid integer or float, so no element is invalid.

use std::fmt;
use std::marker::PhantomData;

/// Numeric vector element type codes matching `bn_types::numeric_abi::NumericElement`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum NumericElement {
    Byte = 0,
    Int8 = 1,
    Int16 = 2,
    Int32 = 3,
    Int64 = 4,
    UInt16 = 5,
    UInt32 = 6,
    UInt64 = 7,
    Float32 = 8,
    Float64 = 9,
}

impl NumericElement {
    /// Decodes a host ABI numeric element code (`0..=9`).
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Byte),
            1 => Some(Self::Int8),
            2 => Some(Self::Int16),
            3 => Some(Self::Int32),
            4 => Some(Self::Int64),
            5 => Some(Self::UInt16),
            6 => Some(Self::UInt32),
            7 => Some(Self::UInt64),
            8 => Some(Self::Float32),
            9 => Some(Self::Float64),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_float(self) -> bool {
        matches!(self, Self::Float32 | Self::Float64)
    }

    #[must_use]
    pub const fn byte_width(self) -> usize {
        match self {
            Self::Byte | Self::Int8 => 1,
            Self::Int16 | Self::UInt16 => 2,
            Self::Int32 | Self::UInt32 | Self::Float32 => 4,
            Self::Int64 | Self::UInt64 | Self::Float64 => 8,
        }
    }
}

/// A numeric element type as the host lays it out: native-endian bytes.
pub trait Native: Copy + fmt::Debug + sealed::Sealed {
    /// The element's bytes.
    type Bytes: Copy + 'static;
    /// The element the bytes encode.
    fn decode(bytes: Self::Bytes) -> Self;
    /// `bytes` split into elements; `bytes` holds a whole number of them.
    fn split(bytes: &[u8]) -> &[Self::Bytes];
}

mod sealed {
    pub trait Sealed {}
}

macro_rules! native {
    ($($ty:ty),*) => {$(
        impl sealed::Sealed for $ty {}

        impl Native for $ty {
            type Bytes = [u8; size_of::<$ty>()];

            fn decode(bytes: Self::Bytes) -> Self {
                <$ty>::from_ne_bytes(bytes)
            }

            fn split(bytes: &[u8]) -> &[Self::Bytes] {
                bytes.as_chunks::<{ size_of::<$ty>() }>().0
            }
        }
    )*};
}

native!(u8, i8, i16, u16, i32, u32, i64, u64, f32, f64);

/// The elements of one type, decoded in index order from borrowed bytes.
pub struct Elements<'a, T: Native> {
    bytes: std::slice::Iter<'a, T::Bytes>,
    element: PhantomData<T>,
}

impl<'a, T: Native> Elements<'a, T> {
    fn of(bytes: &'a [u8]) -> Self {
        Self {
            bytes: T::split(bytes).iter(),
            element: PhantomData,
        }
    }
}

impl<T: Native> Clone for Elements<'_, T> {
    fn clone(&self) -> Self {
        Self {
            bytes: self.bytes.clone(),
            element: PhantomData,
        }
    }
}

impl<T: Native> fmt::Debug for Elements<'_, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Elements")
            .field("remaining", &self.bytes.len())
            .finish()
    }
}

impl<T: Native> Iterator for Elements<'_, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        self.bytes.next().map(|bytes| T::decode(*bytes))
    }

    /// Skips without decoding, so a column of a matrix is read in its own length.
    fn nth(&mut self, count: usize) -> Option<T> {
        self.bytes.nth(count).map(|bytes| T::decode(*bytes))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.bytes.size_hint()
    }
}

impl<T: Native> ExactSizeIterator for Elements<'_, T> {}

/// A vector's elements in their declared type.
#[derive(Clone, Debug)]
pub enum Typed<'a> {
    Byte(Elements<'a, u8>),
    Int8(Elements<'a, i8>),
    Int16(Elements<'a, i16>),
    Int32(Elements<'a, i32>),
    Int64(Elements<'a, i64>),
    UInt16(Elements<'a, u16>),
    UInt32(Elements<'a, u32>),
    UInt64(Elements<'a, u64>),
    Float32(Elements<'a, f32>),
    Float64(Elements<'a, f64>),
}

impl<'a> Typed<'a> {
    fn of(kind: NumericElement, bytes: &'a [u8]) -> Self {
        match kind {
            NumericElement::Byte => Self::Byte(Elements::of(bytes)),
            NumericElement::Int8 => Self::Int8(Elements::of(bytes)),
            NumericElement::Int16 => Self::Int16(Elements::of(bytes)),
            NumericElement::Int32 => Self::Int32(Elements::of(bytes)),
            NumericElement::Int64 => Self::Int64(Elements::of(bytes)),
            NumericElement::UInt16 => Self::UInt16(Elements::of(bytes)),
            NumericElement::UInt32 => Self::UInt32(Elements::of(bytes)),
            NumericElement::UInt64 => Self::UInt64(Elements::of(bytes)),
            NumericElement::Float32 => Self::Float32(Elements::of(bytes)),
            NumericElement::Float64 => Self::Float64(Elements::of(bytes)),
        }
    }

    /// The number of elements.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Byte(elements) => elements.len(),
            Self::Int8(elements) => elements.len(),
            Self::Int16(elements) => elements.len(),
            Self::Int32(elements) => elements.len(),
            Self::Int64(elements) => elements.len(),
            Self::UInt16(elements) => elements.len(),
            Self::UInt32(elements) => elements.len(),
            Self::UInt64(elements) => elements.len(),
            Self::Float32(elements) => elements.len(),
            Self::Float64(elements) => elements.len(),
        }
    }

    /// Whether there are no elements.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Runs `body` on the `len` elements of type `element` at `ptr`, borrowed
/// for the call of `body` only.
///
/// Returns `None`, without reading, when `element` is no element code,
/// `len < 0`, `ptr` is null with `len > 0`, or the byte span exceeds
/// `isize::MAX`. An empty vector never reads `ptr`.
///
/// # Safety
///
/// When `len > 0`, `ptr` must point to `len * element.byte_width()`
/// initialized bytes that stay readable and unwritten while `body` runs.
#[allow(
    unsafe_code,
    reason = "C ABI: borrows a validated host vector for the call of `body`"
)]
pub unsafe fn with_elements<R>(
    ptr: *const u8,
    len: i32,
    element: i32,
    body: impl FnOnce(Typed<'_>) -> R,
) -> Option<R> {
    let kind = NumericElement::from_code(element)?;
    let count = usize::try_from(len).ok()?;
    if count == 0 {
        return Some(body(Typed::of(kind, &[])));
    }
    if ptr.is_null() {
        return None;
    }
    let total_bytes = count.checked_mul(kind.byte_width())?;
    isize::try_from(total_bytes).ok()?;
    // SAFETY: `ptr` is non-null and, by the caller's contract, covers
    // `total_bytes <= isize::MAX` initialized bytes that no one writes while
    // `body` runs; the slice does not outlive `body`.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, total_bytes) };
    Some(body(Typed::of(kind, bytes)))
}

/// [`with_elements`] for a vector whose declared element type is
/// `expected`: any other element code is a broken library contract and
/// returns `None`, so a typed export never reinterprets another type.
///
/// # Safety
///
/// Same contract as [`with_elements`].
#[allow(
    unsafe_code,
    reason = "C ABI: delegates to the audited in-place vector reader"
)]
pub unsafe fn with_elements_of<R>(
    ptr: *const u8,
    len: i32,
    element: i32,
    expected: NumericElement,
    body: impl FnOnce(Typed<'_>) -> R,
) -> Option<R> {
    if NumericElement::from_code(element)? != expected {
        return None;
    }
    // SAFETY: the caller upholds `with_elements` preconditions.
    unsafe { with_elements(ptr, len, element, body) }
}

/// A writable host region (`POINTER TO T[]`) borrowed for one call: its
/// element type and its elements, stored one at a time, range-checked.
#[derive(Debug)]
pub struct Region<'a> {
    kind: NumericElement,
    bytes: &'a mut [u8],
}

impl Region<'_> {
    /// The element type the host declared for the region.
    #[must_use]
    pub const fn kind(&self) -> NumericElement {
        self.kind
    }

    /// The number of elements.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len() / self.kind.byte_width()
    }

    /// Whether the region has no elements.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Stores `value` as element `index` of an integer region. `false` when
    /// `index` is past the end, the region is not an integer type, or
    /// `value` does not fit its element type (never a wrapped value).
    pub fn store_integer(&mut self, index: usize, value: i64) -> bool {
        macro_rules! store {
            ($ty:ty) => {
                <$ty>::try_from(value).is_ok_and(|narrow| self.put(index, &narrow.to_ne_bytes()))
            };
        }
        match self.kind {
            NumericElement::Byte => store!(u8),
            NumericElement::Int8 => store!(i8),
            NumericElement::Int16 => store!(i16),
            NumericElement::Int32 => store!(i32),
            NumericElement::Int64 => store!(i64),
            NumericElement::UInt16 => store!(u16),
            NumericElement::UInt32 => store!(u32),
            NumericElement::UInt64 => store!(u64),
            NumericElement::Float32 | NumericElement::Float64 => false,
        }
    }

    /// Stores `value` as element `index` of a floating region; a `FLOAT32`
    /// element keeps the nearest `FLOAT32` (an overflow is an infinity).
    /// `false` when `index` is past the end or the region is an integer type.
    pub fn store_float(&mut self, index: usize, value: f64) -> bool {
        match self.kind {
            NumericElement::Float64 => self.put(index, &value.to_ne_bytes()),
            NumericElement::Float32 => {
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "FLOAT64 to FLOAT32 rounds to the nearest FLOAT32"
                )]
                let narrow = value as f32;
                self.put(index, &narrow.to_ne_bytes())
            }
            _ => false,
        }
    }

    fn put(&mut self, index: usize, encoded: &[u8]) -> bool {
        let width = encoded.len();
        let Some(start) = index.checked_mul(width) else {
            return false;
        };
        let Some(slot) = start
            .checked_add(width)
            .and_then(|end| self.bytes.get_mut(start..end))
        else {
            return false;
        };
        slot.copy_from_slice(encoded);
        true
    }
}

/// Runs `body` on the writable host region `(ptr, len, element)`, or returns
/// `None`, before writing anything, for a region the host could not have
/// passed: an unknown element code, a negative length, a null pointer with
/// elements, or a byte size past `isize::MAX`. An empty region never reads
/// or writes `ptr`.
///
/// # Safety
///
/// For a non-zero `len`, `ptr` must be valid for reads and writes of `len`
/// elements of `element`, and nothing else may access them while `body`
/// runs (the host lends the region for this call).
#[allow(
    unsafe_code,
    reason = "C ABI: borrows a writable host region for one call"
)]
pub unsafe fn with_region<R>(
    ptr: *mut u8,
    len: i32,
    element: i32,
    body: impl FnOnce(Region<'_>) -> R,
) -> Option<R> {
    let kind = NumericElement::from_code(element)?;
    let count = usize::try_from(len).ok()?;
    if count == 0 {
        return Some(body(Region {
            kind,
            bytes: &mut [],
        }));
    }
    if ptr.is_null() {
        return None;
    }
    let total_bytes = count.checked_mul(kind.byte_width())?;
    isize::try_from(total_bytes).ok()?;
    // SAFETY: `ptr` is non-null and, by the caller's contract, covers
    // `total_bytes <= isize::MAX` bytes lent to this call alone; a byte slice
    // has no alignment requirement, and it does not outlive `body`.
    let bytes = unsafe { std::slice::from_raw_parts_mut(ptr, total_bytes) };
    Some(body(Region { kind, bytes }))
}

/// Runs `body` on a host `BOOLEAN[]` vector, one byte per element (non-zero
/// is `TRUE`), borrowed for this call; `None` for a negative length, a null
/// pointer with elements or a size past `isize::MAX`.
///
/// # Safety
///
/// For a non-zero `len`, `ptr` must cover `len` readable bytes that no one
/// writes while `body` runs.
#[allow(
    unsafe_code,
    reason = "C ABI: borrows a host BOOLEAN vector for one call"
)]
pub unsafe fn with_booleans<R>(
    ptr: *const u8,
    len: i32,
    body: impl FnOnce(&[u8]) -> R,
) -> Option<R> {
    let count = usize::try_from(len).ok()?;
    if count == 0 {
        return Some(body(&[]));
    }
    if ptr.is_null() {
        return None;
    }
    isize::try_from(count).ok()?;
    // SAFETY: `ptr` is non-null and covers `count <= isize::MAX` bytes for
    // this call by the caller's contract; the slice does not outlive `body`.
    Some(body(unsafe { std::slice::from_raw_parts(ptr, count) }))
}

/// Runs `body` on a host `STRING[]` vector, one host `STRING` pointer per
/// element, borrowed for this call; `None` for a negative length, a null or
/// misaligned pointer with elements, or a size past `isize::MAX`. Each
/// element is still read through the host (`host::read_host_text`).
///
/// # Safety
///
/// For a non-zero `len`, `ptr` must cover `len` readable pointers that no
/// one writes while `body` runs.
#[allow(
    unsafe_code,
    reason = "C ABI: borrows a host STRING vector for one call"
)]
pub unsafe fn with_string_pointers<R>(
    ptr: *const u8,
    len: i32,
    body: impl FnOnce(&[*const std::ffi::c_char]) -> R,
) -> Option<R> {
    let count = usize::try_from(len).ok()?;
    if count == 0 {
        return Some(body(&[]));
    }
    #[allow(
        clippy::cast_ptr_alignment,
        reason = "the alignment is checked before any read"
    )]
    let pointers = ptr.cast::<*const std::ffi::c_char>();
    if pointers.is_null() || !pointers.is_aligned() {
        return None;
    }
    count
        .checked_mul(size_of::<*const std::ffi::c_char>())
        .and_then(|bytes| isize::try_from(bytes).ok())?;
    // SAFETY: `pointers` is non-null and aligned, and covers `count` pointers
    // (at most `isize::MAX` bytes) for this call by the caller's contract.
    Some(body(unsafe { std::slice::from_raw_parts(pointers, count) }))
}
