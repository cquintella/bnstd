// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Embed` and `Nearest` (`bndata.md`, "Vectors of texts" and "The nearest
//! rows"). BN calls the model, a batch at a time; this module checks what the
//! model wrote and builds the columns, so the table changes once, at the end.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use super::chunks::MAX_CHUNK_BYTES;
use super::vectors::{vector_cells, vector_size};
use super::{
    DataFrameColumn, DataFrameResource, ScalarType, check_new_column, find_column,
    find_single_values,
};
use crate::StoredValue;
use crate::data_error::DataFailure;

type Frame = DataFrameResource<StoredValue>;

/// What the name of a vector column gets for the column of its model.
const MODEL_SUFFIX: &str = "_model";
/// The column `Nearest` adds.
const SCORE_COLUMN: &str = "score";

fn model_column(vector_column: &str) -> String {
    format!("{vector_column}{MODEL_SUFFIX}")
}

/// The rows of `text_column` that have a text; the others are `NA`. Without a
/// text, the declared type of the column decides, as in `ColumnType`.
fn text_rows(table: &Frame, text_column: &str) -> Result<Vec<usize>, DataFailure> {
    let not_a_text = || DataFailure::TypeMismatch {
        expected: "STRING",
        column: text_column.to_owned(),
    };
    let column = find_single_values(table, text_column)?;
    let mut rows = Vec::new();
    for (row, cell) in column.values.iter().enumerate() {
        match cell {
            StoredValue::String(_) => rows.push(row),
            StoredValue::NotAvailable => {}
            _ => return Err(not_a_text()),
        }
    }
    let declared = column.scalar_type.unwrap_or(ScalarType::String);
    if rows.is_empty() && declared != ScalarType::String {
        return Err(not_a_text());
    }
    Ok(rows)
}

/// A number that tells the texts of `cells` and their rows, of which the first is
/// `first`, from any other ones: the model may change the table between two calls.
fn text_mark(cells: &[StoredValue], first: usize) -> StoredValue {
    let mut mark = DefaultHasher::new();
    for (row, cell) in (first..).zip(cells) {
        if let StoredValue::String(text) = cell {
            (row, text).hash(&mut mark);
        }
    }
    StoredValue::Integer(mark.finish().cast_signed())
}

/// The mark of each call of the model, which takes `batch` texts.
fn text_marks(
    table: &Frame,
    text_column: &str,
    batch: usize,
) -> Result<Vec<StoredValue>, DataFailure> {
    let rows = text_rows(table, text_column)?;
    let cells = &find_single_values(table, text_column)?.values;
    let mark = |texts: &[usize]| match texts {
        [first, .., last] => text_mark(&cells[*first..=*last], *first),
        [only] => text_mark(&cells[*only..=*only], *only),
        [] => text_mark(&[], 0),
    };
    Ok(rows.chunks(batch).map(mark).collect())
}

/// The vectors of an `Embed` under way: a frame with one vector column without
/// rows, and the marks of the texts, one for each call of the model. It checks all
/// that does not depend on what the model writes.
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
    let calls = usize::try_from(batch)
        .ok()
        .filter(|texts| *texts > 0)
        .ok_or(DataFailure::InvalidHandle)?;
    let marks = text_marks(table, text_column, calls)?;
    Ok(DataFrameResource {
        columns: vec![
            DataFrameColumn {
                name: vector_column.to_owned(),
                vector_size: Some(width),
                scalar_type: None,
                values: Vec::new(),
            },
            DataFrameColumn {
                name: text_column.to_owned(),
                vector_size: Some(calls),
                scalar_type: None,
                values: marks,
            },
        ],
    })
}

/// Whether the texts of `table` are the ones `start_embedding` saw.
///
/// # Errors
///
/// `TableChanged` when they are not, or cannot be read any more.
pub fn check_texts(work: &Frame, table: &Frame, text_column: &str) -> Result<(), DataFailure> {
    let (seen, batch) = marks(work)?;
    match text_marks(table, text_column, batch) {
        Ok(now) if now == *seen => Ok(()),
        _ => Err(DataFailure::TableChanged),
    }
}

