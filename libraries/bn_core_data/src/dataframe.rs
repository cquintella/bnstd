// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0.

//! Runtime-owned CSV parsing used by the `BNData` provider.

mod checked;
mod chunks;
mod embed;
mod join;
mod na;
mod vectors;
pub use checked::{frame_from_csv_rows, slice_dataframe};
pub use chunks::chunk_text;
pub use embed::{
    add_embedded_columns, check_texts, embedded_cells, embedded_columns, extend_embedding,
    nearest_rows, start_embedding,
};
pub use join::{DataFrameJoin, DataFrameJoinConfig, join_dataframes};
pub use na::{
    CellKind, FillCells, count_not_available, drop_not_available, fill_not_available,
    set_not_available,
};
pub use vectors::{VectorCell, add_vector_column, vector_at, vector_size};

use crate::data_error::DataFailure;

/// Provider boundary for standard-library data ingestion.
pub trait DataProvider: Send + Sync {
    /// Parses CSV text into rows.
    ///
    /// # Errors
    ///
    /// Returns an error when the input is not valid CSV.
    fn read_csv(&self, text: &str, separator: char) -> Result<Vec<Vec<String>>, DataFailure>;
}

/// Default statically linked CSV provider.
#[derive(Debug, Default)]
pub struct StandardDataProvider;

impl DataProvider for StandardDataProvider {
    fn read_csv(&self, text: &str, separator: char) -> Result<Vec<Vec<String>>, DataFailure> {
        parse_csv(text, separator)
    }
}

#[derive(Clone, Debug)]
pub struct DataFrameResource<T> {
    pub columns: Vec<DataFrameColumn<T>>,
}

#[derive(Clone, Debug)]
pub struct DataFrameColumn<T> {
    pub name: String,
    /// The size of its vectors, for a column of vectors. It stays when no cell
    /// holds one.
    pub vector_size: Option<usize>,
    pub scalar_type: Option<ScalarType>,
    pub values: Vec<T>,
}

mod column_type;
pub use column_type::{ScalarType, column_type};

/// 0-based indices as positions below `count`, or the first index (negative or
/// too large) that is not one.
fn checked_indices(indices: &[i64], count: usize) -> Result<Vec<usize>, i64> {
    indices
        .iter()
        .map(|&index| {
            usize::try_from(index)
                .ok()
                .filter(|&at| at < count)
                .ok_or(index)
        })
        .collect()
}

/// The first column name that appears twice, for `DuplicateColumn`.
#[must_use]
pub fn first_duplicate_column<T>(columns: &[DataFrameColumn<T>]) -> Option<String> {
    let mut seen = std::collections::HashSet::with_capacity(columns.len());
    columns
        .iter()
        .find(|column| !seen.insert(column.name.as_str()))
        .map(|column| column.name.clone())
}

/// Appends rows after checking that both frames have the same column layout.
///
/// # Errors
///
/// Returns an error when layouts or non-missing column value types differ.
pub fn append_rows<T: Clone>(
    left: &DataFrameResource<T>,
    right: &DataFrameResource<T>,
    is_not_available: fn(&T) -> bool,
    same_type: fn(&T, &T) -> bool,
) -> Result<DataFrameResource<T>, DataFailure> {
    if left.columns.len() != right.columns.len()
        || left
            .columns
            .iter()
            .zip(&right.columns)
            .any(|(left, right)| left.name != right.name)
    {
        return Err(DataFailure::ColumnLayoutsDiffer);
    }
    let mut columns = left.columns.clone();
    for (column, other) in columns.iter_mut().zip(&right.columns) {
        let left_value = column.values.iter().find(|value| !is_not_available(value));
        let right_value = other.values.iter().find(|value| !is_not_available(value));
        if left_value.is_some_and(|left| right_value.is_some_and(|right| !same_type(left, right))) {
            return Err(DataFailure::ColumnTypesDiffer {
                column: column.name.clone(),
            });
        }
        if left_value.is_none() && (right_value.is_some() || column.scalar_type.is_none()) {
            column.scalar_type = other.scalar_type;
        }
        column.vector_size = joined_vector_size(column, other, is_not_available)?;
        column.values.extend(other.values.clone());
    }
    Ok(DataFrameResource { columns })
}

