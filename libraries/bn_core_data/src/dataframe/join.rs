// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Join` of two `DataFrame` resources (bndata.md) over a flat hash index.

use std::collections::HashMap;

use super::{DataFrameColumn, DataFrameResource};
use crate::JoinKeySource;
use crate::data_error::DataFailure;

/// Maximum number of output cells a join or `Chunks` may materialize before failing with
/// `DataFailure::AllocationTooLarge`.
pub(super) const MAX_OUTPUT_CELLS: usize = 16 * 1024 * 1024;

/// Sentinel for the end of a flat hash-index row chain.
const NO_NEXT: usize = usize::MAX;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataFrameJoin {
    Inner,
    Left,
    Right,
    Full,
}

#[derive(Debug)]
pub struct DataFrameJoinConfig<'a, T> {
    pub left_label: &'a str,
    pub right_label: &'a str,
    pub kind: DataFrameJoin,
    pub is_not_available: fn(&T) -> bool,
    pub not_available: &'a T,
}

fn join_allocation_error(column: &str) -> DataFailure {
    DataFailure::AllocationTooLarge {
        column: column.to_owned(),
        statistic: "Join".into(),
    }
}

struct RowIndex<K> {
    head: HashMap<K, usize>,
    next: Vec<usize>,
}

impl<K: std::hash::Hash + Eq> RowIndex<K> {
    /// The rows whose key is `key`, in ascending order.
    fn rows(&self, key: Option<K>) -> impl Iterator<Item = usize> {
        let first = key.and_then(|key| self.head.get(&key).copied());
        std::iter::successors(first, |&row| {
            Some(self.next[row]).filter(|next| *next != NO_NEXT)
        })
    }
}

/// Builds a flat singly-linked hash index (`head` + `next`) over `values`.
/// Iterating in reverse ensures walking `head[key] -> next[...]` visits
/// matching rows in ascending order with zero per-key `Vec` allocations.
fn build_row_index<'a, T: JoinKeySource>(
    values: &'a [T],
    is_not_available: fn(&T) -> bool,
    key_column: &str,
) -> Result<RowIndex<T::Key<'a>>, DataFailure> {
    let mut next = Vec::new();
    next.try_reserve_exact(values.len())
        .map_err(|_| join_allocation_error(key_column))?;
    next.resize(values.len(), NO_NEXT);
    let mut head: HashMap<T::Key<'a>, usize> = HashMap::new();
    head.try_reserve(values.len())
        .map_err(|_| join_allocation_error(key_column))?;
    for row in (0..values.len()).rev() {
        let cell = &values[row];
        if is_not_available(cell) {
            continue;
        }
        if let Some(key) = cell.join_key()
            && let Some(previous) = head.insert(key, row)
        {
            next[row] = previous;
        }
    }
    Ok(RowIndex { head, next })
}

/// Counts one more output row, refused past the allocation bound.
fn add_output_row(
    total: &mut usize,
    output_cols: usize,
    key_column: &str,
) -> Result<(), DataFailure> {
    let next_total = total
        .checked_add(1)
        .ok_or_else(|| join_allocation_error(key_column))?;
    let cells = next_total
        .checked_mul(output_cols)
        .ok_or_else(|| join_allocation_error(key_column))?;
    if next_total > i32::MAX as usize || cells > MAX_OUTPUT_CELLS {
        return Err(join_allocation_error(key_column));
    }
    *total = next_total;
    Ok(())
}

fn allocate_join_columns<T>(
    left: &DataFrameResource<T>,
    right: &DataFrameResource<T>,
    right_key: usize,
    output_rows: usize,
) -> Result<Vec<DataFrameColumn<T>>, DataFailure> {
    let total_cols = left.columns.len() + right.columns.len() - 1;
    let mut columns = Vec::new();
    columns
        .try_reserve_exact(total_cols)
        .map_err(|_| join_allocation_error(""))?;
    for column in &left.columns {
        let mut values = Vec::new();
        values
            .try_reserve_exact(output_rows)
            .map_err(|_| join_allocation_error(&column.name))?;
        columns.push(DataFrameColumn {
            name: column.name.clone(),
            vector_size: column.vector_size,
            scalar_type: column.scalar_type,
            values,
        });
    }
    for (index, column) in right.columns.iter().enumerate() {
        if index != right_key {
            let mut values = Vec::new();
            values
                .try_reserve_exact(output_rows)
                .map_err(|_| join_allocation_error(&column.name))?;
            columns.push(DataFrameColumn {
                name: column.name.clone(),
                vector_size: column.vector_size,
                scalar_type: column.scalar_type,
                values,
            });
        }
    }
    Ok(columns)
}

