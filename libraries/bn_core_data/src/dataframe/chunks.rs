// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Chunks`: the pieces of a text as a table (`bndata.md`, "Pieces of a text").

use std::sync::Arc;

use bn_core_string::{ChunkSize, ChunkerState, MAX_STRING_BYTES};

use super::join::MAX_OUTPUT_CELLS;
use super::{DataFrameColumn, DataFrameResource};
use crate::StoredValue;
use crate::data_error::DataFailure;

/// The most bytes the `source` and `text` cells hold together.
pub(super) const MAX_CHUNK_BYTES: usize = 16 * MAX_STRING_BYTES;

const COLUMNS: [&str; 3] = ["source", "position", "text"];

const TOO_LARGE: DataFailure = DataFailure::ChunksTooLarge {
    cells: MAX_OUTPUT_CELLS,
    bytes: MAX_CHUNK_BYTES,
};

/// Whether a table of these rows and bytes passes a limit.
const fn is_too_large((rows, bytes): (usize, usize)) -> bool {
    rows > MAX_OUTPUT_CELLS / COLUMNS.len() || bytes > MAX_CHUNK_BYTES
}

/// The fewest rows and bytes the table of `text` can have; `None` when the bytes
/// pass `usize`. A repeated character takes one byte at least.
fn smallest_table(source: &str, text: &str, sizes: ChunkSize) -> Option<(usize, usize)> {
    let rows = sizes.fewest_pieces(text.chars().count());
    let repeated = rows.saturating_sub(1).checked_mul(sizes.overlap())?;
    let bytes = rows.checked_mul(source.len())?;
    let bytes = bytes.checked_add(repeated)?.checked_add(text.len())?;
    Some((rows, bytes))
}

/// The columns `source`, `position` and `text`, with a row for each piece of
/// `text`. A table that must pass the limits is refused before the text is cut;
/// any other is checked before each piece is copied.
///
/// # Errors
///
/// `InvalidChunkSize` for sizes outside the contract, and `ChunksTooLarge` for
/// a table past its limits.
pub fn chunk_text(
    source: &str,
    text: &str,
    size: i32,
    overlap: i32,
) -> Result<DataFrameResource<StoredValue>, DataFailure> {
    let sizes =
        ChunkSize::new(size, overlap).ok_or(DataFailure::InvalidChunkSize { size, overlap })?;
    if smallest_table(source, text, sizes).is_none_or(is_too_large) {
        return Err(TOO_LARGE);
    }
    let pieces = ChunkerState::new(Arc::from(text), sizes).map_err(|_| TOO_LARGE)?;
    let mut columns = COLUMNS.map(|name| DataFrameColumn {
        vector_size: None,
        scalar_type: Some(if name == "position" {
            super::ScalarType::Integer
        } else {
            super::ScalarType::String
        }),
        name: name.to_owned(),
        values: Vec::new(),
    });
    let mut bytes = 0_usize;
    for (row, piece) in pieces.enumerate() {
        let body = piece.text().unwrap_or_default();
        bytes = bytes
            .saturating_add(source.len())
            .saturating_add(body.len());
        if is_too_large((row + 1, bytes)) {
            return Err(TOO_LARGE);
        }
        let position = i64::try_from(piece.position()).map_err(|_| TOO_LARGE)?;
        let cells = [
            StoredValue::String(source.as_bytes().to_vec()),
            StoredValue::Integer(position),
            StoredValue::String(body.as_bytes().to_vec()),
        ];
        for (column, cell) in columns.iter_mut().zip(cells) {
            column.values.try_reserve(1).map_err(|_| TOO_LARGE)?;
            column.values.push(cell);
        }
    }
    Ok(DataFrameResource {
        columns: columns.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::{MAX_CHUNK_BYTES, TOO_LARGE, chunk_text};
    use crate::StoredValue;
    use crate::data_error::DataFailure;

    #[test]
    fn a_table_past_its_limits_is_refused_soon() {
        // One character forward for each row of a million: 16 TB of pieces.
        let text = "a".repeat(16 * 1024 * 1024);
        let refused = chunk_text("s", &text, 1_000_000, 999_999);
        assert_eq!(refused.err(), Some(TOO_LARGE));
        // More than 16,777,216 cells of one character each.
        assert_eq!(chunk_text("", &text, 1, 0).err(), Some(TOO_LARGE));
        // The source is copied into every row.
        let refused = chunk_text(&text, &"a".repeat(17), 1, 0);
        assert_eq!(refused.err(), Some(TOO_LARGE));
    }

    #[test]
    fn a_table_at_the_limit_of_bytes_is_given() {
        let source = "s".repeat(MAX_CHUNK_BYTES / 16 - 1);
        let frame = chunk_text(&source, &"a".repeat(16), 1, 0);
        assert_eq!(frame.map(|table| table.columns[2].values.len()), Ok(16));
    }

    #[test]
    fn an_empty_text_has_the_columns_and_no_row() {
        let frame = chunk_text("s", "", 3, 1).expect("a table");
        let names: Vec<_> = frame.columns.iter().map(|column| &column.name).collect();
        assert_eq!(names, ["source", "position", "text"]);
        assert!(frame.columns.iter().all(|column| column.values.is_empty()));
    }

    #[test]
    fn a_position_counts_characters() {
        let frame = chunk_text("s", "ação", 2, 0).expect("a table");
        assert_eq!(
            frame.columns[1].values,
            [StoredValue::Integer(0), StoredValue::Integer(2)]
        );
    }

    #[test]
    fn sizes_outside_the_contract_say_the_rule() {
        for (size, overlap) in [(0, 0), (3, -1), (3, 3)] {
            let failure = chunk_text("s", "abc", size, overlap).err();
            assert_eq!(
                failure,
                Some(DataFailure::InvalidChunkSize { size, overlap })
            );
        }
    }
}