/// Appends columns after checking row counts and column-name uniqueness.
///
/// # Errors
///
/// Returns an error when row counts differ or a column label is duplicated.
pub fn append_columns<T: Clone>(
    left: &DataFrameResource<T>,
    right: &DataFrameResource<T>,
) -> Result<DataFrameResource<T>, DataFailure> {
    let rows = left.columns.first().map_or(0, |column| column.values.len());
    let right_rows = right
        .columns
        .first()
        .map_or(0, |column| column.values.len());
    if rows != right_rows {
        return Err(DataFailure::RowCountsDiffer {
            left: rows,
            right: right_rows,
        });
    }
    if let Some(dup) = left.columns.iter().find_map(|left_column| {
        if right
            .columns
            .iter()
            .any(|right_column| left_column.name == right_column.name)
        {
            Some(left_column.name.clone())
        } else {
            None
        }
    }) {
        return Err(DataFailure::DuplicateColumn(dup));
    }
    let mut columns = left.columns.clone();
    columns.extend(right.columns.clone());
    Ok(DataFrameResource { columns })
}

/// Selects rows and columns from a `DataFrame` resource.
///
/// # Errors
///
/// Returns an error when an index is out of bounds or the selection repeats a
/// column name.
pub fn select_dataframe<T: Clone>(
    frame: &DataFrameResource<T>,
    row_indices: &[i64],
    column_indices: &[i64],
) -> Result<DataFrameResource<T>, DataFailure> {
    let row_count = frame
        .columns
        .first()
        .map_or(0, |column| column.values.len());
    let rows =
        checked_indices(row_indices, row_count).map_err(|row| DataFailure::RowIndexOutOfRange {
            row,
            count: row_count,
        })?;
    let column_total = frame.columns.len();
    let columns = checked_indices(column_indices, column_total).map_err(|column| {
        DataFailure::ColumnIndexOutOfRange {
            column,
            count: column_total,
        }
    })?;
    let columns = columns
        .iter()
        .map(|column| {
            let source = &frame.columns[*column];
            DataFrameColumn {
                name: source.name.clone(),
                vector_size: source.vector_size,
                scalar_type: source.scalar_type,
                values: rows.iter().map(|row| source.values[*row].clone()).collect(),
            }
        })
        .collect::<Vec<_>>();
    if let Some(name) = first_duplicate_column(&columns) {
        return Err(DataFailure::DuplicateColumn(name));
    }
    Ok(DataFrameResource { columns })
}

/// Changes a column label in-place after verifying it is unique and non-empty.
///
/// # Errors
///
/// Returns an error when the new label is invalid, duplicate, or the old label
/// is not found.
pub fn set_column_label<T>(
    frame: &mut DataFrameResource<T>,
    old_label: &str,
    new_label: &str,
) -> Result<(), DataFailure> {
    if new_label.is_empty() {
        return Err(DataFailure::InvalidArgument(
            "a column label must not be empty".into(),
        ));
    }
    if frame
        .columns
        .iter()
        .any(|column| column.name == new_label && column.name != old_label)
    {
        return Err(DataFailure::DuplicateColumn(new_label.to_string()));
    }
    let Some(column) = frame
        .columns
        .iter_mut()
        .find(|column| column.name == old_label)
    else {
        return Err(DataFailure::ColumnNotFound(old_label.to_string()));
    };
    column.name = new_label.to_string();
    Ok(())
}

