// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Join` of two `DataFrame` resources (bndata.md) over a flat hash index.

use std::collections::HashMap;

use super::{DataFrameColumn, DataFrameResource};
use crate::JoinKeySource;
use crate::data_error::DataFailure;

/// Maximum number of output cells a join may materialize before failing with
/// `DataFailure::AllocationTooLarge`.
const MAX_JOIN_CELLS: usize = 16 * 1024 * 1024;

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

fn add_output_rows(
    total: &mut usize,
    delta: usize,
    output_cols: usize,
    key_column: &str,
) -> Result<(), DataFailure> {
    let next_total = total
        .checked_add(delta)
        .ok_or_else(|| join_allocation_error(key_column))?;
    let cells = next_total
        .checked_mul(output_cols)
        .ok_or_else(|| join_allocation_error(key_column))?;
    if next_total > i32::MAX as usize || cells > MAX_JOIN_CELLS {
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
                values,
            });
        }
    }
    Ok(columns)
}

#[allow(clippy::too_many_arguments)]
fn push_joined_row<T: Clone>(
    columns: &mut [DataFrameColumn<T>],
    left: &DataFrameResource<T>,
    right: &DataFrameResource<T>,
    left_key: usize,
    right_key: usize,
    left_row: Option<usize>,
    right_row: Option<usize>,
    not_available: &T,
) {
    for (index, column) in left.columns.iter().enumerate() {
        let cell = match left_row {
            Some(row) => column.values[row].clone(),
            None if index == left_key => match right_row {
                Some(row) => right.columns[right_key].values[row].clone(),
                None => not_available.clone(),
            },
            None => not_available.clone(),
        };
        columns[index].values.push(cell);
    }
    let mut out_index = left.columns.len();
    for (index, column) in right.columns.iter().enumerate() {
        if index == right_key {
            continue;
        }
        let cell = match right_row {
            Some(row) => column.values[row].clone(),
            None => not_available.clone(),
        };
        columns[out_index].values.push(cell);
        out_index += 1;
    }
}

#[allow(clippy::too_many_lines)] // Join modes share schema validation and two-pass indexed shaping.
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
    let left_rows = left.columns.first().map_or(0, |column| column.values.len());
    let right_rows = right
        .columns
        .first()
        .map_or(0, |column| column.values.len());
    let output_cols = left.columns.len() + right.columns.len() - 1;

    match config.kind {
        DataFrameJoin::Right => {
            let RowIndex { head, next } = build_row_index(
                &left.columns[left_key].values,
                config.is_not_available,
                config.left_label,
            )?;
            let mut output_rows = 0usize;
            for right_row in 0..right_rows {
                let cell = &right.columns[right_key].values[right_row];
                let first = if (config.is_not_available)(cell) {
                    None
                } else {
                    cell.join_key().and_then(|key| head.get(&key).copied())
                };
                if let Some(mut cur) = first {
                    let mut count = 0usize;
                    while cur != NO_NEXT {
                        count += 1;
                        cur = next[cur];
                    }
                    add_output_rows(&mut output_rows, count, output_cols, config.right_label)?;
                } else {
                    add_output_rows(&mut output_rows, 1, output_cols, config.right_label)?;
                }
            }
            let mut columns = allocate_join_columns(left, right, right_key, output_rows)?;
            for right_row in 0..right_rows {
                let cell = &right.columns[right_key].values[right_row];
                let first = if (config.is_not_available)(cell) {
                    None
                } else {
                    cell.join_key().and_then(|key| head.get(&key).copied())
                };
                if let Some(mut cur) = first {
                    while cur != NO_NEXT {
                        push_joined_row(
                            &mut columns,
                            left,
                            right,
                            left_key,
                            right_key,
                            Some(cur),
                            Some(right_row),
                            config.not_available,
                        );
                        cur = next[cur];
                    }
                } else {
                    push_joined_row(
                        &mut columns,
                        left,
                        right,
                        left_key,
                        right_key,
                        None,
                        Some(right_row),
                        config.not_available,
                    );
                }
            }
            Ok(DataFrameResource { columns })
        }
        DataFrameJoin::Inner | DataFrameJoin::Left | DataFrameJoin::Full => {
            let RowIndex { head, next } = build_row_index(
                &right.columns[right_key].values,
                config.is_not_available,
                config.right_label,
            )?;
            let mut right_used = if matches!(config.kind, DataFrameJoin::Full) {
                let mut used = Vec::new();
                used.try_reserve_exact(right_rows)
                    .map_err(|_| join_allocation_error(config.right_label))?;
                used.resize(right_rows, false);
                used
            } else {
                Vec::new()
            };
            let mut output_rows = 0usize;
            for left_row in 0..left_rows {
                let cell = &left.columns[left_key].values[left_row];
                let first = if (config.is_not_available)(cell) {
                    None
                } else {
                    cell.join_key().and_then(|key| head.get(&key).copied())
                };
                if let Some(mut cur) = first {
                    let mut count = 0usize;
                    while cur != NO_NEXT {
                        if !right_used.is_empty() {
                            right_used[cur] = true;
                        }
                        count += 1;
                        cur = next[cur];
                    }
                    add_output_rows(&mut output_rows, count, output_cols, config.left_label)?;
                } else if !matches!(config.kind, DataFrameJoin::Inner) {
                    add_output_rows(&mut output_rows, 1, output_cols, config.left_label)?;
                }
            }
            if matches!(config.kind, DataFrameJoin::Full) {
                let unmatched = right_used.iter().filter(|&&used| !used).count();
                add_output_rows(&mut output_rows, unmatched, output_cols, config.right_label)?;
            }
            let mut columns = allocate_join_columns(left, right, right_key, output_rows)?;
            for left_row in 0..left_rows {
                let cell = &left.columns[left_key].values[left_row];
                let first = if (config.is_not_available)(cell) {
                    None
                } else {
                    cell.join_key().and_then(|key| head.get(&key).copied())
                };
                if let Some(mut cur) = first {
                    while cur != NO_NEXT {
                        push_joined_row(
                            &mut columns,
                            left,
                            right,
                            left_key,
                            right_key,
                            Some(left_row),
                            Some(cur),
                            config.not_available,
                        );
                        cur = next[cur];
                    }
                } else if !matches!(config.kind, DataFrameJoin::Inner) {
                    push_joined_row(
                        &mut columns,
                        left,
                        right,
                        left_key,
                        right_key,
                        Some(left_row),
                        None,
                        config.not_available,
                    );
                }
            }
            if matches!(config.kind, DataFrameJoin::Full) {
                for (right_row, used) in right_used.into_iter().enumerate() {
                    if !used {
                        push_joined_row(
                            &mut columns,
                            left,
                            right,
                            left_key,
                            right_key,
                            None,
                            Some(right_row),
                            config.not_available,
                        );
                    }
                }
            }
            Ok(DataFrameResource { columns })
        }
    }
}
