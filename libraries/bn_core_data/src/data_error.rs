// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNData` `Error`s (`language/0.6/bndata.md` "Errors"), one producer for both
//! backends: the interpreter turns a [`DataFailure`] into an `Error` value, the
//! C ABI records it for the emitted code.

use crate::codes as data;

/// Why a `BNData` operation failed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataFailure {
    /// The `DataFrame` handle was released or is invalid.
    InvalidHandle,
    /// Invalid argument supplied to `DataFrame` operation.
    InvalidArgument(String),
    /// Invalid CSV separator (must be single character, not quote or newline).
    InvalidSeparator(String),
    /// Negative slice bound or index.
    NegativeBound { bound: &'static str, value: i64 },
    /// Destination length mismatch in column copy.
    DestinationLengthMismatch { expected: usize, got: usize },
    /// Column length mismatch when adding a column.
    ColumnLengthMismatch { expected: usize, got: usize },
    /// Row counts differ when appending columns.
    RowCountsDiffer { left: usize, right: usize },
    /// Column layouts differ when appending rows.
    ColumnLayoutsDiffer,
    /// Duplicate column name or label.
    DuplicateColumn(String),
    /// Statistical reduction on an empty numeric column.
    EmptyNumericColumn,
    /// Column name not found.
    ColumnNotFound(String),
    /// Key column not found in join.
    KeyColumnNotFound { key: String, side: &'static str },
    /// Column is not of the expected type.
    TypeMismatch {
        expected: &'static str,
        column: String,
    },
    /// Numeric conversion of a column cell failed.
    ConversionFailed { column: String, reason: String },
    /// Column types differ between frames in `AppendRows`.
    ColumnTypesDiffer { column: String },
    /// Column contains NA where none is allowed.
    ContainsNa(String),
    /// Column is not numeric for reductions or z-score.
    NonNumericColumn(String),
    /// Row index out of bounds.
    RowIndexOutOfRange { row: i64, count: usize },
    /// Column index out of bounds.
    ColumnIndexOutOfRange { column: i64, count: usize },
    /// Slice range exceeds frame dimension.
    SliceOutOfRange {
        start: usize,
        len: usize,
        total: usize,
        dim: &'static str,
    },
    /// File read or write failed.
    IoFailed(String),
    /// Ragged CSV row (inconsistent field count).
    RaggedRow { expected: usize, got: usize },
    /// Unterminated quoted field in CSV.
    UnterminatedQuotedField,
    /// Unparsable CSV / invalid format.
    InvalidFormat(String),
    /// A vector size below 1.
    InvalidVectorSize(i32),
    /// A number of values that is not a whole number of vectors.
    VectorLengthMismatch { size: usize, got: usize },
    /// A value of a vector that is not a number or passes `FLOAT32`.
    InvalidVectorValue {
        column: String,
        row: usize,
        element: usize,
    },
    /// A copy of a vector to a destination of another length.
    VectorDestinationMismatch { size: usize, got: usize },
    /// A vector operation on a column of single values.
    NotVectorColumn(String),
    /// An operation on single values and a column of vectors.
    VectorColumn(String),
    /// Rows appended to vectors of another size.
    VectorSizesDiffer {
        column: String,
        left: usize,
        right: usize,
    },
    /// A vector with no direction, where a cosine is needed.
    ZeroVector { column: String, row: usize },
    /// The table changed while the model worked on its texts.
    TableChanged,
    /// The name of the model takes more than `bytes` in all its rows.
    ModelNameTooLong { bytes: usize },
    /// A number of rows below 1.
    InvalidLimit(i32),
    /// A query of another size than the vectors.
    QueryLengthMismatch { size: usize, got: usize },
    /// A query with no direction.
    InvalidQuery,
    /// A row whose vector is of another model than the query.
    OtherModel { row: usize, model: String },
    /// A copy of a vector that is `NA`.
    MissingVector { column: String, row: i32 },
    /// The values of a vector column could not be allocated.
    VectorsTooLarge(String),
    /// A `size` or `overlap` that gives no pieces of a text.
    InvalidChunkSize { size: i32, overlap: i32 },
    /// The table of the pieces of a text passes its limits.
    ChunksTooLarge { cells: usize, bytes: usize },
    /// The working copy of a column statistic could not be allocated.
    AllocationTooLarge { column: String, statistic: String },
}

impl DataFailure {
    /// `Error.Code`.
    #[must_use]
    pub const fn code(&self) -> i32 {
        match self {
            Self::InvalidHandle
            | Self::InvalidArgument(_)
            | Self::InvalidSeparator(_)
            | Self::NegativeBound { .. }
            | Self::DestinationLengthMismatch { .. }
            | Self::ColumnLengthMismatch { .. }
            | Self::RowCountsDiffer { .. }
            | Self::ColumnLayoutsDiffer
            | Self::DuplicateColumn(_)
            | Self::InvalidChunkSize { .. }
            | Self::InvalidVectorSize(_)
            | Self::VectorLengthMismatch { .. }
            | Self::InvalidVectorValue { .. }
            | Self::VectorDestinationMismatch { .. }
            | Self::ZeroVector { .. }
            | Self::TableChanged
            | Self::InvalidLimit(_)
            | Self::QueryLengthMismatch { .. }
            | Self::InvalidQuery
            | Self::OtherModel { .. }
            | Self::EmptyNumericColumn => data::INVALID_ARGUMENT,

            Self::ColumnNotFound(_) | Self::KeyColumnNotFound { .. } => data::NOT_FOUND,

            Self::TypeMismatch { .. }
            | Self::ConversionFailed { .. }
            | Self::ColumnTypesDiffer { .. }
            | Self::ContainsNa(_)
            | Self::NotVectorColumn(_)
            | Self::VectorColumn(_)
            | Self::VectorSizesDiffer { .. }
            | Self::MissingVector { .. }
            | Self::NonNumericColumn(_) => data::TYPE_MISMATCH,

            Self::RowIndexOutOfRange { .. }
            | Self::ColumnIndexOutOfRange { .. }
            | Self::SliceOutOfRange { .. } => data::OUT_OF_RANGE,

            Self::IoFailed(_) => data::IO_FAILED,

            Self::RaggedRow { .. } | Self::UnterminatedQuotedField | Self::InvalidFormat(_) => {
                data::INVALID_FORMAT
            }

            Self::AllocationTooLarge { .. }
            | Self::ChunksTooLarge { .. }
            | Self::ModelNameTooLong { .. }
            | Self::VectorsTooLarge(_) => data::ALLOCATION_TOO_LARGE,
        }
    }

    /// `Error.Message`: what failed.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::InvalidHandle => "the DataFrame handle is invalid".into(),
            Self::InvalidArgument(reason) => reason.clone(),
            Self::InvalidSeparator(s) => {
                crate::catalog::fill("separator.invalid.message", &[("separator", s)])
            }
            Self::NegativeBound { bound, value } => {
                format!("cannot use {value} as the {bound}")
            }
            Self::DestinationLengthMismatch { expected, got } => {
                format!("destination length {got} does not match column length {expected}")
            }
            Self::ColumnLengthMismatch { expected, got } => {
                format!("column length {got} does not match frame row count {expected}")
            }
            Self::RowCountsDiffer { left, right } => {
                format!("row counts differ: left frame has {left}, right frame has {right}")
            }
            Self::ColumnLayoutsDiffer => "column layouts differ between frames".into(),
            Self::DuplicateColumn(name) => {
                crate::catalog::fill("column.duplicate.message", &[("name", name)])
            }
            Self::EmptyNumericColumn => "numeric column is empty".into(),
            Self::ColumnNotFound(name) => {
                crate::catalog::fill("column.not_found.message", &[("name", name)])
            }
            Self::KeyColumnNotFound { key, side } => crate::catalog::fill(
                "key_column.not_found.message",
                &[("side", side), ("key", key)],
            ),
            Self::TypeMismatch { expected, column } => crate::catalog::fill(
                "column.type_mismatch.message",
                &[("column", column), ("expected", expected)],
            ),
            Self::ConversionFailed { column, reason } => crate::catalog::fill(
                "column.conversion_failed.message",
                &[("column", column), ("reason", reason)],
            ),
            Self::ColumnTypesDiffer { column } => {
                crate::catalog::fill("column.types_differ.message", &[("column", column)])
            }
            Self::ContainsNa(name) => {
                crate::catalog::fill("column.contains_na.message", &[("name", name)])
            }
            Self::NonNumericColumn(name) => {
                crate::catalog::fill("column.non_numeric.message", &[("name", name)])
            }
            Self::RowIndexOutOfRange { row, count } => {
                format!("row index {row} out of range for frame with {count} rows")
            }
            Self::ColumnIndexOutOfRange { column, count } => {
                format!("column index {column} out of range for frame with {count} columns")
            }
            Self::SliceOutOfRange {
                start,
                len,
                total,
                dim,
            } => {
                format!(
                    "slice {dim} range {start}..{} out of bounds for total {total}",
                    start + len
                )
            }
            Self::IoFailed(reason) => format!("CSV I/O failed: {reason}"),
            Self::RaggedRow { expected, got } => {
                format!("ragged CSV row: expected {expected} fields, got {got}")
            }
            Self::UnterminatedQuotedField => "unterminated quoted field in CSV".into(),
            Self::InvalidFormat(reason) => format!("invalid CSV format: {reason}"),
            Self::InvalidVectorSize(size) => {
                crate::catalog::fill("vector.size.message", &[("size", size)])
            }
            Self::VectorLengthMismatch { size, got } => {
                crate::catalog::fill("vector.length.message", &[("got", got), ("size", size)])
            }
            Self::InvalidVectorValue {
                column,
                row,
                element,
            } => crate::catalog::fill(
                "vector.value.message",
                &[("element", element), ("row", row), ("column", column)],
            ),
            Self::VectorDestinationMismatch { size, got } => crate::catalog::fill(
                "vector.destination.message",
                &[("got", got), ("size", size)],
            ),
            Self::NotVectorColumn(name) => {
                crate::catalog::fill("column.not_vector.message", &[("name", name)])
            }
            Self::ZeroVector { column, row } => {
                crate::catalog::fill("vector.zero.message", &[("row", row), ("column", column)])
            }
            Self::TableChanged => crate::catalog::text("embed.changed.message").into(),
            Self::ModelNameTooLong { bytes } => {
                crate::catalog::fill("embed.name.message", &[("bytes", bytes)])
            }
            Self::InvalidLimit(limit) => {
                crate::catalog::fill("nearest.limit.message", &[("limit", limit)])
            }
            Self::QueryLengthMismatch { size, got } => {
                crate::catalog::fill("nearest.size.message", &[("got", got), ("size", size)])
            }
            Self::InvalidQuery => crate::catalog::text("nearest.query.message").into(),
            Self::OtherModel { row, model } => {
                crate::catalog::fill("nearest.model.message", &[("row", row), ("model", model)])
            }
            Self::VectorColumn(name) => {
                crate::catalog::fill("column.vector.message", &[("name", name)])
            }
            Self::VectorSizesDiffer {
                column,
                left,
                right,
            } => crate::catalog::fill(
                "vector.sizes_differ.message",
                &[("column", column), ("left", left), ("right", right)],
            ),
            Self::MissingVector { column, row } => crate::catalog::fill(
                "vector.missing.message",
                &[("row", row), ("column", column)],
            ),
            Self::VectorsTooLarge(name) => {
                crate::catalog::fill("vector.allocation.message", &[("name", name)])
            }
            Self::InvalidChunkSize { size, overlap } => crate::catalog::fill(
                "chunks.sizes.message",
                &[("size", size), ("overlap", overlap)],
            ),
            Self::ChunksTooLarge { .. } => crate::catalog::text("chunks.limit.message").into(),
            Self::AllocationTooLarge { column, statistic } => crate::catalog::fill(
                "statistic.allocation.message",
                &[("statistic", statistic), ("column", column)],
            ),
        }
    }

    /// `Error.Cause`: the violated rule.
    #[must_use]
    pub fn cause(&self) -> String {
        match self {
            Self::InvalidHandle => "the handle was released or was not created by BNData".into(),
            Self::InvalidArgument(reason)
            | Self::ConversionFailed { reason, .. }
            | Self::IoFailed(reason)
            | Self::InvalidFormat(reason) => reason.clone(),
            Self::InvalidSeparator(_) => crate::catalog::text("separator.invalid.cause").into(),
            Self::NegativeBound { bound, .. } => {
                format!("the {bound} must not be negative")
            }
            Self::DestinationLengthMismatch { .. } => {
                "the destination array must have the same length as the column".into()
            }
            Self::ColumnLengthMismatch { .. } => {
                "every column in a DataFrame must have the same number of rows".into()
            }
            Self::RowCountsDiffer { .. } => {
                "AppendColumns requires frames with equal row counts".into()
            }
            Self::ColumnLayoutsDiffer => {
                "AppendRows requires frames with identical column names and ordering".into()
            }
            Self::DuplicateColumn(_) => "column names in a DataFrame must be unique".into(),
            Self::EmptyNumericColumn => "statistical reductions require at least one row".into(),
            Self::ColumnNotFound(_) => {
                "the DataFrame does not contain a column with that name".into()
            }
            Self::KeyColumnNotFound { side, .. } => {
                format!("the {side} frame does not contain the specified key column")
            }
            Self::TypeMismatch { expected, .. } => {
                format!("the requested operation requires a {expected} column")
            }
            Self::ColumnTypesDiffer { .. } => "AppendRows requires matching column types".into(),
            Self::ContainsNa(_) => "copying to a typed buffer does not permit NA cells".into(),
            Self::NonNumericColumn(_) => {
                "statistics and z-score operations require an integer or float column".into()
            }
            Self::RowIndexOutOfRange { count, .. } => {
                format!(
                    "the row index must be from 0 through {}",
                    count.saturating_sub(1)
                )
            }
            Self::ColumnIndexOutOfRange { count, .. } => {
                format!(
                    "the column index must be from 0 through {}",
                    count.saturating_sub(1)
                )
            }
            Self::SliceOutOfRange { dim, .. } => {
                format!("the slice bounds must not exceed the frame {dim} count")
            }
            Self::RaggedRow { .. } => {
                "every row in a CSV file must have the same number of fields".into()
            }
            Self::UnterminatedQuotedField => {
                "quoted fields in CSV must have a closing quote".into()
            }
            Self::InvalidVectorSize(_) => crate::catalog::text("vector.size.cause").into(),
            Self::VectorLengthMismatch { .. } => crate::catalog::text("vector.length.cause").into(),
            Self::InvalidVectorValue { .. } => crate::catalog::text("vector.value.cause").into(),
            Self::VectorDestinationMismatch { .. } => {
                crate::catalog::text("vector.destination.cause").into()
            }
            Self::NotVectorColumn(_) => crate::catalog::text("column.not_vector.cause").into(),
            Self::ZeroVector { .. } => crate::catalog::text("vector.zero.cause").into(),
            Self::TableChanged => crate::catalog::text("embed.changed.cause").into(),
            Self::ModelNameTooLong { .. } => crate::catalog::text("embed.name.cause").into(),
            Self::InvalidLimit(_) => crate::catalog::text("nearest.limit.cause").into(),
            Self::QueryLengthMismatch { .. } => crate::catalog::text("nearest.size.cause").into(),
            Self::InvalidQuery => crate::catalog::text("nearest.query.cause").into(),
            Self::OtherModel { .. } => crate::catalog::text("nearest.model.cause").into(),
            Self::VectorColumn(_) => crate::catalog::text("column.vector.cause").into(),
            Self::VectorSizesDiffer { .. } => {
                crate::catalog::text("vector.sizes_differ.cause").into()
            }
            Self::MissingVector { .. } => crate::catalog::text("vector.missing.cause").into(),
            Self::VectorsTooLarge(_) => crate::catalog::text("vector.allocation.cause").into(),
            Self::InvalidChunkSize { .. } => crate::catalog::text("chunks.sizes.cause").into(),
            Self::ChunksTooLarge { cells, bytes } => {
                crate::catalog::fill("chunks.limit.cause", &[("cells", cells), ("bytes", bytes)])
            }
            Self::AllocationTooLarge { .. } => {
                crate::catalog::text("statistic.allocation.cause").into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DataFailure;
    use crate::codes as data;

    #[test]
    fn failures_carry_code_message_and_cause() {
        let sep = DataFailure::InvalidSeparator("\"".into());
        assert_eq!(sep.code(), data::INVALID_ARGUMENT);
        assert_eq!(sep.message(), "invalid CSV separator \"\"\"");
        assert_eq!(
            sep.cause(),
            "a CSV separator must be a single UTF-8 character other than '\"', '\\r', or '\\n'"
        );

        let not_found = DataFailure::ColumnNotFound("Price".into());
        assert_eq!(not_found.code(), data::NOT_FOUND);
        assert_eq!(not_found.message(), "column \"Price\" not found");

        let mismatch = DataFailure::TypeMismatch {
            expected: "INTEGER",
            column: "Name".into(),
        };
        assert_eq!(mismatch.code(), data::TYPE_MISMATCH);

        let out = DataFailure::RowIndexOutOfRange { row: 10, count: 5 };
        assert_eq!(out.code(), data::OUT_OF_RANGE);

        let io = DataFailure::IoFailed("disk error".into());
        assert_eq!(io.code(), data::IO_FAILED);

        let format = DataFailure::UnterminatedQuotedField;
        assert_eq!(format.code(), data::INVALID_FORMAT);
    }
}