/// Transposes a `DataFrame` resource, shaping column names into a first column and
/// rows into numbered row columns formatted using the provided renderer.
pub fn transpose_dataframe<T: Clone>(
    frame: &DataFrameResource<T>,
    render: impl Fn(&T) -> String,
    make_string: impl Fn(String) -> T,
) -> DataFrameResource<T> {
    let source = &frame.columns;
    let rows = source.first().map_or(0, |column| column.values.len());
    let mut columns = Vec::with_capacity(rows + 1);
    columns.push(DataFrameColumn {
        vector_size: None,
        scalar_type: Some(ScalarType::String),
        name: "Column".into(),
        values: source
            .iter()
            .map(|column| make_string(column.name.clone()))
            .collect(),
    });
    for row in 0..rows {
        columns.push(DataFrameColumn {
            vector_size: None,
            scalar_type: None,
            name: format!("Row{row}"),
            values: source
                .iter()
                .map(|column| make_string(render(&column.values[row])))
                .collect(),
        });
    }
    DataFrameResource { columns }
}

/// Adds a new column to a `DataFrame` resource, checking for uniqueness and length consistency.
///
/// # Errors
///
/// Returns an error if the column name already exists or if the values length doesn't match the existing row count.
pub fn add_dataframe_column<T>(
    frame: &mut DataFrameResource<T>,
    name: String,
    values: Vec<T>,
    scalar_type: Option<ScalarType>,
) -> Result<(), DataFailure> {
    check_new_column(frame, &name, values.len())?;
    frame.columns.push(DataFrameColumn {
        name,
        vector_size: None,
        scalar_type,
        values,
    });
    Ok(())
}

/// Whether a column `name` of `rows` rows can join `frame`.
fn check_new_column<T>(
    frame: &DataFrameResource<T>,
    name: &str,
    rows: usize,
) -> Result<(), DataFailure> {
    if frame.columns.iter().any(|column| column.name == name) {
        return Err(DataFailure::DuplicateColumn(name.to_owned()));
    }
    match frame.columns.first() {
        Some(first) if first.values.len() != rows => Err(DataFailure::ColumnLengthMismatch {
            expected: first.values.len(),
            got: rows,
        }),
        _ => Ok(()),
    }
}

/// The column `name`.
fn find_column<'a, T>(
    frame: &'a DataFrameResource<T>,
    name: &str,
) -> Result<&'a DataFrameColumn<T>, DataFailure> {
    frame
        .columns
        .iter()
        .find(|column| column.name == name)
        .ok_or_else(|| DataFailure::ColumnNotFound(name.to_owned()))
}

/// The column `name`, which must not hold vectors.
fn find_single_values<'a, T>(
    frame: &'a DataFrameResource<T>,
    name: &str,
) -> Result<&'a DataFrameColumn<T>, DataFailure> {
    let column = find_column(frame, name)?;
    if column.vector_size.is_some() {
        return Err(DataFailure::VectorColumn(name.to_owned()));
    }
    Ok(column)
}

/// Refuses a frame with a vector column, for an operation on every cell.
///
/// # Errors
///
/// `VectorColumn` naming the first one.
pub fn require_single_values<T>(frame: &DataFrameResource<T>) -> Result<(), DataFailure> {
    match frame
        .columns
        .iter()
        .find(|column| column.vector_size.is_some())
    {
        Some(column) => Err(DataFailure::VectorColumn(column.name.clone())),
        None => Ok(()),
    }
}

/// The vector size of the column that has the rows of `left` and `right`. A
/// column without a value takes the type of the other.
fn joined_vector_size<T>(
    left: &DataFrameColumn<T>,
    right: &DataFrameColumn<T>,
    is_not_available: fn(&T) -> bool,
) -> Result<Option<usize>, DataFailure> {
    let has_no_value = |column: &DataFrameColumn<T>| column.values.iter().all(is_not_available);
    match (left.vector_size, right.vector_size) {
        (one, other) if one == other => Ok(one),
        (Some(left_size), Some(right_size)) => Err(DataFailure::VectorSizesDiffer {
            column: left.name.clone(),
            left: left_size,
            right: right_size,
        }),
        (size @ Some(_), None) if has_no_value(right) => Ok(size),
        (None, size @ Some(_)) if has_no_value(left) => Ok(size),
        _ => Err(DataFailure::ColumnTypesDiffer {
            column: left.name.clone(),
        }),
    }
}

