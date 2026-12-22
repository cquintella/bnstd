// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Regression tests for `DATA-CSV-1` (`B364`): a final quoted empty CSV cell
//! is a record with and without a terminal newline, across `bni`, static `bnc`,
//! and `bnc --dynamic-libraries`.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const DATA: Provider = Provider::new("bn_data");

const PROGRAM: &str = r#"IMPORT BNData AS Data
IMPORT HOST.FileSystem AS FS

FUNCTION CheckOne(path AS STRING, hasHeader AS BOOLEAN) AS VOID
    LET file AS FS.File OR Error = FS.Open(path, FS.READ)
    IF file IS Error THEN
        PRINT "open-error", path, file.Code
        RETURN
    END IF
    LET frame AS Data.DataFrame OR Error = Data.ReadCSV(file, hasHeader, ",")
    file.Close()
    IF frame IS Error THEN
        PRINT "csv-error", path, frame.Code
        RETURN
    END IF
    LET rows AS INTEGER = frame.RowCount()
    LET cols AS INTEGER = frame.ColumnCount()
    IF rows > 0 THEN
        LET col AS STRING OR Error = frame.ColumnName(0)
        IF col IS STRING THEN
            LET cell AS STRING OR NA OR Error = frame.GetString(rows - 1, col)
            IF cell IS STRING THEN
                PRINT path, rows, cols, LEN(cell)
            ELSE
                PRINT path, rows, cols, "not-string"
            END IF
        END IF
    ELSE
        PRINT path, rows, cols, -1
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    CheckOne("no_lf.csv", TRUE)
    CheckOne("with_lf.csv", TRUE)
    CheckOne("with_crlf.csv", TRUE)
    CheckOne("single_no_lf.csv", FALSE)
    CheckOne("single_with_lf.csv", FALSE)
    CheckOne("two_col_empty.csv", TRUE)

    // Round-trip WriteCSV -> ReadCSV for a single-column quoted empty cell.
    LET df AS Data.DataFrame = NEW Data.DataFrame()
    LET vals AS STRING[1] = [""]
    df.AddStringColumn("name", vals)
    LET out AS FS.File OR Error = FS.Open("roundtrip.csv", FS.WRITE)
    IF out IS Error THEN
        PRINT "write-open-error", out.Code
        RETURN
    END IF
    LET wrote AS VOID OR Error = Data.WriteCSV(out, df, TRUE, ",")
    out.Close()
    IF wrote IS Error THEN
        PRINT "write-error", wrote.Code
        RETURN
    END IF
    CheckOne("roundtrip.csv", TRUE)
END FUNCTION
"#;

#[test]
fn quoted_empty_record_at_eof_survives_with_and_without_newline() {
    let dir = ScratchDir::new("data-csv-eof");
    let files = [
        ("no_lf.csv", "name\n\"\""),
        ("with_lf.csv", "name\n\"\"\n"),
        ("with_crlf.csv", "name\r\n\"\"\r\n"),
        ("single_no_lf.csv", "\"\""),
        ("single_with_lf.csv", "\"\"\n"),
        ("two_col_empty.csv", "a,b\n\"\",\"\""),
    ];
    for (name, content) in files {
        assert!(fs::write(dir.join(name), content).is_ok(), "write {name}");
    }
    let main = dir.join("main.bn");
    assert!(fs::write(&main, PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        "data-csv-eof",
        DATA.run_three_modes_in(&dir, "data-csv-eof", &main),
        "no_lf.csv 1 1 0\n\
         with_lf.csv 1 1 0\n\
         with_crlf.csv 1 1 0\n\
         single_no_lf.csv 1 1 0\n\
         single_with_lf.csv 1 1 0\n\
         two_col_empty.csv 1 2 0\n\
         roundtrip.csv 1 1 0\n",
    );
}
