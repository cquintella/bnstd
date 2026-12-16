// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Checked numeric vector decoding shared by `bn_math` and `bn_data` across
//! the Basic Next ABI-0 boundary (`value-memory-abi.md`).

use std::mem::size_of;

/// Hard upper bound on elements read in a single native vector call (DEC-70).
pub const MAX_NUMERIC_ELEMENTS: usize = 64 * 1024 * 1024;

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

/// Decoded elements of a numeric vector: integers exactly, floats widened to `f64`.
#[derive(Clone, Debug, PartialEq)]
pub enum NumericValues {
    Integers(Vec<i128>),
    Floats(Vec<f64>),
}

impl NumericValues {
    /// Converts integer elements to `FLOAT` (`f64`) element by element.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "BN numeric-vector to FLOAT widening is specified element by element"
    )]
    pub fn into_floats(self) -> Vec<f64> {
        match self {
            Self::Integers(values) => values.into_iter().map(|value| value as f64).collect(),
            Self::Floats(values) => values,
        }
    }
}

/// Reads `len` elements of type `element` starting at `ptr`.
///
/// Returns `None` if `element` is unknown, `len < 0`, `len > MAX_NUMERIC_ELEMENTS`,
/// `ptr` is null with `len > 0`, or the total byte span overflows `isize::MAX`.
///
/// # Safety
///
/// When `len > 0`, `ptr` must point to at least `len * element.byte_width()`
/// readable bytes of initialized contiguous elements valid for the duration of
/// this call.
#[allow(
    unsafe_code,
    reason = "C ABI: reads validated contiguous numeric vector elements with read_unaligned"
)]
#[must_use]
pub unsafe fn read_numeric_elements(
    ptr: *const u8,
    len: i32,
    element: i32,
) -> Option<NumericValues> {
    let kind = NumericElement::from_code(element)?;
    let count = usize::try_from(len).ok()?;
    if count == 0 {
        return Some(if kind.is_float() {
            NumericValues::Floats(Vec::new())
        } else {
            NumericValues::Integers(Vec::new())
        });
    }
    if ptr.is_null() || count > MAX_NUMERIC_ELEMENTS {
        return None;
    }
    let total_bytes = count.checked_mul(kind.byte_width())?;
    isize::try_from(total_bytes).ok()?;
    // SAFETY: caller guarantees `ptr` covers `total_bytes <= isize::MAX` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, total_bytes) };

    macro_rules! read_typed {
        ($elem:ty) => {{
            const WIDTH: usize = size_of::<$elem>();
            let mut out = Vec::new();
            out.try_reserve_exact(count).ok()?;
            for chunk in bytes.chunks_exact(WIDTH) {
                let mut raw = [0_u8; WIDTH];
                raw.copy_from_slice(chunk);
                out.push(<$elem>::from_ne_bytes(raw));
            }
            out
        }};
    }

    macro_rules! read_ints {
        ($elem:ty) => {{
            let raw = read_typed!($elem);
            let mut out = Vec::new();
            out.try_reserve_exact(raw.len()).ok()?;
            for value in raw {
                out.push(i128::from(value));
            }
            NumericValues::Integers(out)
        }};
    }

    Some(match kind {
        NumericElement::Byte => read_ints!(u8),
        NumericElement::Int8 => read_ints!(i8),
        NumericElement::Int16 => read_ints!(i16),
        NumericElement::Int32 => read_ints!(i32),
        NumericElement::Int64 => read_ints!(i64),
        NumericElement::UInt16 => read_ints!(u16),
        NumericElement::UInt32 => read_ints!(u32),
        NumericElement::UInt64 => read_ints!(u64),
        NumericElement::Float32 => {
            let raw = read_typed!(f32);
            let mut out = Vec::new();
            out.try_reserve_exact(raw.len()).ok()?;
            for value in raw {
                out.push(f64::from(value));
            }
            NumericValues::Floats(out)
        }
        NumericElement::Float64 => NumericValues::Floats(read_typed!(f64)),
    })
}

/// Reads a vector whose declared element type is `expected`: any other
/// element code is a broken library contract and returns `None`, so a typed
/// export never reinterprets or truncates another element type.
///
/// # Safety
///
/// Same contract as [`read_numeric_elements`].
#[allow(
    unsafe_code,
    reason = "C ABI: delegates to the audited numeric vector reader"
)]
#[must_use]
pub unsafe fn read_numeric_elements_of(
    ptr: *const u8,
    len: i32,
    element: i32,
    expected: NumericElement,
) -> Option<NumericValues> {
    if NumericElement::from_code(element)? != expected {
        return None;
    }
    // SAFETY: the caller upholds `read_numeric_elements` preconditions.
    unsafe { read_numeric_elements(ptr, len, element) }
}
