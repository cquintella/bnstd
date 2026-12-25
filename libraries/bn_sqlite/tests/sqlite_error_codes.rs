// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Regression tests for `SQLITE-CODES-1` (`B367`): incomplete SQL statements
//! return `SYNTAX_ERROR` (`8`) and excessive result columns return
//! `LIMIT_EXCEEDED` (`14`) across `Exec`, `Prepare`, and `Query` in all three
//! execution modes (`bni`, static `bnc`, `bnc --dynamic-libraries`).

use bn_provider_test::Provider;

const SQLITE: Provider = Provider::new("bn_sqlite").with_companions(&["bn_data"]);

const PROGRAM: &str = r#"IMPORT BNSqlite AS Sqlite
IMPORT BNData AS Data

FUNCTION ExecCode(result AS VOID OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION QueryCode(result AS Data.DataFrame OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION PrepareCode(result AS Sqlite.Statement OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION Start() AS VOID
    LET conn AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF conn IS Error THEN
        PRINT "open-failed", conn.Code
        RETURN
    END IF

    // Incomplete SQL -> SYNTAX_ERROR (8) across Exec, Prepare, Query.
    PRINT ExecCode(conn.Exec("SELECT 1 +")) = Sqlite.SYNTAX_ERROR
    PRINT PrepareCode(conn.Prepare("SELECT 1 +")) = Sqlite.SYNTAX_ERROR
    PRINT QueryCode(conn.Query("SELECT 1 +")) = Sqlite.SYNTAX_ERROR

    // Excessive result columns (2001 > SQLite's 2000-column limit) -> LIMIT_EXCEEDED (14).
    LET cols AS STRING = "1"
    FOR i = 2 TO 2001
        cols = cols + ",1"
    END FOR
    LET wide AS STRING = "SELECT " + cols
    PRINT ExecCode(conn.Exec(wide)) = Sqlite.LIMIT_EXCEEDED
    PRINT PrepareCode(conn.Prepare(wide)) = Sqlite.LIMIT_EXCEEDED
    PRINT QueryCode(conn.Query(wide)) = Sqlite.LIMIT_EXCEEDED

    // Unrecognized token / syntax error -> SYNTAX_ERROR (8).
    PRINT PrepareCode(conn.Prepare("SELEC 1")) = Sqlite.SYNTAX_ERROR
    PRINT QueryCode(conn.Query("SELECT @")) = Sqlite.SYNTAX_ERROR
    conn.Close()
END FUNCTION
"#;

#[test]
fn incomplete_sql_and_excessive_columns_return_contract_codes() {
    SQLITE.assert_three_way_parity(
        "sqlite-error-codes",
        PROGRAM,
        "TRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\n",
    );
}
