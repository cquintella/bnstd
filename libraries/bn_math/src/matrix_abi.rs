// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Exports behind the matrix members of `BNMath`, whose bodies in Basic Next
//! allocate the result: the check of the sizes and a matrix by one column.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own output slots"
)]

use bn_core_math::{LengthMismatch, multiply_rows, require_shape};
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, bn_ctx};
use bn_provider_abi::host::{DIAG_VECTOR_LENGTH_MISMATCH, Outcome, record_stop};
use bn_provider_abi::numeric::{NumericElement, Region, Typed, with_region};

use crate::vector::read_of;

/// The result of a check that passed; one that fails stops the program.
const SIZES_AGREE: i64 = 1;

/// Each `(length, rows, columns)` is the shape of one vector.
fn sizes(ctx: Option<&bn_ctx>, shapes: &[(i32, i32, i32)]) -> Outcome<i64> {
    for (length, rows, columns) in shapes {
        require_shape(*length, *rows, *columns)
            .map_err(|LengthMismatch| record_stop(ctx, DIAG_VECTOR_LENGTH_MISMATCH))?;
    }
    Ok(SIZES_AGREE)
}

status_export!(
    bn_math_mat_mul_sizes(left: i32, right: i32, rows: i32, inner: i32, columns: i32) -> i64,
    |ctx| sizes(ctx, &[(left, rows, inner), (right, inner, columns)])
);

status_export!(
    bn_math_mean_pool_sizes(values: i32, mask: i32, rows: i32, columns: i32) -> i64,
    |ctx| sizes(ctx, &[(values, rows, columns), (mask, rows, 1)])
);

status_export!(
    bn_math_layer_norm_sizes(values: i32, gain: i32, bias: i32, rows: i32, columns: i32) -> i64,
    |ctx| sizes(ctx, &[(values, rows, columns), (gain, 1, columns), (bias, 1, columns)])
);

/// Fills `results` with the rows of the matrix in `work` by the vector after
/// it.
#[allow(
    unsafe_code,
    reason = "C ABI: reads a host vector and writes a host region for one call"
)]
fn rows_by_vector(
    ctx: Option<&bn_ctx>,
    work: (*const u8, i32, i32),
    results: (*mut u8, i32, i32),
) -> Outcome<i64> {
    let fill = |mut results: Region<'_>| {
        if results.kind() != NumericElement::Float64 {
            return Err(BN_NULL_ARGUMENT);
        }
        let rows = results.len();
        let multiply = |work: Typed<'_>| {
            let Typed::Float64(work) = work else {
                return Err(BN_NULL_ARGUMENT);
            };
            let mut stored = true;
            multiply_rows(&work, rows, |row, value| {
                stored &= results.store_float(row, value);
            })
            .map_err(|LengthMismatch| record_stop(ctx, DIAG_VECTOR_LENGTH_MISMATCH))?;
            stored.then_some(SIZES_AGREE).ok_or(BN_NULL_ARGUMENT)
        };
        // SAFETY: the host passes a readable vector for this call.
        unsafe { read_of(work.0, work.1, work.2, NumericElement::Float64, multiply) }
    };
    // SAFETY: the host passes a writable region for this call, and the body
    // of `MatMul` gives it an allocation of its own, apart from `work`.
    unsafe { with_region(results.0, results.1, results.2, fill) }.unwrap_or(Err(BN_NULL_ARGUMENT))
}

status_export!(
    bn_math_multiply_rows(
        work_ptr: *const u8,
        work_len: i32,
        work_element: i32,
        results_ptr: *mut u8,
        results_len: i32,
        results_element: i32
    ) -> i64,
    |ctx| rows_by_vector(
        ctx,
        (work_ptr, work_len, work_element),
        (results_ptr, results_len, results_element)
    )
);
