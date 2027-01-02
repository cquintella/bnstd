// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The rows of one query, typed for a `BNData.DataFrame` as `bnsqlite.md`,
//! "`DataFrame` Mapping", states: a column takes its type from its declared
//! type by SQLite's affinity rules (<https://www.sqlite.org/datatype3.html>,
//! section 3.1), or from its first non-`NULL` cell when it has none; a cell
//! the column does not accept is `TYPE_MISMATCH`.

use std::collections::HashSet;

use rusqlite::types::ValueRef;

use crate::error::SqliteFailure;

/// The largest integer every `FLOAT` (`f64`) holds exactly: 2^53.
const LARGEST_EXACT_FLOAT_INTEGER: u64 = 1 << 53;

/// The most rows a result may hold: a `DataFrame` row index is an `INTEGER`.
pub const MAX_RESULT_ROWS: usize = i32::MAX as usize;

/// The most vector components a result may hold, over all its columns: 4 GiB
/// as `FLOAT32`. `BNSqlite.bn` puts them in one `FLOAT[]` for each column, which
/// an `INTEGER` counts.
const MAX_VECTOR_COMPONENTS: u64 = 1 << 30;

/// The `DataFrame` column type of a result column, as `Rows.ColumnKind`
/// reports it to `BNSqlite.bn` (`KIND_INT64`, `KIND_FLOAT`, `KIND_STRING`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    Int64 = 1,
    Float = 2,
    Text = 3,
    Vector = 4,
    Integer = 5,
    Boolean = 6,
}

/// The cells of one result column; `None` is SQL `NULL`.
#[derive(Clone, Debug, PartialEq)]
pub enum Cells {
    Int64(Vec<Option<i64>>),
    Integer(Vec<Option<i64>>),
    Boolean(Vec<Option<i64>>),
    Float(Vec<Option<f64>>),
    Text(Vec<Option<String>>),
    Vector {
        size: u32,
        values: Vec<Option<Vec<f32>>>,
    },
}

impl Cells {
    /// The column type of these cells.
    #[must_use]
    pub const fn kind(&self) -> ColumnKind {
        match self {
            Self::Int64(_) => ColumnKind::Int64,
            Self::Integer(_) => ColumnKind::Integer,
            Self::Boolean(_) => ColumnKind::Boolean,
            Self::Float(_) => ColumnKind::Float,
            Self::Text(_) => ColumnKind::Text,
            Self::Vector { .. } => ColumnKind::Vector,
        }
    }
}

/// One result column.
#[derive(Clone, Debug, PartialEq)]
pub struct ResultColumn {
    pub name: String,
    pub cells: Cells,
}

/// The typed rows of one query.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueryRows {
    pub row_count: usize,
    pub columns: Vec<ResultColumn>,
}

impl QueryRows {
    /// The bytes of the longest text of the result, column names included.
    #[must_use]
    pub fn longest_text(&self) -> usize {
        let cell = |column: &ResultColumn| match &column.cells {
            Cells::Text(values) => values.iter().flatten().map(String::len).max(),
            _ => None,
        };
        self.columns
            .iter()
            .map(|column| column.name.len().max(cell(column).unwrap_or_default()))
            .max()
            .unwrap_or_default()
    }
}

/// SQLite's type affinity of a declared type (datatype3.html, 3.1), the
/// rules applied in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Affinity {
    Integer,
    Text,
    Blob,
    Real,
    Numeric,
}

fn affinity(declared: &str) -> Affinity {
    let declared = declared.to_ascii_uppercase();
    let has = |needle: &str| declared.contains(needle);
    if has("INT") {
        Affinity::Integer
    } else if has("CHAR") || has("CLOB") || has("TEXT") {
        Affinity::Text
    } else if has("BLOB") {
        Affinity::Blob
    } else if has("REAL") || has("FLOA") || has("DOUB") {
        Affinity::Real
    } else {
        Affinity::Numeric
    }
}

/// What a `STRING` column accepts: text only (`TEXT` affinity), or text and
/// blobs (`BLOB` affinity, and a type taken from a text or blob cell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextSource {
    TextOnly,
    TextOrBlob,
}

