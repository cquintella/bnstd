// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Columns whose cells are vectors of `FLOAT32`, all of one size
//! (`bndata.md`, "Vector columns").

use std::sync::Arc;

use super::{DataFrameColumn, DataFrameResource, check_new_column, find_column};
use crate::StoredValue;
use crate::data_error::DataFailure;

/// The values a block holds, unless one vector is larger: 256 KiB. A block is
/// freed when no cell uses it, so a table with a few rows of a large one keeps
/// at most this much for each row.
const BLOCK_VALUES: usize = 64 * 1024;

/// One vector: its values in a block it shares with the rows around it, so a
/// copy of the cell copies no value.
#[derive(Clone, Debug)]
pub struct VectorCell {
    block: Arc<Vec<f32>>,
    start: u32,
    size: u32,
}

impl VectorCell {
    /// The values of the vector.
    #[must_use]
    pub fn values(&self) -> &[f32] {
        let start = self.start as usize;
        self.block
            .get(start..start + self.size as usize)
            .unwrap_or_default()
    }
}

impl PartialEq for VectorCell {
    fn eq(&self, other: &Self) -> bool {
        self.values() == other.values()
    }
}

/// Adds the vector column `name`: `values` holds the rows one after the other,
/// `size` values each, and each value is rounded once to `FLOAT32`.
///
/// # Errors
///
/// `InvalidVectorSize`, `VectorLengthMismatch`, `DuplicateColumn`,
/// `ColumnLengthMismatch`, `InvalidVectorValue` for a value with no finite
/// `FLOAT32`, and `VectorsTooLarge`. The frame is unchanged on an error.
pub fn add_vector_column(
    frame: &mut DataFrameResource<StoredValue>,
    name: &str,
    values: impl ExactSizeIterator<Item = f64>,
    size: i32,
) -> Result<(), DataFailure> {
    let width = usize::try_from(size)
        .ok()
        .filter(|width| *width > 0)
        .ok_or(DataFailure::InvalidVectorSize(size))?;
    if !values.len().is_multiple_of(width) {
        return Err(DataFailure::VectorLengthMismatch {
            size: width,
            got: values.len(),
        });
    }
    check_new_column(frame, name, values.len() / width)?;
    let cells = vector_cells(name, values, width)?;
    frame.columns.push(DataFrameColumn {
        name: name.to_owned(),
        vector_size: Some(width),
        scalar_type: None,
        values: cells,
    });
    Ok(())
}

/// The cells of the vectors in `values`, `width` values each.
pub(super) fn vector_cells(
    name: &str,
    mut values: impl ExactSizeIterator<Item = f64>,
    width: usize,
) -> Result<Vec<StoredValue>, DataFailure> {
    let too_large = || DataFailure::VectorsTooLarge(name.to_owned());
    let size = u32::try_from(width).map_err(|_| too_large())?;
    let rows = values.len() / width;
    let block_rows = (BLOCK_VALUES / width).max(1);
    let mut cells = Vec::new();
    cells.try_reserve_exact(rows).map_err(|_| too_large())?;
    while values.len() > 0 {
        let count = values.len().min(block_rows * width);
        let mut block = Vec::new();
        block.try_reserve_exact(count).map_err(|_| too_large())?;
        for value in values.by_ref().take(count) {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "FLOAT to FLOAT32 rounds to the nearest"
            )]
            let narrow = value as f32;
            if !narrow.is_finite() {
                return Err(DataFailure::InvalidVectorValue {
                    column: name.to_owned(),
                    row: cells.len() + block.len() / width,
                    element: block.len() % width,
                });
            }
            block.push(narrow);
        }
        let block = Arc::new(block);
        for start in (0..count).step_by(width) {
            cells.push(StoredValue::Vector(VectorCell {
                block: Arc::clone(&block),
                start: u32::try_from(start).map_err(|_| too_large())?,
                size,
            }));
        }
    }
    Ok(cells)
}

/// The size of the vectors of column `name`.
///
/// # Errors
///
/// `ColumnNotFound`; `NotVectorColumn` for a column of single values.
pub fn vector_size<T>(frame: &DataFrameResource<T>, name: &str) -> Result<usize, DataFailure> {
    find_column(frame, name)?
        .vector_size
        .ok_or_else(|| DataFailure::NotVectorColumn(name.to_owned()))
}

