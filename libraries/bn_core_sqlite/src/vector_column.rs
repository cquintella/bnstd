// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use rusqlite::{Connection, OptionalExtension as _};

use crate::catalog::{fill, text};
use crate::error::SqliteFailure;

/// Largest dimension accepted by the statically linked vector extension.
pub(super) const MAX_DIMENSIONS: u32 = 1 << 24;
pub(crate) const COMPONENT_BYTES: u32 = 4;

pub(crate) fn is_declared_vector(declaration: &str) -> bool {
    declaration
        .trim_start()
        .split(|c: char| c.is_ascii_whitespace() || c == '(')
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("VECTOR"))
}

pub(crate) fn declared_width(declaration: &str, column: &str) -> Result<u32, SqliteFailure> {
    width(declaration).ok_or_else(|| {
        SqliteFailure::TypeMismatch(fill("error.vector_declared_type", &[("column", &column)]))
    })
}

fn width(declaration: &str) -> Option<u32> {
    let (kind, size) = declaration.trim().split_once('(')?;
    let mut words = kind.split_ascii_whitespace();
    if !words.next()?.eq_ignore_ascii_case("VECTOR")
        || !words.next()?.eq_ignore_ascii_case("BLOB")
        || words.next().is_some()
    {
        return None;
    }
    let size = size.strip_suffix(')')?.trim().parse().ok()?;
    (1..=MAX_DIMENSIONS).contains(&size).then_some(size)
}

/// Quotes one SQLite identifier, including names containing whitespace and quotes.
pub(crate) fn quoted_identifier(name: &str) -> Result<String, SqliteFailure> {
    if name.is_empty() || name.contains('\0') {
        return Err(SqliteFailure::Misuse(
            text("error.vector_identifier").to_owned(),
        ));
    }
    Ok(format!("\"{}\"", name.replace('"', "\"\"")))
}

pub(crate) fn metadata_exists(db: &Connection) -> Result<bool, SqliteFailure> {
    db.query_row(text("sql.vector_metadata_exists"), [], |row| row.get(0))
        .map_err(SqliteFailure::from)
}

pub(crate) fn validate(db: &Connection, table: &str, column: &str) -> Result<u32, SqliteFailure> {
    let table_name = quoted_identifier(table)?;
    let column_name = quoted_identifier(column)?;
    let without_rowid = db
        .query_row(text("sql.vector_table"), [table], |row| {
            row.get::<_, bool>(0)
        })
        .optional()
        .map_err(SqliteFailure::from)?
        .ok_or_else(|| {
            SqliteFailure::SchemaError(fill("error.vector_table_missing", &[("table", &table)]))
        })?;
    if without_rowid {
        return Err(SqliteFailure::SchemaError(fill(
            "error.vector_rowid",
            &[("table", &table)],
        )));
    }

    let declaration: String = db
        .query_row(text("sql.vector_declared_type"), [table, column], |row| {
            row.get(0)
        })
        .optional()
        .map_err(SqliteFailure::from)?
        .ok_or_else(|| {
            SqliteFailure::SchemaError(fill(
                "error.vector_column_missing",
                &[("table", &table), ("column", &column)],
            ))
        })?;
    let size = declared_width(&declaration, column)?;
    let sql = fill(
        "sql.vector_bad_cell",
        &[("table", &table_name), ("column", &column_name)],
    );
    let bytes = size * COMPONENT_BYTES;
    let bad = db
        .query_row(&sql, [bytes], |row| row.get::<_, bool>(0))
        .map_err(SqliteFailure::from)?;
    if bad {
        return Err(SqliteFailure::TypeMismatch(fill(
            "error.vector_cell",
            &[("column", &column), ("bytes", &bytes)],
        )));
    }
    Ok(size)
}

/// Encodes the stored bits in little-endian order.
pub(crate) fn encode(values: impl ExactSizeIterator<Item = f64>) -> Result<Vec<u8>, SqliteFailure> {
    let count = values.len();
    crate::vector::check_dimensions(count)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(count * COMPONENT_BYTES as usize)
        .map_err(|_| SqliteFailure::LimitExceeded(text("error.vector_allocation").to_owned()))?;
    for value in values {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "SQLite stores the rounded FLOAT32 bits"
        )]
        let value = value as f32;
        if !value.is_finite() {
            return Err(SqliteFailure::TypeMismatch(
                text("error.vector_component").to_owned(),
            ));
        }
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    Ok(bytes)
}

pub(crate) fn decode(size: u32, bytes: &[u8], column: &str) -> Result<Vec<f32>, SqliteFailure> {
    let wanted = size * COMPONENT_BYTES;
    if bytes.len() != wanted as usize {
        return Err(SqliteFailure::TypeMismatch(fill(
            "error.vector_cell",
            &[("column", &column), ("bytes", &wanted)],
        )));
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(size as usize)
        .map_err(|_| SqliteFailure::LimitExceeded(text("error.vector_allocation").to_owned()))?;
    for bits in bytes.as_chunks::<{ COMPONENT_BYTES as usize }>().0 {
        let value = f32::from_le_bytes(*bits);
        if !value.is_finite() {
            return Err(SqliteFailure::TypeMismatch(fill(
                "error.vector_cell_component",
                &[("column", &column)],
            )));
        }
        result.push(value);
    }
    Ok(result)
}