/// The column type a result column is built as, once known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Int64,
    Integer,
    Boolean,
    Float,
    Text(TextSource),
    Vector(u32),
}

impl Target {
    /// The type of a column declared `declared`; `store` tells the types that
    /// `SaveTable` declares apart from the other integers.
    fn resolve(
        name: &str,
        declared: Option<&str>,
        store: bool,
    ) -> Result<Option<Self>, SqliteFailure> {
        if let Some(declared) = declared.filter(|ty| crate::vector_column::is_declared_vector(ty)) {
            let size = crate::vector_column::declared_width(declared, name)?;
            return Ok(Some(Self::Vector(size)));
        }
        Ok(match declared.filter(|_| store) {
            Some(ty) if ty.eq_ignore_ascii_case("INT32") => Some(Self::Integer),
            Some(ty) if ty.eq_ignore_ascii_case("BOOLEAN") => Some(Self::Boolean),
            _ => Self::from_declared(declared),
        })
    }

    fn from_declared(declared: Option<&str>) -> Option<Self> {
        match declared
            .filter(|declared| !declared.trim().is_empty())
            .map(affinity)?
        {
            Affinity::Integer => Some(Self::Int64),
            Affinity::Text => Some(Self::Text(TextSource::TextOnly)),
            Affinity::Blob => Some(Self::Text(TextSource::TextOrBlob)),
            Affinity::Real => Some(Self::Float),
            Affinity::Numeric => None,
        }
    }

    fn from_cell(cell: ValueRef<'_>) -> Option<Self> {
        match cell {
            ValueRef::Null => None,
            ValueRef::Integer(_) => Some(Self::Int64),
            ValueRef::Real(_) => Some(Self::Float),
            ValueRef::Text(_) | ValueRef::Blob(_) => Some(Self::Text(TextSource::TextOrBlob)),
        }
    }

    fn empty(self) -> Cells {
        match self {
            Self::Int64 => Cells::Int64(Vec::new()),
            Self::Integer => Cells::Integer(Vec::new()),
            Self::Boolean => Cells::Boolean(Vec::new()),
            Self::Float => Cells::Float(Vec::new()),
            Self::Text(_) => Cells::Text(Vec::new()),
            Self::Vector(size) => Cells::Vector {
                size,
                values: Vec::new(),
            },
        }
    }
}

/// The `DataFrame` type and vector size (0 for a scalar) that `LoadTable`
/// gives a column; `None` when only its cells decide.
pub(crate) fn store_type(
    name: &str,
    declared: &str,
) -> Result<Option<(ColumnKind, u32)>, SqliteFailure> {
    Ok(Target::resolve(name, Some(declared), true)?.map(|target| {
        let size = if let Target::Vector(size) = target {
            size
        } else {
            0
        };
        (target.empty().kind(), size)
    }))
}