/// Returns the name of the column at the specified 0-based index.
///
/// # Errors
///
/// Returns an error if the index is out of bounds.
pub fn column_name<T>(frame: &DataFrameResource<T>, index: usize) -> Result<&str, DataFailure> {
    frame
        .columns
        .get(index)
        .map(|col| col.name.as_str())
        .ok_or_else(|| DataFailure::ColumnIndexOutOfRange {
            column: i64::try_from(index).unwrap_or(i64::MAX),
            count: frame.columns.len(),
        })
}

/// Retrieves a cell value from a column by name and 0-based row index.
///
/// # Errors
///
/// Returns an error if the column is not found or the row index is out of bounds.
pub fn get_dataframe_cell<'a, T>(
    frame: &'a DataFrameResource<T>,
    column_name: &str,
    row: usize,
) -> Result<&'a T, DataFailure> {
    let column = find_single_values(frame, column_name)?;
    column
        .values
        .get(row)
        .ok_or_else(|| DataFailure::RowIndexOutOfRange {
            row: i64::try_from(row).unwrap_or(i64::MAX),
            count: column.values.len(),
        })
}

/// Converts the elements of a named column in place using a conversion closure.
///
/// # Errors
///
/// Returns an error if the column is not found or if the conversion closure fails on any element.
pub fn convert_dataframe_column<T>(
    frame: &mut DataFrameResource<T>,
    column_name: &str,
    scalar_type: ScalarType,
    mut converter: impl FnMut(&T) -> Result<T, DataFailure>,
) -> Result<(), DataFailure> {
    find_single_values(frame, column_name)?;
    let Some(column) = frame
        .columns
        .iter_mut()
        .find(|column| column.name == column_name)
    else {
        return Err(DataFailure::ColumnNotFound(column_name.to_string()));
    };
    let new_values = column
        .values
        .iter()
        .map(&mut converter)
        .collect::<Result<Vec<_>, DataFailure>>()?;
    column.values = new_values;
    column.scalar_type = Some(scalar_type);
    Ok(())
}

/// Computes the z-score for a numeric column, returning a new single-column `DataFrameResource`.
///
/// # Errors
///
/// Returns an error if the column is not found or is empty.
pub fn zscore_column<T: Clone>(
    frame: &DataFrameResource<T>,
    column_name: &str,
    to_f64: impl Fn(&T) -> Option<f64>,
    from_f64: impl Fn(f64) -> T,
    not_available: &T,
) -> Result<DataFrameResource<T>, DataFailure> {
    let column = find_single_values(frame, column_name)?;
    let mut numeric = Vec::new();
    numeric
        .try_reserve_exact(column.values.len())
        .map_err(|_| allocation_too_large(column_name, "ZScore"))?;
    for cell in &column.values {
        if let Some(val) = to_f64(cell) {
            numeric.push(val);
        }
    }
    let (mean, stdev) = if numeric.is_empty() {
        (f64::NAN, f64::NAN)
    } else {
        use bn_core_math::{Reduction, Statistic, reduce_f64};
        let m = match statistic_of(reduce_f64(Statistic::Mean, &numeric), column_name, "ZScore")? {
            Reduction::Float(val) => val,
            Reduction::Na => f64::NAN,
        };
        let s = match statistic_of(
            reduce_f64(Statistic::Stdev, &numeric),
            column_name,
            "ZScore",
        )? {
            Reduction::Float(val) => val,
            Reduction::Na => f64::NAN,
        };
        (m, s)
    };
    let zscore = |x: f64| {
        if !stdev.is_finite() || stdev == 0.0 {
            f64::NAN
        } else {
            (x - mean) / stdev
        }
    };
    let values = column
        .values
        .iter()
        .map(|cell| {
            if let Some(num) = to_f64(cell) {
                from_f64(zscore(num))
            } else {
                not_available.clone()
            }
        })
        .collect();
    Ok(DataFrameResource {
        columns: vec![DataFrameColumn {
            name: column.name.clone(),
            vector_size: column.vector_size,
            scalar_type: Some(ScalarType::Float),
            values,
        }],
    })
}