/// One checked join of two frames.
struct Join<'a, T> {
    left: &'a DataFrameResource<T>,
    right: &'a DataFrameResource<T>,
    left_key: usize,
    right_key: usize,
    config: &'a DataFrameJoinConfig<'a, T>,
}

impl<T: Clone + JoinKeySource> Join<'_, T> {
    /// Calls `emit` with the left and the right row of each output row, in order.
    /// An outer row without a match has no partner.
    fn each_row(
        &self,
        mut emit: impl FnMut(Option<usize>, Option<usize>) -> Result<(), DataFailure>,
    ) -> Result<(), DataFailure> {
        let config = self.config;
        let left = &self.left.columns[self.left_key].values;
        let right = &self.right.columns[self.right_key].values;
        let walks_right = config.kind == DataFrameJoin::Right;
        let (walked, indexed, indexed_label) = if walks_right {
            (right, left, config.left_label)
        } else {
            (left, right, config.right_label)
        };
        let index = build_row_index(indexed, config.is_not_available, indexed_label)?;
        // The right rows that a full join still owes.
        let mut is_matched = Vec::new();
        if config.kind == DataFrameJoin::Full {
            is_matched
                .try_reserve_exact(right.len())
                .map_err(|_| join_allocation_error(config.right_label))?;
            is_matched.resize(right.len(), false);
        }
        for (row, cell) in walked.iter().enumerate() {
            let key = if (config.is_not_available)(cell) {
                None
            } else {
                cell.join_key()
            };
            let mut partners = index.rows(key).peekable();
            if partners.peek().is_none() && config.kind != DataFrameJoin::Inner {
                if walks_right {
                    emit(None, Some(row))?;
                } else {
                    emit(Some(row), None)?;
                }
            }
            for partner in partners {
                if let Some(is_matched) = is_matched.get_mut(partner) {
                    *is_matched = true;
                }
                if walks_right {
                    emit(Some(partner), Some(row))?;
                } else {
                    emit(Some(row), Some(partner))?;
                }
            }
        }
        for (row, is_matched) in is_matched.into_iter().enumerate() {
            if !is_matched {
                emit(None, Some(row))?;
            }
        }
        Ok(())
    }

    /// The number of output rows, refused when they pass the allocation bound.
    fn output_rows(&self) -> Result<usize, DataFailure> {
        let output_cols = self.left.columns.len() + self.right.columns.len() - 1;
        let mut total = 0;
        self.each_row(|left_row, _| {
            let walked = if self.config.kind == DataFrameJoin::Right || left_row.is_none() {
                self.config.right_label
            } else {
                self.config.left_label
            };
            add_output_row(&mut total, output_cols, walked)
        })?;
        Ok(total)
    }

    /// Adds the output row of `left_row` and `right_row` to `columns`.
    fn push_row(
        &self,
        columns: &mut [DataFrameColumn<T>],
        left_row: Option<usize>,
        right_row: Option<usize>,
    ) {
        let cell = |column: &DataFrameColumn<T>, row: Option<usize>| {
            row.map_or(self.config.not_available, |row| &column.values[row])
                .clone()
        };
        let (from_left, from_right) = columns.split_at_mut(self.left.columns.len());
        for (index, (output, column)) in from_left.iter_mut().zip(&self.left.columns).enumerate() {
            // The key column comes from the right when there is no left row.
            output
                .values
                .push(if left_row.is_none() && index == self.left_key {
                    cell(&self.right.columns[self.right_key], right_row)
                } else {
                    cell(column, left_row)
                });
        }
        let not_key = |(index, column)| (index != self.right_key).then_some(column);
        let others = self.right.columns.iter().enumerate().filter_map(not_key);
        for (output, column) in from_right.iter_mut().zip(others) {
            output.values.push(cell(column, right_row));
        }
    }
}