fn kind_name(cell: ValueRef<'_>) -> &'static str {
    match cell {
        ValueRef::Null => "NULL",
        ValueRef::Integer(_) => "INTEGER",
        ValueRef::Real(_) => "REAL",
        ValueRef::Text(_) => "TEXT",
        ValueRef::Blob(_) => "BLOB",
    }
}

/// Builds one result column cell by cell.
#[derive(Debug)]
struct ColumnBuilder {
    name: String,
    target: Option<Target>,
    /// `NULL` cells seen before the type was known (first-cell rule).
    leading_nulls: usize,
    cells: Option<Cells>,
}

impl ColumnBuilder {
    fn new(name: String, declared: Option<&str>, store: bool) -> Result<Self, SqliteFailure> {
        let target = Target::resolve(&name, declared, store)?;
        Ok(Self {
            name,
            target,
            leading_nulls: 0,
            cells: target.map(Target::empty),
        })
    }

    fn mismatch(&self, cell: ValueRef<'_>) -> SqliteFailure {
        SqliteFailure::TypeMismatch(crate::catalog::fill(
            "error.cell_type",
            &[("column", &self.name), ("cell", &kind_name(cell))],
        ))
    }

    fn push(&mut self, cell: ValueRef<'_>) -> Result<(), SqliteFailure> {
        if self.target.is_none() {
            let Some(target) = Target::from_cell(cell) else {
                self.leading_nulls += 1;
                return Ok(());
            };
            let mut cells = target.empty();
            for _ in 0..self.leading_nulls {
                push_null(&mut cells);
            }
            self.target = Some(target);
            self.cells = Some(cells);
        }
        let (Some(target), Some(cells)) = (self.target, self.cells.as_mut()) else {
            return Err(SqliteFailure::Internal(
                crate::catalog::text("error.builder_state").into(),
            ));
        };
        let accepted = match (target, cells, cell) {
            (_, cells, ValueRef::Null) => {
                push_null(cells);
                true
            }
            (Target::Int64, Cells::Int64(values), ValueRef::Integer(value))
            | (Target::Boolean, Cells::Boolean(values), ValueRef::Integer(value @ (0 | 1))) => {
                values.push(Some(value));
                true
            }
            (Target::Integer, Cells::Integer(values), ValueRef::Integer(value))
                if i32::try_from(value).is_ok() =>
            {
                values.push(Some(value));
                true
            }
            (Target::Float, Cells::Float(values), ValueRef::Real(value)) => {
                values.push(Some(value));
                true
            }
            (Target::Float, Cells::Float(values), ValueRef::Integer(value))
                if value.unsigned_abs() <= LARGEST_EXACT_FLOAT_INTEGER =>
            {
                #[allow(
                    clippy::cast_precision_loss,
                    reason = "exact: the magnitude is at most 2^53"
                )]
                values.push(Some(value as f64));
                true
            }
            (Target::Text(_), Cells::Text(values), ValueRef::Text(bytes))
            | (Target::Text(TextSource::TextOrBlob), Cells::Text(values), ValueRef::Blob(bytes)) => {
                match std::str::from_utf8(bytes) {
                    Ok(text) => {
                        values.push(Some(text.to_owned()));
                        true
                    }
                    Err(_) => false,
                }
            }
            (Target::Vector(size), Cells::Vector { values, .. }, ValueRef::Blob(bytes)) => {
                let vector = crate::vector_column::decode(size, bytes, &self.name)?;
                values.push(Some(vector));
                true
            }
            _ => false,
        };
        if accepted {
            Ok(())
        } else {
            Err(self.mismatch(cell))
        }
    }

    fn finish(self) -> ResultColumn {
        let cells = self
            .cells
            .unwrap_or_else(|| Cells::Text(vec![None; self.leading_nulls]));
        ResultColumn {
            name: self.name,
            cells,
        }
    }
}

fn push_null(cells: &mut Cells) {
    match cells {
        Cells::Int64(values) | Cells::Integer(values) | Cells::Boolean(values) => values.push(None),
        Cells::Float(values) => values.push(None),
        Cells::Text(values) => values.push(None),
        Cells::Vector { values, .. } => values.push(None),
    }
}

/// Collects the rows of a statement whose columns are `columns` (name and
/// declared type), refusing a repeated name, a cell its column does not
/// accept, and more rows than a `DataFrame` holds.
pub(crate) fn collect_rows(
    columns: &[(String, Option<String>)],
    rows: rusqlite::Rows<'_>,
) -> Result<QueryRows, SqliteFailure> {
    collect(columns, rows, false, MAX_VECTOR_COMPONENTS)
}

pub(crate) fn collect_store_rows(
    columns: &[(String, Option<String>)],
    rows: rusqlite::Rows<'_>,
) -> Result<QueryRows, SqliteFailure> {
    collect(columns, rows, true, MAX_VECTOR_COMPONENTS)
}

