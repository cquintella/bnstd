// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension as _, params_from_iter};

use crate::catalog::{fill, text};
use crate::error::SqliteFailure;
use crate::rows::{QueryRows, collect_store_rows, store_type};
use crate::vector_column::{self, quoted_identifier};

#[derive(Debug, Default)]
pub struct WritePlan {
    columns: Vec<WriteColumn>,
}

#[derive(Debug)]
struct WriteColumn {
    name: String,
    declaration: String,
    cells: Vec<Value>,
}

impl WritePlan {
    /// Registers a column before adding any of its cells.
    ///
    /// # Errors
    /// Invalid names, types or dimensions.
    pub fn column(&mut self, name: &str, kind: &str, size: u32) -> Result<(), SqliteFailure> {
        quoted_identifier(name)?;
        let declaration = match kind {
            "BOOLEAN" => "BOOLEAN".to_owned(),
            "INTEGER" => "INT32".to_owned(),
            "INT64" => "INT64".to_owned(),
            "FLOAT" => "REAL".to_owned(),
            "STRING" => "TEXT".to_owned(),
            "VECTOR" => {
                crate::vector::check_dimensions(size as usize)?;
                fill("sql.store_vector_type", &[("size", &size)])
            }
            _ => return Err(shape_error()),
        };
        self.columns.push(WriteColumn {
            name: name.to_owned(),
            declaration,
            cells: Vec::new(),
        });
        Ok(())
    }

    /// Adds one cell to the most recently declared column.
    ///
    /// # Errors
    /// The plan has no column or the cell cannot be stored losslessly.
    pub fn cell(&mut self, value: Value) -> Result<(), SqliteFailure> {
        let column = self.columns.last_mut().ok_or_else(shape_error)?;
        if matches!(&value, Value::Real(real) if real.is_nan()) {
            return Err(SqliteFailure::TypeMismatch(
                text("error.store_nan").to_owned(),
            ));
        }
        column.cells.push(value);
        Ok(())
    }

    /// Adds a vector with the storage representation used by sqlite-vector.
    ///
    /// # Errors
    /// Invalid size or component, or a plan without a column.
    pub fn vector(
        &mut self,
        values: impl ExactSizeIterator<Item = f64>,
    ) -> Result<(), SqliteFailure> {
        self.cell(Value::Blob(vector_column::encode(values)?))
    }

    pub(crate) fn write(
        &self,
        db: &Connection,
        name: &str,
        append: bool,
        register_vectors: impl FnOnce() -> Result<(), SqliteFailure>,
    ) -> Result<(), SqliteFailure> {
        let table = quoted_identifier(name)?;
        if name.eq_ignore_ascii_case("_sqliteai_vector") {
            return Err(SqliteFailure::PolicyDenied(
                text("error.store_metadata").to_owned(),
            ));
        }
        let count = self.columns.first().ok_or_else(shape_error)?.cells.len();
        if self
            .columns
            .iter()
            .any(|column| column.cells.len() != count)
        {
            return Err(shape_error());
        }
        // The connection mutex spans the entire savepoint, including rollback.
        db.execute_batch(text("sql.store_savepoint"))?;
        let result = self
            .write_rows(db, name, &table, append, count)
            .and_then(|()| {
                if self
                    .columns
                    .iter()
                    .any(|column| vector_column::is_declared_vector(&column.declaration))
                {
                    register_vectors()?;
                }
                Ok(())
            })
            .and_then(|()| Ok(db.execute_batch(text("sql.store_release"))?));
        if result.is_err() && !db.is_autocommit() {
            db.execute_batch(text("sql.store_rollback"))?;
        }
        result
    }