/// Computes a `BNMath` numeric reduction on a named column in a `DataFrameResource`.
///
/// # Errors
///
/// Returns an error if the column is not found or is not numeric.
pub fn dataframe_reduce_column<T>(
    frame: &DataFrameResource<T>,
    column_name: &str,
    method: &str,
    to_f64: impl Fn(&T) -> Result<Option<f64>, DataFailure>,
) -> Result<bn_core_math::Reduction, DataFailure> {
    use bn_core_math::{Reduction, Statistic};
    let column = find_single_values(frame, column_name)?;
    let mut numeric = Vec::new();
    numeric
        .try_reserve_exact(column.values.len())
        .map_err(|_| allocation_too_large(column_name, method))?;
    for cell in &column.values {
        if let Some(val) = to_f64(cell)? {
            numeric.push(val);
        }
    }
    if matches!(method, "Min" | "Max") && numeric.is_empty() {
        return Err(DataFailure::EmptyNumericColumn);
    }
    // The same algorithms and NAN rules as BNMath (bndata.md, "Statistics
    // on a column"): Min and Max propagate NAN as BNMath.MIN / MAX do.
    let statistic = match method {
        "Min" | "Max" => {
            let extreme = if method == "Min" {
                bn_core_math::vmin_f64(&numeric)
            } else {
                bn_core_math::vmax_f64(&numeric)
            };
            return Ok(Reduction::Float(
                extreme.expect("an empty column was rejected above"),
            ));
        }
        "Quartile1" => Statistic::Quartile1,
        "Quartile3" => Statistic::Quartile3,
        "Stdev" => Statistic::Stdev,
        "Variance" => Statistic::Variance,
        "Mean" => Statistic::Mean,
        "Median" => Statistic::Median,
        "Mode" => Statistic::Mode,
        "Range" => Statistic::Range,
        _ => {
            return Err(DataFailure::InvalidArgument(format!(
                "unknown reduction method {method}"
            )));
        }
    };
    statistic_of(
        bn_core_math::reduce_f64(statistic, &numeric),
        column_name,
        method,
    )
}

/// The `Data.ALLOCATION_TOO_LARGE` failure of `statistic` on `column`.
fn allocation_too_large(column: &str, statistic: &str) -> DataFailure {
    DataFailure::AllocationTooLarge {
        column: column.to_owned(),
        statistic: statistic.to_owned(),
    }
}

/// The result of a column statistic: a copy that cannot be allocated is the
/// `Error` `Data.ALLOCATION_TOO_LARGE` (bndata.md, "Statistics on a column"),
/// never a process abort.
fn statistic_of(
    reduced: Result<bn_core_math::Reduction, bn_core_math::AllocationFailed>,
    column: &str,
    statistic: &str,
) -> Result<bn_core_math::Reduction, DataFailure> {
    reduced.map_err(|bn_core_math::AllocationFailed| allocation_too_large(column, statistic))
}

/// Copies typed values from a named column into an output slice using an adapter closure.
///
/// # Errors
///
/// Returns an error if the column is not found, destination length differs, or an element cannot be converted.
pub fn copy_dataframe_column<T, U>(
    frame: &DataFrameResource<T>,
    column_name: &str,
    target_len: usize,
    mut adapter: impl FnMut(&T) -> Result<U, DataFailure>,
) -> Result<Vec<U>, DataFailure> {
    let column = find_single_values(frame, column_name)?;
    if target_len != column.values.len() {
        return Err(DataFailure::DestinationLengthMismatch {
            expected: column.values.len(),
            got: target_len,
        });
    }
    column.values.iter().map(&mut adapter).collect()
}

