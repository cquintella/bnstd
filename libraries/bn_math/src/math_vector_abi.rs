// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Native `BNMath` statistics over a vector or region of any integer or
//! floating element type (bnmath.md, "Descriptive statistics"). `bnc` passes
//! the element and statistic codes of `bn_types::numeric_abi`; the elements
//! are read at their own width and the one rule of `bn_core_math` applies.

use bn_abi::{BN_NULL_ARGUMENT, BN_OK, bn_ctx, report_stop};

use bn_core_math::{Reduction, Statistic};
use bn_types::numeric_abi::NumericElement;
use bn_types::{FloatType, IntegerType};

/// The elements of a numeric vector: integers exactly, floats widened.
pub(crate) enum Elements {
    Integers(Vec<i128>),
    Floats(Vec<f64>),
}

impl Elements {
    /// Integers become `FLOAT` element by element (bnmath.md).
    #[allow(clippy::cast_precision_loss)] // the specified conversion to FLOAT
    pub(crate) fn into_floats(self) -> Vec<f64> {
        match self {
            Self::Integers(values) => values.into_iter().map(|value| value as f64).collect(),
            Self::Floats(values) => values,
        }
    }
}

/// Reads `len` elements of the element type coded `element` at `ptr`.
/// Returns `None` when `element` is not a valid `NumericElement` code.
#[allow(unsafe_code)]
pub(crate) fn read_elements(ptr: *const u8, len: i32, element: i32) -> Option<Elements> {
    let element = NumericElement::from_code(element)?;
    let count = if ptr.is_null() {
        0
    } else {
        usize::try_from(len).unwrap_or(0)
    };
    macro_rules! values {
        ($element:ty) => {
            (0..count).map(|index| {
                // SAFETY: bnc passes the data pointer and the length of a vector or region whose
                // `count` elements have the type `element` names, stored contiguously at their
                // natural width; `index < count` keeps the read inside that buffer, which the
                // caller keeps alive for this call, and `read_unaligned` needs no alignment.
                unsafe {
                    ptr.add(index * std::mem::size_of::<$element>())
                        .cast::<$element>()
                        .read_unaligned()
                }
            })
        };
    }
    macro_rules! integers {
        ($element:ty) => {
            Elements::Integers(values!($element).map(i128::from).collect())
        };
    }
    Some(match element {
        NumericElement::Integer(IntegerType::Byte) => integers!(u8),
        NumericElement::Integer(IntegerType::Int8) => integers!(i8),
        NumericElement::Integer(IntegerType::Int16) => integers!(i16),
        NumericElement::Integer(IntegerType::Int32) => integers!(i32),
        NumericElement::Integer(IntegerType::Int64) => integers!(i64),
        NumericElement::Integer(IntegerType::UInt16) => integers!(u16),
        NumericElement::Integer(IntegerType::UInt32) => integers!(u32),
        NumericElement::Integer(IntegerType::UInt64) => integers!(u64),
        NumericElement::Float(FloatType::Float32) => {
            Elements::Floats(values!(f32).map(f64::from).collect())
        }
        NumericElement::Float(FloatType::Float64) => Elements::Floats(values!(f64).collect()),
    })
}

/// `MODE` of the vector: writes the value to `out` and returns 0, or
/// returns 1 for `NA`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_vector_mode(
    _ctx: *const bn_ctx,
    ptr: *const u8,
    len: i32,
    element: i32,
    out: *mut f64,
) -> i32 {
    let Some(elements) = read_elements(ptr, len, element) else {
        return BN_NULL_ARGUMENT;
    };
    let values = elements.into_floats();
    match bn_core_math::reduce_f64(Statistic::Mode, &values) {
        Reduction::Na => 1,
        Reduction::Float(value) => {
            if !out.is_null() {
                // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
                unsafe { out.write(value) };
            }
            0
        }
    }
}

/// `Sum` of the vector (bnmath.md, "Algebraic reductions").
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_vector_sum(
    _ctx: *const bn_ctx,
    ptr: *const u8,
    len: i32,
    element: i32,
) -> f64 {
    let Some(elements) = read_elements(ptr, len, element) else {
        return f64::NAN;
    };
    bn_core_math::sum(&elements.into_floats())
}

/// `Product` of the vector (bnmath.md, "Algebraic reductions").
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_vector_product(
    _ctx: *const bn_ctx,
    ptr: *const u8,
    len: i32,
    element: i32,
) -> f64 {
    let Some(elements) = read_elements(ptr, len, element) else {
        return f64::NAN;
    };
    bn_core_math::product(&elements.into_floats())
}