/// Whether the texts of the next call of the model, the ones of `table` from row
/// `first` up to `next`, are the ones `start_embedding` saw: a model that changes
/// them for a time would get vectors of other texts into the table.
///
/// # Errors
///
/// `TableChanged` when they are not, or cannot be read any more.
pub fn check_call_texts(
    work: &Frame,
    table: &Frame,
    text_column: &str,
    (first, next): (i32, i32),
) -> Result<(), DataFailure> {
    let (seen, batch) = marks(work)?;
    let (vectors, _) = pending(work)?;
    let now = || {
        let (first, next) = (usize::try_from(first).ok()?, usize::try_from(next).ok()?);
        let column = find_single_values(table, text_column).ok()?;
        Some(text_mark(column.values.get(first..next)?, first))
    };
    match (now(), seen.get(vectors.values.len() / batch)) {
        (Some(now), Some(seen)) if now == *seen => Ok(()),
        _ => Err(DataFailure::TableChanged),
    }
}

/// The marks of the texts in the frame `start_embedding` made, and how many
/// texts each call of the model takes.
fn marks(work: &Frame) -> Result<(&Vec<StoredValue>, usize), DataFailure> {
    match work.columns.as_slice() {
        [_, marks] => Ok((
            &marks.values,
            marks.vector_size.ok_or(DataFailure::InvalidHandle)?,
        )),
        _ => Err(DataFailure::InvalidHandle),
    }
}