/// Adapts an integer cell value into an `i32` element for `CopyIntegerColumn`.
///
/// # Errors
///
/// Returns `DataFailure::InvalidFormat` if the value does not fit in `i32`.
pub fn copy_integer_element(value: i128) -> Result<i32, DataFailure> {
    i32::try_from(value).map_err(|_| {
        DataFailure::InvalidFormat(crate::catalog::text("msg.integer_out_of_range").into())
    })
}

/// One cell of `ConvertToInteger` / `ConvertToFloat`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ConvertedCell {
    Integer(i32),
    Float(f64),
    NotAvailable,
}

/// Converts one string cell as bndata.md specifies: `BNMath.VAL`, then
/// `AS INTEGER` (range-checked) or `FLOAT`; a cell whose `LEN` is 0 after
/// skipping leading spaces is `NA`. Both backends call it.
///
/// # Errors
///
/// `ConversionFailed` naming `column` when an integer is out of range.
pub fn convert_cell(
    text: &str,
    to_integer: bool,
    column: &str,
) -> Result<ConvertedCell, DataFailure> {
    if text.trim_start().is_empty() {
        return Ok(ConvertedCell::NotAvailable);
    }
    let number = bn_core_text::parse_val(text);
    if !to_integer {
        return Ok(ConvertedCell::Float(number));
    }
    let truncated = number.trunc();
    if number.is_finite() && truncated >= f64::from(i32::MIN) && truncated <= f64::from(i32::MAX) {
        #[allow(clippy::cast_possible_truncation)] // range-checked just above
        Ok(ConvertedCell::Integer(truncated as i32))
    } else {
        Err(conversion_failed(column))
    }
}

/// The `ConversionFailed` of `ConvertToInteger` / `ConvertToFloat` for
/// `column`, for every backend.
#[must_use]
pub fn conversion_failed(column: &str) -> DataFailure {
    DataFailure::ConversionFailed {
        column: column.to_string(),
        reason: "failed to convert column".into(),
    }
}

