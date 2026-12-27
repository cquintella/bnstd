// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Embed` and `Nearest` (`bndata.md`, "Vectors of texts" and "The nearest
//! rows"). BN calls the model, a batch at a time; this module checks what the
//! model wrote and builds the columns, so the table changes once, at the end.

use super::vectors::vector_cells;
use super::{
    DataFrameColumn, DataFrameResource, check_new_column, find_column, find_single_values,
};
use crate::StoredValue;
use crate::data_error::DataFailure;

type Frame = DataFrameResource<StoredValue>;

/// What the name of a vector column gets for the column of its model.
const MODEL_SUFFIX: &str = "_model";

fn model_column(vector_column: &str) -> String {
    format!("{vector_column}{MODEL_SUFFIX}")
}

/// The rows of `text_column` that have a text; the others are `NA`.
fn text_rows(table: &Frame, text_column: &str) -> Result<Vec<usize>, DataFailure> {
    let mut rows = Vec::new();
    for (row, cell) in find_single_values(table, text_column)?
        .values
        .iter()
        .enumerate()
    {
        match cell {
            StoredValue::String(_) => rows.push(row),
            StoredValue::NotAvailable => {}
            _ => {
                return Err(DataFailure::TypeMismatch {
                    expected: "STRING",
                    column: text_column.to_owned(),
                });
            }
        }
    }
    Ok(rows)
}

/// The vectors of an `Embed` under way: a frame with one vector column without
/// rows. It checks all that does not depend on what the model writes.
///
/// # Errors
///
/// A missing text column, or one of another type; a name in use; a `size` below
/// 1; and `VectorsTooLarge` for `batch` vectors past the largest region.
pub fn start_embedding(
    table: &Frame,
    text_column: &str,
    vector_column: &str,
    (size, batch): (i32, i32),
) -> Result<Frame, DataFailure> {
    text_rows(table, text_column)?;
    let rows = find_column(table, text_column)?.values.len();
    check_new_column(table, vector_column, rows)?;
    check_new_column(table, &model_column(vector_column), rows)?;
    let width = usize::try_from(size)
        .ok()
        .filter(|width| *width > 0)
        .ok_or(DataFailure::InvalidVectorSize(size))?;
    if size.checked_mul(batch).is_none() {
        return Err(DataFailure::VectorsTooLarge(vector_column.to_owned()));
    }
    Ok(DataFrameResource {
        columns: vec![DataFrameColumn {
            name: vector_column.to_owned(),
            vector_size: Some(width),
            values: Vec::new(),
        }],
    })
}

/// The one column of the frame `start_embedding` made.
fn pending(work: &Frame) -> Result<(&DataFrameColumn<StoredValue>, usize), DataFailure> {
    match work.columns.as_slice() {
        [column] => Ok((
            column,
            column.vector_size.ok_or(DataFailure::InvalidHandle)?,
        )),
        _ => Err(DataFailure::InvalidHandle),
    }
}

/// The cells of the vectors the model wrote for the next texts.
///
/// # Errors
///
/// `InvalidVectorValue` and `ZeroVector`, which name the row of the table.
pub fn embedded_cells(
    work: &Frame,
    table: &Frame,
    text_column: &str,
    values: impl ExactSizeIterator<Item = f64>,
) -> Result<Vec<StoredValue>, DataFailure> {
    let (column, size) = pending(work)?;
    let done = column.values.len();
    // The model may have changed the table: then the row is the count itself.
    let row_of = |text: usize| {
        let rows = text_rows(table, text_column).unwrap_or_default();
        rows.get(done + text).copied().unwrap_or(done + text)
    };
    let cells = vector_cells(&column.name, values, size).map_err(|failure| match failure {
        DataFailure::InvalidVectorValue {
            column,
            row,
            element,
        } => DataFailure::InvalidVectorValue {
            column,
            row: row_of(row),
            element,
        },
        other => other,
    })?;
    let is_zero = |cell: &StoredValue| match cell {
        StoredValue::Vector(vector) => vector.values().iter().all(|value| *value == 0.0),
        _ => false,
    };
    match cells.iter().position(is_zero) {
        Some(text) => Err(DataFailure::ZeroVector {
            column: column.name.clone(),
            row: row_of(text),
        }),
        None => Ok(cells),
    }
}

/// Adds `cells` to the vectors of an `Embed` under way.
///
/// # Errors
///
/// `InvalidHandle` for a frame `start_embedding` did not make.
pub fn extend_embedding(work: &mut Frame, cells: Vec<StoredValue>) -> Result<(), DataFailure> {
    pending(work)?;
    for column in &mut work.columns {
        let too_large = |_| DataFailure::VectorsTooLarge(column.name.clone());
        column.values.try_reserve(cells.len()).map_err(too_large)?;
    }
    if let [column] = work.columns.as_mut_slice() {
        column.values.extend(cells);
    }
    Ok(())
}

/// The vector column and the column of the model: a row without a text is `NA`
/// in both.
///
/// # Errors
///
/// `TableChanged` when the table no longer has as many texts as there are
/// vectors, because the model changed it.
pub fn embedded_columns(
    work: &Frame,
    table: &Frame,
    text_column: &str,
    model: &str,
) -> Result<[DataFrameColumn<StoredValue>; 2], DataFailure> {
    let (vectors, _) = pending(work)?;
    let rows = text_rows(table, text_column)?;
    if rows.len() != vectors.values.len() {
        return Err(DataFailure::TableChanged);
    }
    let count = find_column(table, text_column)?.values.len();
    let too_large = |_| DataFailure::VectorsTooLarge(vectors.name.clone());
    let column = |name, vector_size| -> Result<_, DataFailure> {
        let mut values = Vec::new();
        values.try_reserve_exact(count).map_err(too_large)?;
        values.resize(count, StoredValue::NotAvailable);
        Ok(DataFrameColumn {
            name,
            vector_size,
            values,
        })
    };
    let mut cells = column(vectors.name.clone(), vectors.vector_size)?;
    let mut models = column(model_column(&vectors.name), None)?;
    for (row, vector) in rows.into_iter().zip(&vectors.values) {
        cells.values[row] = vector.clone();
        models.values[row] = StoredValue::String(model.as_bytes().to_vec());
    }
    Ok([cells, models])
}

/// Adds `columns` to `table`, all or none.
///
/// # Errors
///
/// `DuplicateColumn` or `ColumnLengthMismatch`; the table is unchanged.
pub fn add_embedded_columns(
    table: &mut Frame,
    columns: [DataFrameColumn<StoredValue>; 2],
) -> Result<(), DataFailure> {
    for column in &columns {
        check_new_column(table, &column.name, column.values.len())?;
    }
    table.columns.extend(columns);
    Ok(())
}
