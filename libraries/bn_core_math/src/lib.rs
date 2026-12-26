// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Mathematical scalar and statistical reduction core.
//!
//! Used by the isolated `bn_math` ABI-0 provider; safe code only, with exact
//! parity across backends.

#![forbid(unsafe_code)]
#![allow(
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "DEC-55 tier 3"
)]

pub mod activation;
pub mod algebra;
pub mod association;
pub(crate) mod binary64;
pub(crate) mod elementary;
pub mod embedding;
pub mod matrix;
pub mod reduce;
pub mod sample;
pub(crate) mod scalar;
pub(crate) mod shape;
pub mod student;

pub use activation::{error_function, exponential, gelu, log_sum_exp_values, sigmoid, tanh};
pub use algebra::{dot, dot_values, product, product_values, sum, sum_values};
pub use association::{
    LengthMismatch, correlation, correlation_values, covariance, covariance_values,
};
pub use embedding::{cosine_similarity_values, euclidean_distance_values, norm_values};
pub use matrix::{multiply_rows, require_shape};
pub use reduce::{
    Reduction, Statistic, quantile, quantile_elements, quantile_f64, reduce, reduce_elements,
    reduce_f64, vmax_f64, vmax_i32, vmax_values, vmin_f64, vmin_i32, vmin_values,
};
pub use sample::{AllocationFailed, Element, Sorted, Values};
pub use scalar::*;
pub use student::{student_t_cdf, student_t_pvalue, student_t_quantile};