/// The vector at 0-based `row` of column `name`.
///
/// # Errors
///
/// Those of [`vector_size`]; `RowIndexOutOfRange`; `MissingVector` for a row
/// that is `NA`.
pub fn vector_at<'a>(
    frame: &'a DataFrameResource<StoredValue>,
    name: &str,
    row: i32,
) -> Result<&'a [f32], DataFailure> {
    vector_size(frame, name)?;
    let cells = &find_column(frame, name)?.values;
    let cell = usize::try_from(row).ok().and_then(|at| cells.get(at));
    match cell {
        Some(StoredValue::Vector(vector)) => Ok(vector.values()),
        Some(_) => Err(DataFailure::MissingVector {
            column: name.to_owned(),
            row,
        }),
        None => Err(DataFailure::RowIndexOutOfRange {
            row: i64::from(row),
            count: cells.len(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{BLOCK_VALUES, add_vector_column, vector_at, vector_size};
    use crate::StoredValue;
    use crate::data_error::DataFailure;
    use crate::{DataFrameResource, add_dataframe_column};

    fn empty() -> DataFrameResource<StoredValue> {
        DataFrameResource {
            columns: Vec::new(),
        }
    }

    #[test]
    fn rows_cross_blocks_and_keep_their_values() {
        for size in [1, 3, 1000, BLOCK_VALUES - 1, BLOCK_VALUES, BLOCK_VALUES + 1] {
            let rows = 2 * BLOCK_VALUES / size + 2;
            let count = u32::try_from(rows * size).expect("a small count");
            let mut frame = empty();
            let values = (0..count).map(f64::from).collect::<Vec<_>>();
            let width = i32::try_from(size).expect("a small size");
            add_vector_column(&mut frame, "v", values.iter().copied(), width).expect("added");
            assert_eq!(vector_size(&frame, "v"), Ok(size));
            for (row, expected) in values.chunks(size).enumerate() {
                let row = i32::try_from(row).expect("a small row");
                let found = vector_at(&frame, "v", row).expect("a vector");
                assert!(
                    found
                        .iter()
                        .copied()
                        .map(f64::from)
                        .eq(expected.iter().copied()),
                    "size {size}, row {row}"
                );
            }
        }
    }

    #[test]
    fn a_refused_value_names_its_row_and_position_and_adds_nothing() {
        let half_step_above = f64::from(f32::MAX) * (1.0 + f64::from(f32::EPSILON));
        for refused in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            1e39,
            half_step_above,
        ] {
            let mut frame = empty();
            let values = [0.0, 1.0, 2.0, 3.0, refused, 5.0];
            assert_eq!(
                add_vector_column(&mut frame, "v", values.into_iter(), 3),
                Err(DataFailure::InvalidVectorValue {
                    column: "v".into(),
                    row: 1,
                    element: 1
                })
            );
            assert!(frame.columns.is_empty());
        }
    }

    #[test]
    fn the_largest_and_the_smallest_values_are_rounded() {
        let mut frame = empty();
        let values = [f64::from(f32::MAX), 1e-60, -0.0, 0.1];
        add_vector_column(&mut frame, "v", values.into_iter(), 4).expect("added");
        let found = vector_at(&frame, "v", 0).expect("a vector");
        let bits = found
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>();
        let expected = [f32::MAX, 0.0, -0.0, 0.1_f32].map(f32::to_bits);
        assert_eq!(bits, expected);
    }

    #[test]
    fn a_column_of_single_values_and_a_table_without_rows() {
        let mut frame = empty();
        add_vector_column(&mut frame, "v", std::iter::empty(), 7).expect("added");
        assert_eq!(vector_size(&frame, "v"), Ok(7));
        add_dataframe_column(&mut frame, "n".into(), Vec::new(), None).expect("added");
        assert_eq!(
            vector_size(&frame, "n"),
            Err(DataFailure::NotVectorColumn("n".into()))
        );
        assert_eq!(
            vector_at(&frame, "v", 0),
            Err(DataFailure::RowIndexOutOfRange { row: 0, count: 0 })
        );
    }
}
