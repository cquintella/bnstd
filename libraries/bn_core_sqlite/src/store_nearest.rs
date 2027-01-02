// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use bn_core_math::{Values, cosine_similarity_values};
use rusqlite::{Connection, Rows, params, types::ValueRef};

use crate::catalog::{fill, text};
use crate::error::SqliteFailure;
use crate::rows::{Cells, QueryRows, ResultColumn, collect_store_rows};
use crate::table_store::{StoredColumn, rowid_alias, table_schema};
use crate::vector_column::{decode, encode, quoted_identifier};

const SCORE: &str = "score";

struct RankedRow {
    id: i64,
    score: f64,
}

impl Ord for RankedRow {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.id.cmp(&other.id))
    }
}

impl PartialOrd for RankedRow {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for RankedRow {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for RankedRow {}

#[derive(Debug)]
pub struct Search {
    pub table: String,
    pub column: String,
    pub model: String,
    pub limit: usize,
}

impl Search {
    /// Captures the arguments other than the query vector.
    ///
    /// # Errors
    /// Invalid identifiers or a nonpositive limit.
    pub fn new(table: &str, column: &str, model: &str, limit: i64) -> Result<Self, SqliteFailure> {
        quoted_identifier(table)?;
        quoted_identifier(column)?;
        let limit = usize::try_from(limit)
            .ok()
            .filter(|limit| (1..=crate::rows::MAX_RESULT_ROWS).contains(limit))
            .ok_or_else(|| SqliteFailure::Misuse(text("error.store_limit").to_owned()))?;
        Ok(Self {
            table: table.to_owned(),
            column: column.to_owned(),
            model: model.to_owned(),
            limit,
        })
    }

    pub(crate) fn run(
        &self,
        db: &Connection,
        width: u32,
        query: &impl Values,
    ) -> Result<QueryRows, SqliteFailure> {
        let columns = table_schema(db, &self.table)?;
        if columns
            .iter()
            .any(|stored| stored.name.eq_ignore_ascii_case(SCORE))
        {
            return Err(SqliteFailure::SchemaError(
                text("error.store_score").to_owned(),
            ));
        }
        let model_name = format!("{}_model", self.column);
        let model = columns
            .iter()
            .find(|stored| stored.name.eq_ignore_ascii_case(&model_name))
            .ok_or_else(|| {
                SqliteFailure::SchemaError(fill(
                    "error.store_model_column",
                    &[("column", &model_name)],
                ))
            })?;

        let rowid = rowid_alias(db, &self.table)?.ok_or_else(|| {
            SqliteFailure::SchemaError(fill("error.vector_rowid", &[("table", &self.table)]))
        })?;
        let table = quoted_identifier(&self.table)?;
        let column = quoted_identifier(&self.column)?;
        let model = quoted_identifier(&model.name)?;
        let scores = self.find_scores(db, [&table, &column, &model, &rowid], width, query)?;

        let fields = columns
            .iter()
            .map(|stored| Ok(format!("src.{}", quoted_identifier(&stored.name)?)))
            .collect::<Result<Vec<_>, SqliteFailure>>()?
            .join(", ");
        let sql = fill(
            "sql.store_fetch",
            &[("table", &table), ("columns", &fields), ("rowid", &rowid)],
        );
        let mut ids = String::from("[");
        for row in &scores {
            if ids.len() > 1 {
                ids.push(',');
            }
            ids.push_str(&row.id.to_string());
        }
        ids.push(']');
        let mut statement = db.prepare(&sql)?;
        let cols: Vec<_> = columns
            .into_iter()
            .map(StoredColumn::into_declared)
            .collect();
        let mut result = collect_store_rows(&cols, statement.query([ids])?)?;
        if result.row_count != scores.len() {
            return Err(SqliteFailure::Internal(
                text("error.store_missing_hit").to_owned(),
            ));
        }
        result.columns.push(ResultColumn {
            name: SCORE.to_owned(),
            cells: Cells::Float(scores.into_iter().map(|row| Some(row.score)).collect()),
        });
        Ok(result)
    }

    fn find_scores(
        &self,
        db: &Connection,
        [table, column, model, rowid]: [&str; 4],
        width: u32,
        query: &impl Values,
    ) -> Result<Vec<RankedRow>, SqliteFailure> {
        let scale = query.clone().map(f64::abs).fold(0.0, f64::max);
        if query.len() != width as usize || scale == 0.0 || !query.clone().all(f64::is_finite) {
            return Err(SqliteFailure::TypeMismatch(
                text("error.store_query").to_owned(),
            ));
        }
        let names: [(&str, &dyn std::fmt::Display); 4] = [
            ("table", &table),
            ("column", &column),
            ("model", &model),
            ("rowid", &rowid),
        ];
        if self.can_stream(db, rowid)? {
            let options = format!("type=FLOAT32,dimension={width},distance=COSINE");
            // The extension caches dimensions for the lifetime of a connection.
            // A table that was replaced can have a new width.
            let initialized = db.query_row(
                text("sql.store_vector_init"),
                params![self.table, self.column, options],
                |_| Ok(()),
            );
            if initialized.is_ok() {
                let probe = encode(query.clone().map(|component| component / scale))?;
                let sql = fill("sql.store_stream", &names);
                let mut statement = db.prepare(&sql)?;
                let rows = statement.query(params![self.table, self.column, probe])?;
                return self.score(rows, width, query);
            }
        }
        let sql = fill("sql.store_scan", &names);
        let mut statement = db.prepare(&sql)?;
        self.score(statement.query([])?, width, query)
    }

    fn can_stream(&self, db: &Connection, rowid: &str) -> Result<bool, SqliteFailure> {
        // sqlite-vector uses the unqualified name and literal rowid internally.
        // Its initialization also uses a fixed-size SQL buffer.
        if rowid != "rowid" || self.table.len() > 512 {
            return Ok(false);
        }
        let unsafe_schema = db.query_row(
            text("sql.store_stream_conflict"),
            params![self.table, self.column],
            |row| row.get::<_, bool>(0),
        )?;
        Ok(!unsafe_schema)
    }

    fn score(
        &self,
        mut rows: Rows<'_>,
        width: u32,
        query: &impl Values,
    ) -> Result<Vec<RankedRow>, SqliteFailure> {
        // Keep the worst retained hit at the top. The SQLite cursor can scan
        // the full table while the heap holds at most the requested row count.
        let mut scores = BinaryHeap::new();
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            if !matches!(row.get_ref(2)?, ValueRef::Text(model) if model == self.model.as_bytes()) {
                return Err(SqliteFailure::TypeMismatch(fill(
                    "error.store_model",
                    &[("row", &id), ("model", &self.model)],
                )));
            }
            let values = decode(
                width,
                row.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?,
                &self.column,
            )?;
            let score = cosine_similarity_values(values.into_iter().map(f64::from), query.clone())
                .unwrap_or(f64::NAN);
            if score.is_nan() {
                return Err(SqliteFailure::TypeMismatch(fill(
                    "error.store_zero_vector",
                    &[("row", &id), ("column", &self.column)],
                )));
            }
            let hit = RankedRow { id, score };
            if scores.len() < self.limit {
                scores.try_reserve(1).map_err(|_| {
                    SqliteFailure::LimitExceeded(text("error.vector_allocation").to_owned())
                })?;
                scores.push(hit);
            } else if let Some(mut worst) = scores.peek_mut()
                && hit < *worst
            {
                *worst = hit;
            }
        }
        Ok(scores.into_sorted_vec())
    }
}