fn collect(
    columns: &[(String, Option<String>)],
    mut rows: rusqlite::Rows<'_>,
    store: bool,
    max_components: u64,
) -> Result<QueryRows, SqliteFailure> {
    let mut seen = HashSet::new();
    for (name, _) in columns {
        if !seen.insert(name.as_str()) {
            return Err(SqliteFailure::Misuse(crate::catalog::fill(
                "error.duplicate_column",
                &[("column", name)],
            )));
        }
    }
    let mut builders: Vec<ColumnBuilder> = columns
        .iter()
        .map(|(name, declared)| ColumnBuilder::new(name.clone(), declared.as_deref(), store))
        .collect::<Result<_, _>>()?;
    let mut row_count = 0_usize;
    let mut components = 0_u64;
    while let Some(row) = rows.next().map_err(SqliteFailure::from)? {
        if row_count == MAX_RESULT_ROWS {
            return Err(SqliteFailure::LimitExceeded(crate::catalog::fill(
                "error.row_limit",
                &[("max", &MAX_RESULT_ROWS)],
            )));
        }
        for (index, builder) in builders.iter_mut().enumerate() {
            let cell = row.get_ref(index).map_err(SqliteFailure::from)?;
            // A missing vector takes no component. The check comes before the
            // vector is allocated.
            if let (Some(Target::Vector(size)), ValueRef::Blob(_)) = (builder.target, cell) {
                components += u64::from(size);
                if components > max_components {
                    return Err(SqliteFailure::LimitExceeded(crate::catalog::fill(
                        "error.vector_budget",
                        &[("max", &max_components)],
                    )));
                }
            }
            builder.push(cell)?;
        }
        row_count += 1;
    }
    Ok(QueryRows {
        row_count,
        columns: builders.into_iter().map(ColumnBuilder::finish).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::{Affinity, affinity, collect};
    use crate::error::SqliteFailure;

    /// The budget counts the present vectors of every column and no `NULL`.
    #[test]
    fn vector_components_are_counted_over_the_whole_result() {
        let db = rusqlite::Connection::open_in_memory().expect("open");
        let mut statement = db
            .prepare("SELECT zeroblob(8), NULL UNION ALL SELECT NULL, zeroblob(12)")
            .expect("prepare");
        let columns = [
            ("a".to_owned(), Some("VECTOR BLOB(2)".to_owned())),
            ("b".to_owned(), Some("VECTOR BLOB(3)".to_owned())),
        ];
        let mut read = |max| collect(&columns, statement.query([]).expect("run"), false, max);
        assert_eq!(read(5).expect("within the budget").row_count, 2);
        assert!(matches!(read(4), Err(SqliteFailure::LimitExceeded(_))));
    }

    /// The examples of datatype3.html, section 3.1.1.
    #[test]
    fn declared_types_take_sqlite_affinity() {
        for (declared, expected) in [
            ("INT", Affinity::Integer),
            ("INTEGER", Affinity::Integer),
            ("TINYINT", Affinity::Integer),
            ("UNSIGNED BIG INT", Affinity::Integer),
            ("INT8", Affinity::Integer),
            ("CHARACTER(20)", Affinity::Text),
            ("VARCHAR(255)", Affinity::Text),
            ("NATIVE CHARACTER(70)", Affinity::Text),
            ("NVARCHAR(100)", Affinity::Text),
            ("TEXT", Affinity::Text),
            ("CLOB", Affinity::Text),
            ("BLOB", Affinity::Blob),
            ("REAL", Affinity::Real),
            ("DOUBLE", Affinity::Real),
            ("DOUBLE PRECISION", Affinity::Real),
            ("FLOAT", Affinity::Real),
            ("NUMERIC", Affinity::Numeric),
            ("DECIMAL(10,5)", Affinity::Numeric),
            ("BOOLEAN", Affinity::Numeric),
            ("DATE", Affinity::Numeric),
            ("DATETIME", Affinity::Numeric),
            // Rule 1 wins over rule 4 ("FLOATING POINT" contains "INT").
            ("FLOATING POINT", Affinity::Integer),
            // Rule 2 wins over rule 3 ("STRING" is NUMERIC, not TEXT).
            ("STRING", Affinity::Numeric),
        ] {
            assert_eq!(affinity(declared), expected, "{declared}");
        }
    }
}