/// Parses CSV text without depending on the interpreter's `Value` model.
///
/// # Errors
///
/// Returns an error when the input ends inside a quoted field.
pub fn parse_csv(text: &str, separator: char) -> Result<Vec<Vec<String>>, DataFailure> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut field_started = false;
    let mut row_had_quoted = false;
    let mut last_row_had_quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            match ch {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(ch),
            }
        } else {
            match ch {
                '"' if !field_started => {
                    quoted = true;
                    field_started = true;
                    row_had_quoted = true;
                }
                c if c == separator => {
                    row.push(std::mem::take(&mut field));
                    field_started = false;
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                    last_row_had_quoted = row_had_quoted;
                    field_started = false;
                    row_had_quoted = false;
                }
                '\r' => {
                    if chars.peek() != Some(&'\n') {
                        row.push(std::mem::take(&mut field));
                        rows.push(std::mem::take(&mut row));
                        last_row_had_quoted = row_had_quoted;
                        field_started = false;
                        row_had_quoted = false;
                    }
                }
                _ => {
                    field.push(ch);
                    field_started = true;
                }
            }
        }
    }
    if quoted {
        return Err(DataFailure::UnterminatedQuotedField);
    }
    if field_started || !row.is_empty() {
        row.push(field);
    }
    if !row.is_empty() {
        rows.push(row);
        last_row_had_quoted = row_had_quoted;
    }
    if !last_row_had_quoted
        && let [.., previous, last] = rows.as_slice()
        && last.len() == 1
        && last[0].is_empty()
        && previous.len() != 1
    {
        rows.pop();
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::{
        DataFailure, DataFrameColumn, DataFrameJoin, DataFrameJoinConfig, DataFrameResource,
        append_columns, append_rows, copy_integer_element, first_duplicate_column, join_dataframes,
        parse_csv, select_dataframe,
    };

    #[test]
    fn parses_quoted_fields_and_crlf() {
        assert_eq!(
            parse_csv("name,value\r\n\"Ana, A\",1\r\n", ',').expect("CSV"),
            vec![
                vec![String::from("name"), String::from("value")],
                vec![String::from("Ana, A"), String::from("1")]
            ]
        );
    }

    #[test]
    fn rejects_unterminated_fields() {
        assert!(matches!(
            parse_csv("\"unterminated", ','),
            Err(DataFailure::UnterminatedQuotedField)
        ));
    }

    #[test]
    fn preserves_final_quoted_empty_record_with_and_without_newline() {
        assert_eq!(
            parse_csv("name\n\"\"", ',').expect("CSV without LF"),
            vec![vec![String::from("name")], vec![String::new()]]
        );
        assert_eq!(
            parse_csv("name\n\"\"\n", ',').expect("CSV with LF"),
            vec![vec![String::from("name")], vec![String::new()]]
        );
        assert_eq!(
            parse_csv("\"\"", ',').expect("single quoted empty cell"),
            vec![vec![String::new()]]
        );
        assert_eq!(
            parse_csv("a,b\n1,2\n\"\"", ',').expect("ragged quoted empty row preserved"),
            vec![
                vec![String::from("a"), String::from("b")],
                vec![String::from("1"), String::from("2")],
                vec![String::new()],
            ]
        );
    }

    #[test]
    fn joins_typed_columns_without_interpreter_value_dependencies() {
        let left = DataFrameResource {
            columns: vec![
                DataFrameColumn {
                    vector_size: None,
                    scalar_type: None,
                    name: "id".into(),
                    values: vec![1, 2],
                },
                DataFrameColumn {
                    vector_size: None,
                    scalar_type: None,
                    name: "left".into(),
                    values: vec![10, 20],
                },
            ],
        };
        let right = DataFrameResource {
            columns: vec![
                DataFrameColumn {
                    vector_size: None,
                    scalar_type: None,
                    name: "id".into(),
                    values: vec![2, 3],
                },
                DataFrameColumn {
                    vector_size: None,
                    scalar_type: None,
                    name: "right".into(),
                    values: vec![200, 300],
                },
            ],
        };
        let missing = -1;
        let joined = join_dataframes(
            &left,
            &right,
            &DataFrameJoinConfig {
                left_label: "id",
                right_label: "id",
                kind: DataFrameJoin::Inner,
                is_not_available: |value| *value == -1,
                not_available: &missing,
            },
        )
        .expect("inner join");
        assert_eq!(joined.columns[0].values, vec![2]);
        assert_eq!(joined.columns[1].values, vec![20]);
        assert_eq!(joined.columns[2].values, vec![200]);
    }

    #[test]
    fn appends_rows_and_columns_with_contract_checks() {
        let left = DataFrameResource {
            columns: vec![DataFrameColumn {
                vector_size: None,
                scalar_type: None,
                name: "id".into(),
                values: vec![1, 2],
            }],
        };
        let right = DataFrameResource {
            columns: vec![DataFrameColumn {
                vector_size: None,
                scalar_type: None,
                name: "id".into(),
                values: vec![3],
            }],
        };
        let rows =
            append_rows(&left, &right, |_| false, |_left, _right| true).expect("append rows");
        assert_eq!(rows.columns[0].values, vec![1, 2, 3]);
        let extra = DataFrameResource {
            columns: vec![DataFrameColumn {
                vector_size: None,
                scalar_type: None,
                name: "name".into(),
                values: vec![4, 5],
            }],
        };
        let columns = append_columns(&left, &extra).expect("append columns");
        assert_eq!(columns.columns.len(), 2);
        assert!(append_columns(&left, &right).is_err());
    }

    #[test]
    fn selects_rows_and_columns_with_bounds_and_duplicate_checks() {
        let frame = DataFrameResource {
            columns: vec![
                DataFrameColumn {
                    vector_size: None,
                    scalar_type: None,
                    name: "id".into(),
                    values: vec![1, 2],
                },
                DataFrameColumn {
                    vector_size: None,
                    scalar_type: None,
                    name: "score".into(),
                    values: vec![10, 20],
                },
            ],
        };
        let selected = select_dataframe(&frame, &[1], &[1]).expect("select");
        assert_eq!(selected.columns[0].values, vec![20]);
        assert!(matches!(
            select_dataframe(&frame, &[2], &[0]),
            Err(DataFailure::RowIndexOutOfRange { row: 2, count: 2 })
        ));
        assert!(matches!(
            select_dataframe(&frame, &[0], &[3]),
            Err(DataFailure::ColumnIndexOutOfRange { column: 3, .. })
        ));
        assert!(matches!(
            select_dataframe(&frame, &[0], &[0, 0]),
            Err(DataFailure::DuplicateColumn(name)) if !name.is_empty()
        ));
    }

    #[test]
    fn detects_duplicate_column_names_in_runtime_schema() {
        let columns = vec![
            DataFrameColumn::<i32> {
                vector_size: None,
                scalar_type: None,
                name: "id".into(),
                values: vec![1],
            },
            DataFrameColumn {
                vector_size: None,
                scalar_type: None,
                name: "id".into(),
                values: vec![2],
            },
        ];
        assert_eq!(first_duplicate_column(&columns).as_deref(), Some("id"));
    }

    #[test]
    fn copy_integer_element_enforces_int32_range() {
        assert_eq!(copy_integer_element(0).expect("zero"), 0);
        assert_eq!(copy_integer_element(42).expect("42"), 42);
        assert_eq!(
            copy_integer_element(i128::from(i32::MAX)).expect("i32 max"),
            i32::MAX
        );
        assert_eq!(
            copy_integer_element(i128::from(i32::MIN)).expect("i32 min"),
            i32::MIN
        );
        assert_eq!(
            copy_integer_element(3_000_000_000_i128),
            Err(DataFailure::InvalidFormat(
                crate::catalog::text("msg.integer_out_of_range").into()
            ))
        );
        assert_eq!(
            copy_integer_element(-3_000_000_000_i128),
            Err(DataFailure::InvalidFormat(
                crate::catalog::text("msg.integer_out_of_range").into()
            ))
        );
        assert_eq!(
            copy_integer_element(i128::MAX),
            Err(DataFailure::InvalidFormat(
                crate::catalog::text("msg.integer_out_of_range").into()
            ))
        );
    }

    /// A copy that cannot be allocated is `Data.ALLOCATION_TOO_LARGE` for the
    /// column and the statistic, never a process abort (bndata.md,
    /// "Statistics on a column").
    #[test]
    fn a_statistic_whose_copy_fails_is_allocation_too_large() {
        let failed = super::statistic_of(Err(bn_core_math::AllocationFailed), "Price", "Median")
            .expect_err("an allocation failure is an Error");
        assert_eq!(failed.code(), crate::codes::ALLOCATION_TOO_LARGE);
        let message = failed.message();
        assert!(
            message.contains("Price") && message.contains("Median"),
            "the message names the column and the statistic: {message}"
        );
        let reduced =
            super::statistic_of(Ok(bn_core_math::Reduction::Float(2.0)), "Price", "Median")
                .expect("a reduction passes through");
        assert!(
            matches!(reduced, bn_core_math::Reduction::Float(value) if value.to_bits() == 2.0_f64.to_bits())
        );
    }

    /// The column copy and the order statistic still answer normally.
    #[test]
    fn a_column_statistic_without_allocation_failure_is_unchanged() {
        let frame = DataFrameResource {
            columns: vec![DataFrameColumn {
                vector_size: None,
                scalar_type: None,
                name: "x".into(),
                values: vec![3.0_f64, 1.0, 2.0],
            }],
        };
        let median = super::dataframe_reduce_column(&frame, "x", "Median", |v| Ok(Some(*v)))
            .expect("median");
        assert!(
            matches!(median, bn_core_math::Reduction::Float(value) if value.to_bits() == 2.0_f64.to_bits())
        );
    }
}
