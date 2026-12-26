// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Matrices stored row by row in one vector, for `BNMath.MatMul`,
//! `MeanPool` and `LayerNorm` (bnmath.md, "Layers of a model").

use crate::algebra::dot_values;
use crate::association::LengthMismatch;
use crate::sample::Values;

/// Checks that a vector of `length` elements is a matrix of `rows` by
/// `columns`. The sizes come from the program and may be negative.
///
/// # Errors
///
/// `LengthMismatch` when a size is negative or the product is not `length`.
pub fn require_shape(length: i32, rows: i32, columns: i32) -> Result<(), LengthMismatch> {
    let elements = i64::from(rows) * i64::from(columns);
    if rows < 0 || columns < 0 || elements != i64::from(length) {
        return Err(LengthMismatch);
    }
    Ok(())
}

/// The product of a matrix and a vector, one compensated `dot` for each row.
/// `work` holds the matrix of `rows` rows and, after it, a vector as wide as
/// the matrix; `store` takes each result in order.
///
/// # Errors
///
/// `LengthMismatch` when `work` is not such a matrix and vector.
pub fn multiply_rows(
    work: &impl Values,
    rows: usize,
    mut store: impl FnMut(usize, f64),
) -> Result<(), LengthMismatch> {
    let lines = rows.checked_add(1).ok_or(LengthMismatch)?;
    let inner = work.len() / lines;
    if inner * lines != work.len() {
        return Err(LengthMismatch);
    }
    let vector = work.clone().skip(inner * rows);
    for row in 0..rows {
        let line = work.clone().skip(row * inner).take(inner);
        store(row, dot_values(line, vector.clone())?);
    }
    Ok(())
}