    fn write_rows(
        &self,
        db: &Connection,
        name: &str,
        table: &str,
        append: bool,
        count: usize,
    ) -> Result<(), SqliteFailure> {
        let columns: Vec<String> = self
            .columns
            .iter()
            .map(|column| quoted_identifier(&column.name))
            .collect::<Result<_, _>>()?;
        let before = db.total_changes();
        if append {
            let mut schema = table_schema(db, name)?;
            // SQLite computes a generated column and refuses a value for it.
            schema.retain(|stored| !stored.generated);
            if schema.len() != self.columns.len() {
                return Err(shape_error());
            }
            for (stored, column) in schema.iter().zip(&self.columns) {
                let wanted = store_type(&column.name, &column.declaration)?;
                if stored.name != column.name
                    || store_type(&stored.name, &stored.declaration)? != wanted
                {
                    return Err(shape_error());
                }
                // SQLite would store a new rowid in place of the NULL.
                if stored.rowid && column.cells.contains(&Value::Null) {
                    return Err(SqliteFailure::ConstraintViolation(fill(
                        "error.store_rowid_null",
                        &[("column", &column.name)],
                    )));
                }
            }
            // A user trigger may use RAISE(ROLLBACK), which escapes a savepoint.
            if db.query_row(text("sql.store_has_triggers"), [name], |row| row.get(0))? {
                return Err(SqliteFailure::PolicyDenied(
                    text("error.store_triggers").to_owned(),
                ));
            }
        } else {
            let kind = db
                .query_row(text("sql.store_table_kind"), [name], |row| {
                    row.get::<_, String>(0)
                })
                .optional()?;
            if kind.is_some_and(|kind| kind != "table") {
                return Err(SqliteFailure::SchemaError(
                    text("error.store_table_kind").to_owned(),
                ));
            }
            db.execute(&fill("sql.store_drop_table", &[("table", &table)]), [])?;
            let definitions = columns
                .iter()
                .zip(&self.columns)
                .map(|(name, column)| format!("{name} {}", column.declaration))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = fill(
                "sql.store_create_table",
                &[("table", &table), ("columns", &definitions)],
            );
            db.execute(&sql, [])?;
        }
        let placeholders = vec!["?"; columns.len()].join(", ");
        let sql = fill(
            "sql.store_insert",
            &[
                ("table", &table),
                ("columns", &columns.join(", ")),
                ("values", &placeholders),
            ],
        );
        let mut insert = db.prepare(&sql)?;
        for row in 0..count {
            let values = self.columns.iter().map(|column| &column.cells[row]);
            if insert.execute(params_from_iter(values))? != 1 {
                return Err(SqliteFailure::ConstraintViolation(
                    text("error.store_side_effect").to_owned(),
                ));
            }
        }
        if db.total_changes() - before != count as u64 {
            return Err(SqliteFailure::ConstraintViolation(
                text("error.store_side_effect").to_owned(),
            ));
        }
        Ok(())
    }
}

fn shape_error() -> SqliteFailure {
    SqliteFailure::TypeMismatch(text("error.store_shape").to_owned())
}

/// One column that `SELECT *` returns.
pub(crate) struct StoredColumn {
    pub(crate) name: String,
    pub(crate) declaration: String,
    pub(crate) generated: bool,
    /// An alias of the rowid: a primary key that has no index of its own.
    pub(crate) rowid: bool,
}

impl StoredColumn {
    /// The name and declared type, as the row collector reads them.
    pub(crate) fn into_declared(self) -> (String, Option<String>) {
        (self.name, Some(self.declaration))
    }
}

pub(crate) fn table_schema(
    db: &Connection,
    name: &str,
) -> Result<Vec<StoredColumn>, SqliteFailure> {
    db.query_row(text("sql.vector_table"), [name], |row| {
        row.get::<_, bool>(0)
    })
    .optional()?
    .ok_or_else(|| {
        SqliteFailure::SchemaError(fill("error.vector_table_missing", &[("table", &name)]))
    })?;
    let mut statement = db.prepare(text("sql.store_schema"))?;
    let columns = statement.query_map([name], |row| {
        Ok(StoredColumn {
            name: row.get(0)?,
            declaration: row.get(1)?,
            generated: row.get(2)?,
            rowid: row.get(3)?,
        })
    })?;
    Ok(columns.collect::<Result<_, _>>()?)
}

pub(crate) fn load(db: &Connection, name: &str) -> Result<QueryRows, SqliteFailure> {
    let table = quoted_identifier(name)?;
    let schema = table_schema(db, name)?;
    let columns = schema
        .into_iter()
        .map(StoredColumn::into_declared)
        .collect::<Vec<_>>();
    let names = columns
        .iter()
        .map(|(name, _)| quoted_identifier(name))
        .collect::<Result<Vec<_>, _>>()?;
    let sql = fill(
        "sql.store_select",
        &[("table", &table), ("columns", &names.join(", "))],
    );
    let mut statement = db.prepare(&sql)?;
    collect_store_rows(&columns, statement.query([])?)
}

pub(crate) fn rowid_alias(db: &Connection, name: &str) -> Result<Option<String>, SqliteFailure> {
    // Any column can shadow an alias, a hidden or generated one included.
    db.query_row(text("sql.store_rowid"), [name], |row| row.get(0))
        .optional()
        .map_err(SqliteFailure::from)
}