/// `Quantile` of the vector at `p`, R type 7 (bnmath.md); the elements are
/// read at their own width and widened to `FLOAT`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_math_vector_quantile(
    _ctx: *const bn_ctx,
    ptr: *const u8,
    len: i32,
    element: i32,
    probability: f64,
) -> f64 {
    let Some(elements) = read_elements(ptr, len, element) else {
        return f64::NAN;
    };
    let values = elements.into_floats();
    bn_core_math::quantile_f64(&values, probability)
}

macro_rules! vector_stat_export {
    ($export:ident, $stat:expr) => {
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            _ctx: *const bn_ctx,
            ptr: *const u8,
            len: i32,
            element: i32,
        ) -> f64 {
            let Some(elements) = read_elements(ptr, len, element) else {
                return f64::NAN;
            };
            let values = elements.into_floats();
            match bn_core_math::reduce_f64($stat, &values) {
                Reduction::Float(value) => value,
                Reduction::Na => f64::NAN,
            }
        }
    };
}

vector_stat_export!(bn_rt_math_vector_mean, Statistic::Mean);
vector_stat_export!(bn_rt_math_vector_median, Statistic::Median);
vector_stat_export!(bn_rt_math_vector_quartile1, Statistic::Quartile1);
vector_stat_export!(bn_rt_math_vector_quartile3, Statistic::Quartile3);
vector_stat_export!(bn_rt_math_vector_range, Statistic::Range);
vector_stat_export!(bn_rt_math_vector_stdev, Statistic::Stdev);
vector_stat_export!(bn_rt_math_vector_variance, Statistic::Variance);
vector_stat_export!(bn_rt_math_vector_pvariance, Statistic::PopulationVariance);
vector_stat_export!(bn_rt_math_vector_pstdev, Statistic::PopulationStdev);
vector_stat_export!(bn_rt_math_vector_skewness, Statistic::Skewness);
vector_stat_export!(bn_rt_math_vector_kurtosis, Statistic::Kurtosis);
vector_stat_export!(bn_rt_math_vector_pskewness, Statistic::PopulationSkewness);
vector_stat_export!(bn_rt_math_vector_pkurtosis, Statistic::PopulationKurtosis);

/// `Covariance`, `Correlation` or `Dot` of two vectors of any numeric
/// element types (bnmath.md); different lengths stop the program with
/// `VECTOR_LENGTH_MISMATCH`, which the host prints at the call.
#[allow(unsafe_code)]
fn association(
    ctx: *const bn_ctx,
    statistic: fn(&[f64], &[f64]) -> Result<f64, bn_core_math::LengthMismatch>,
    x: (*const u8, i32, i32),
    y: (*const u8, i32, i32),
    out: *mut f64,
) -> i32 {
    let Some(x_el) = read_elements(x.0, x.1, x.2) else {
        return BN_NULL_ARGUMENT;
    };
    let Some(y_el) = read_elements(y.0, y.1, y.2) else {
        return BN_NULL_ARGUMENT;
    };
    let x = x_el.into_floats();
    let y = y_el.into_floats();
    match statistic(&x, &y) {
        Ok(_) if out.is_null() => BN_NULL_ARGUMENT,
        Ok(value) => {
            // SAFETY: `out` is non-null and points at the caller's result slot.
            unsafe { *out = value };
            BN_OK
        }
        Err(bn_core_math::LengthMismatch) => report_stop(ctx, VECTOR_LENGTH_MISMATCH.code()),
    }
}

/// The run-time diagnostic of two vectors of different lengths.
const VECTOR_LENGTH_MISMATCH: bn_diag::DiagId = bn_diag::DiagId::VECTOR_LENGTH_MISMATCH;

macro_rules! association_export {
    ($export:ident, $statistic:path) => {
        #[allow(unsafe_code)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(
            ctx: *const bn_ctx,
            x_ptr: *const u8,
            x_len: i32,
            x_element: i32,
            y_ptr: *const u8,
            y_len: i32,
            y_element: i32,
            out: *mut f64,
        ) -> i32 {
            association(
                ctx,
                $statistic,
                (x_ptr, x_len, x_element),
                (y_ptr, y_len, y_element),
                out,
            )
        }
    };
}

association_export!(bn_rt_math_vector_covariance, bn_core_math::covariance);
association_export!(bn_rt_math_vector_correlation, bn_core_math::correlation);
association_export!(bn_rt_math_vector_dot, bn_core_math::dot);
