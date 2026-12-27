// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Data.Chunks` gives the pieces of `BNString.Chunker` as a table, on `bni`,
//! static `bnc` and `bnc --dynamic-libraries`.

#![allow(
    clippy::expect_used,
    reason = "a failure to prepare a case fails the test"
)]

use std::sync::Arc;

use bn_core_string::{ChunkSize, ChunkerState};
use bn_provider_test::Provider;

const DATA: Provider = Provider::new("bn_data");

const SHOW: &str = "\
IMPORT BNData AS Data

FUNCTION Show(text AS STRING, size AS INTEGER, overlap AS INTEGER) AS VOID
    LET pieces AS Data.DataFrame OR Error = Data.Chunks(\"rules.txt\", text, size, overlap)
    IF pieces IS Error THEN
        PRINT pieces.Code = Data.INVALID_ARGUMENT, pieces.Operation, pieces.Message
        RETURN
    END IF
    PRINT pieces.RowCount(), pieces.ColumnName(0), pieces.ColumnName(1), pieces.ColumnName(2)
    FOR row AS INTEGER = 0 TO pieces.RowCount() - 1
        PRINT pieces.GetString(row, \"source\"), pieces.GetInteger(row, \"position\"), pieces.GetString(row, \"text\")
    END FOR
END FUNCTION

";

/// The rows `Show` prints, from the one function that cuts a text.
fn shown(text: &str, size: i32, overlap: i32) -> String {
    let sizes = ChunkSize::new(size, overlap).expect("valid sizes");
    let pieces = ChunkerState::new(Arc::from(text), sizes).expect("a small text");
    let rows: Vec<_> = pieces
        .map(|piece| {
            let body = piece.text().expect("a piece");
            format!("rules.txt {} {body}\n", piece.position())
        })
        .collect();
    format!("{} source position text\n{}", rows.len(), rows.concat())
}

#[test]
fn chunks_are_the_pieces_of_a_chunker() {
    let cases = [
        ("One rule. Another rule. The end.", 20, 4),
        ("one two three", 9, 0),
        ("ação🙂é", 3, 1),
        ("abc", 2_147_483_647, 0),
        ("", 4, 2),
    ];
    let calls: Vec<String> = cases
        .iter()
        .map(|(text, size, overlap)| format!("    Show(\"{text}\", {size}, {overlap})\n"))
        .collect();
    let expected: Vec<String> = cases
        .iter()
        .map(|(text, size, overlap)| shown(text, *size, *overlap))
        .collect();
    assert!(expected[0].starts_with("3 source position text\nrules.txt 0 One rule. \n"));
    DATA.assert_three_way_parity(
        "chunks",
        &format!(
            "{SHOW}FUNCTION Start() AS VOID\n{}END FUNCTION\n",
            calls.concat()
        ),
        &expected.concat(),
    );
}

#[test]
fn chunks_refuse_sizes_outside_the_contract() {
    let cases = [(0, 0), (-1, 0), (3, -1), (3, 3), (3, 4)];
    let calls: Vec<String> = cases
        .iter()
        .map(|(size, overlap)| format!("    Show(\"abc\", {size}, {overlap})\n"))
        .collect();
    let expected: Vec<String> = cases
        .iter()
        .map(|(size, overlap)| {
            format!("TRUE BNData.Chunks cannot cut a text with size {size} and overlap {overlap}\n")
        })
        .collect();
    DATA.assert_three_way_parity(
        "chunks-sizes",
        &format!(
            "{SHOW}FUNCTION Start() AS VOID\n{}END FUNCTION\n",
            calls.concat()
        ),
        &expected.concat(),
    );
}

/// 16 MiB with an overlap close to the size would take terabytes.
#[test]
fn chunks_past_the_limit_are_an_error_and_the_program_goes_on() {
    DATA.assert_three_way_parity(
        "chunks-limit",
        "\
IMPORT BNData AS Data

FUNCTION Start() AS VOID
    LET text AS STRING = \"abcdefg \"
    FOR i AS INTEGER = 1 TO 21
        text = text + text
    END FOR
    LET pieces AS Data.DataFrame OR Error = Data.Chunks(\"s\", text, 1000000, 999999)
    IF pieces IS Error THEN
        PRINT pieces.Code = Data.ALLOCATION_TOO_LARGE
        PRINT pieces.Cause
    END IF
    LET usual AS Data.DataFrame OR Error = Data.Chunks(\"s\", text, 1000, 200)
    IF usual IS Data.DataFrame THEN
        PRINT usual.RowCount()
    END IF
END FUNCTION
",
        "TRUE\na table of pieces holds at most 16777216 cells and 268435456 bytes of text\n20972\n",
    );
}