/// The vector column of the frame `start_embedding` made.
fn pending(work: &Frame) -> Result<(&DataFrameColumn<StoredValue>, usize), DataFailure> {
    match work.columns.as_slice() {
        [column, _] => Ok((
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
    let column = (work.columns.first_mut()).ok_or(DataFailure::InvalidHandle)?;
    let too_large = |_| DataFailure::VectorsTooLarge(column.name.clone());
    column.values.try_reserve(cells.len()).map_err(too_large)?;
    column.values.extend(cells);
    Ok(())
}

/// The vector column and the column of the model: a row without a text is `NA`
/// in both.
///
/// # Errors
///
/// `TableChanged` when the model changed the texts, `InvalidHandle` when a text
/// has no vector yet, and `ModelNameTooLong` past the bytes of `MAX_CHUNK_BYTES`.
pub fn embedded_columns(
    work: &Frame,
    table: &Frame,
    text_column: &str,
    model: &str,
) -> Result<[DataFrameColumn<StoredValue>; 2], DataFailure> {
    check_texts(work, table, text_column)?;
    let (vectors, _) = pending(work)?;
    let rows = text_rows(table, text_column)?;
    if rows.len() != vectors.values.len() {
        return Err(DataFailure::InvalidHandle);
    }
    check_model_name(model, rows.len())?;
    let count = find_column(table, text_column)?.values.len();
    let too_large = |_| DataFailure::VectorsTooLarge(vectors.name.clone());
    let column = |name, vector_size| -> Result<_, DataFailure> {
        let mut values = Vec::new();
        values.try_reserve_exact(count).map_err(too_large)?;
        values.resize(count, StoredValue::NotAvailable);
        Ok(DataFrameColumn {
            name,
            vector_size,
            scalar_type: vector_size.is_none().then_some(ScalarType::String),
            values,
        })
    };
    let mut cells = column(vectors.name.clone(), vectors.vector_size)?;
    let mut models = column(model_column(&vectors.name), None)?;
    for (row, vector) in rows.into_iter().zip(&vectors.values) {
        cells.values[row] = vector.clone();
        let mut name = Vec::new();
        name.try_reserve_exact(model.len()).map_err(too_large)?;
        name.extend_from_slice(model.as_bytes());
        models.values[row] = StoredValue::String(name);
    }
    Ok([cells, models])
}

/// Refuses a name of the model that takes too much memory in `rows` cells.
const fn check_model_name(model: &str, rows: usize) -> Result<(), DataFailure> {
    match model.len().checked_mul(rows) {
        Some(bytes) if bytes <= MAX_CHUNK_BYTES => Ok(()),
        _ => Err(DataFailure::ModelNameTooLong {
            bytes: MAX_CHUNK_BYTES,
        }),
    }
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

/// The rows of `table` whose vectors in `column` have the highest cosine with
/// `query`, best first, with it in the column `score`. Rows of one score keep
/// their order, and a row that is `NA` is left out.
///
/// # Errors
///
/// `InvalidLimit`; a column that is missing or of another type; a column
/// `score` in the table; a query of another size, or with no direction; and a
/// row of another model, or whose vector is zero.
pub fn nearest_rows(
    table: &Frame,
    column: &str,
    query: &[f64],
    model: &str,
    limit: i32,
) -> Result<Frame, DataFailure> {
    let limit = usize::try_from(limit)
        .ok()
        .filter(|limit| *limit > 0)
        .ok_or(DataFailure::InvalidLimit(limit))?;
    let size = vector_size(table, column)?;
    let cells = &find_column(table, column)?.values;
    let models = &find_single_values(table, &model_column(column))?.values;
    check_new_column(table, SCORE_COLUMN, cells.len())?;
    if query.len() != size {
        return Err(DataFailure::QueryLengthMismatch {
            size,
            got: query.len(),
        });
    }
    if query.iter().any(|value| !value.is_finite()) || query.iter().all(|value| *value == 0.0) {
        return Err(DataFailure::InvalidQuery);
    }
    let too_large = |_| DataFailure::VectorsTooLarge(column.to_owned());
    let mut scores: Vec<(usize, f64)> = Vec::new();
    scores.try_reserve_exact(cells.len()).map_err(too_large)?;
    for (row, (cell, found)) in cells.iter().zip(models).enumerate() {
        let StoredValue::Vector(vector) = cell else {
            continue;
        };
        match found {
            StoredValue::String(name) if name == model.as_bytes() => {}
            StoredValue::String(_) | StoredValue::NotAvailable => {
                return Err(DataFailure::OtherModel {
                    row,
                    model: model.to_owned(),
                });
            }
            _ => {
                return Err(DataFailure::TypeMismatch {
                    expected: "STRING",
                    column: model_column(column),
                });
            }
        }
        let values = vector.values().iter().copied().map(f64::from);
        let score = bn_core_math::cosine_similarity_values(values, query.iter().copied())
            .unwrap_or(f64::NAN);
        if score.is_nan() {
            return Err(DataFailure::ZeroVector {
                column: column.to_owned(),
                row,
            });
        }
        scores.push((row, score));
    }
    // A stable sort: rows of one score keep their order.
    scores.sort_by(|left, right| right.1.total_cmp(&left.1));
    scores.truncate(limit);
    let mut columns = Vec::with_capacity(table.columns.len() + 1);
    for source in &table.columns {
        let mut values = Vec::new();
        values.try_reserve_exact(scores.len()).map_err(too_large)?;
        values.extend(scores.iter().map(|(row, _)| source.values[*row].clone()));
        columns.push(DataFrameColumn {
            name: source.name.clone(),
            vector_size: source.vector_size,
            scalar_type: source.scalar_type,
            values,
        });
    }
    columns.push(DataFrameColumn {
        name: SCORE_COLUMN.to_owned(),
        vector_size: None,
        scalar_type: Some(ScalarType::Float),
        values: scores
            .iter()
            .map(|(_, score)| StoredValue::Float(*score))
            .collect(),
    });
    Ok(DataFrameResource { columns })
}

#[cfg(test)]
mod tests {
    use super::{DataFailure, MAX_CHUNK_BYTES, check_model_name};

    #[test]
    fn the_name_of_the_model_fills_the_bound_and_no_more() {
        let name = "m".repeat(MAX_CHUNK_BYTES / 256);
        let too_long = Err(DataFailure::ModelNameTooLong {
            bytes: MAX_CHUNK_BYTES,
        });
        assert_eq!(check_model_name(&name, 256), Ok(()));
        assert_eq!(check_model_name(&name, 257), too_long);
        assert_eq!(check_model_name(&name, usize::MAX), too_long);
        assert_eq!(check_model_name("", usize::MAX), Ok(()));
    }
}