/// Joins two typed `DataFrame` resources using a flat hash index while
/// preserving the selected outer side, duplicate order, `NA` non-matching, and
/// bounded output growth.
///
/// # Errors
///
/// Returns an error when a key column is missing, the output would contain a
/// duplicate non-key column label, or the materialized output exceeds the
/// allocation bound.
pub fn join_dataframes<T: Clone + JoinKeySource>(
    left: &DataFrameResource<T>,
    right: &DataFrameResource<T>,
    config: &DataFrameJoinConfig<'_, T>,
) -> Result<DataFrameResource<T>, DataFailure> {
    let Some(left_key) = left
        .columns
        .iter()
        .position(|column| column.name == config.left_label)
    else {
        return Err(DataFailure::KeyColumnNotFound {
            key: config.left_label.to_string(),
            side: "left",
        });
    };
    let Some(right_key) = right
        .columns
        .iter()
        .position(|column| column.name == config.right_label)
    else {
        return Err(DataFailure::KeyColumnNotFound {
            key: config.right_label.to_string(),
            side: "right",
        });
    };
    for key in [&left.columns[left_key], &right.columns[right_key]] {
        if key.vector_size.is_some() {
            return Err(DataFailure::VectorColumn(key.name.clone()));
        }
    }
    if let Some(dup) = right
        .columns
        .iter()
        .enumerate()
        .find_map(|(index, column)| {
            if index != right_key && left.columns.iter().any(|left| left.name == column.name) {
                Some(column.name.clone())
            } else {
                None
            }
        })
    {
        return Err(DataFailure::DuplicateColumn(dup));
    }
    let join = Join {
        left,
        right,
        left_key,
        right_key,
        config,
    };
    let mut columns = allocate_join_columns(left, right, right_key, join.output_rows()?)?;
    join.each_row(|left_row, right_row| {
        join.push_row(&mut columns, left_row, right_row);
        Ok(())
    })?;
    Ok(DataFrameResource { columns })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NA: i32 = -1;

    fn frame(columns: &[(&str, &[i32])]) -> DataFrameResource<i32> {
        let columns = columns.iter().map(|(name, values)| DataFrameColumn {
            vector_size: None,
            scalar_type: None,
            name: (*name).to_owned(),
            values: values.to_vec(),
        });
        DataFrameResource {
            columns: columns.collect(),
        }
    }

    fn join(
        left: &DataFrameResource<i32>,
        right: &DataFrameResource<i32>,
        kind: DataFrameJoin,
    ) -> Result<DataFrameResource<i32>, DataFailure> {
        let config = DataFrameJoinConfig {
            left_label: "a",
            right_label: "b",
            kind,
            is_not_available: |value| *value == NA,
            not_available: &NA,
        };
        join_dataframes(left, right, &config)
    }

    /// The rows of the join of two frames with repeated and missing keys.
    fn rows(kind: DataFrameJoin) -> Vec<[i32; 3]> {
        let left = frame(&[("a", &[1, 2, 2, NA]), ("l", &[10, 20, 21, 30])]);
        let right = frame(&[("b", &[2, 3, 2, NA]), ("r", &[200, 300, 201, 400])]);
        let joined = join(&left, &right, kind).unwrap();
        let names: Vec<_> = joined.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["a", "l", "r"]);
        (0..joined.columns[0].values.len())
            .map(|row| [0, 1, 2].map(|column| joined.columns[column].values[row]))
            .collect()
    }

    const MATCHED: [[i32; 3]; 4] = [[2, 20, 200], [2, 20, 201], [2, 21, 200], [2, 21, 201]];

    #[test]
    fn each_kind_keeps_its_rows_and_their_order() {
        assert_eq!(rows(DataFrameJoin::Inner), MATCHED);
        let left = [&[[1, 10, NA]], &MATCHED[..], &[[NA, 30, NA]]].concat();
        assert_eq!(rows(DataFrameJoin::Left), left);
        let full = [&left[..], &[[3, NA, 300], [NA, NA, 400]]].concat();
        assert_eq!(rows(DataFrameJoin::Full), full);
        let right = [
            [2, 20, 200],
            [2, 21, 200],
            [3, NA, 300],
            [2, 20, 201],
            [2, 21, 201],
            [NA, NA, 400],
        ];
        assert_eq!(rows(DataFrameJoin::Right), right);
    }

    #[test]
    fn a_join_past_the_cell_limit_names_the_key_it_walked() {
        let same = vec![7; 2400];
        let left = frame(&[("a", &same), ("l", &same)]);
        let right = frame(&[("b", &same), ("r", &same)]);
        for (kind, key) in [
            (DataFrameJoin::Inner, "a"),
            (DataFrameJoin::Left, "a"),
            (DataFrameJoin::Full, "a"),
            (DataFrameJoin::Right, "b"),
        ] {
            let failure = join(&left, &right, kind).unwrap_err();
            assert!(
                matches!(&failure, DataFailure::AllocationTooLarge { column, .. } if column == key),
                "{kind:?}: {failure:?}"
            );
        }
    }
}
