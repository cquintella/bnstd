// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNSqlite` prepared statements on `bni`, static `bnc` and
//! `bnc --dynamic-libraries`: values bound by position round-trip, never
//! enter the SQL text, and wrong bindings fail with the documented codes.

use bn_provider_test::Provider;

const SQLITE: Provider = Provider::new("bn_sqlite").with_companions(&["bn_data"]);

const BIND: &str = "IMPORT BNSqlite AS Sqlite
IMPORT BNData AS Data

FUNCTION Code(result AS VOID OR Error) AS INTEGER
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
    LET opened AS Sqlite.Connection OR Error = Sqlite.Open(\":memory:\")
    IF opened IS Sqlite.Connection THEN
        PRINT Code(opened.Exec(\"CREATE TABLE p(i INTEGER, b INTEGER, f REAL, s TEXT, n TEXT, w INTEGER)\"))
        LET prepared AS Sqlite.Statement OR Error = opened.Prepare(\"INSERT INTO p VALUES (?1, ?2, ?3, ?4, ?5, ?6)\")
        IF prepared IS Sqlite.Statement THEN
            PRINT Code(prepared.BindInteger(1, 42)), Code(prepared.BindBoolean(2, TRUE)), Code(prepared.BindFloat(3, 2.5))
            PRINT Code(prepared.BindString(4, \"x'); DROP TABLE p; --\")), Code(prepared.BindNull(5)), Code(prepared.BindInt64(6, 9007199254740993))
            PRINT Code(prepared.Exec()), opened.Changes(), Code(prepared.Exec()), opened.Changes()
            PRINT \"position 0\", Code(prepared.BindInteger(0, 1)) = Sqlite.MISUSE
            PRINT \"position 7\", Code(prepared.BindInteger(7, 1)) = Sqlite.MISUSE
            PRINT \"no rows\", QueryCode(prepared.Query()) = Sqlite.MISUSE
            PRINT Code(prepared.Reset())
            PRINT \"unbound\", Code(prepared.Exec()) = Sqlite.MISUSE
        END IF
        LET selected AS Sqlite.Statement OR Error = opened.Prepare(\"SELECT i, b, f, s, n, w FROM p WHERE i = ?1\")
        IF selected IS Sqlite.Statement THEN
            PRINT Code(selected.BindInteger(1, 42))
            LET q AS Data.DataFrame OR Error = selected.Query()
            IF q IS Data.DataFrame THEN
                PRINT q.RowCount(), q.GetInt64(0, \"i\"), q.GetInt64(0, \"b\"), q.GetFloat(1, \"f\")
                PRINT q.GetString(0, \"s\")
                PRINT q.GetString(0, \"n\") IS NA, q.GetInt64(1, \"w\")
            END IF
            IF q IS Error THEN
                PRINT \"query\", q.Code, q.Message
            END IF
            PRINT \"rows\", Code(selected.Exec()) = Sqlite.MISUSE
            PRINT Code(selected.BindInteger(1, 7)), QueryCode(selected.Query())
            PRINT \"two\", PrepareCode(opened.Prepare(\"SELECT 1; SELECT 2\")) = Sqlite.MISUSE
            PRINT \"syntax\", PrepareCode(opened.Prepare(\"SELEC 1\")) = Sqlite.SYNTAX_ERROR
            PRINT Code(opened.Close())
            PRINT \"closed\", QueryCode(selected.Query()) = Sqlite.CLOSED
            PRINT \"closed bind\", Code(selected.BindInteger(1, 1)) = Sqlite.CLOSED
            PRINT \"closed prepare\", PrepareCode(opened.Prepare(\"SELECT 1\")) = Sqlite.CLOSED
        END IF
    END IF
END FUNCTION
";

#[test]
fn bound_values_round_trip_and_wrong_bindings_fail() {
    SQLITE.assert_three_way_parity(
        "sqlite-bind",
        BIND,
        "0\n0 0 0\n0 0 0\n0 1 0 1\nposition 0 TRUE\nposition 7 TRUE\nno rows TRUE\n0\nunbound TRUE\n0\n2 42 1 2.5\nx'); DROP TABLE p; --\nTRUE 9007199254740993\nrows TRUE\n0 0\ntwo TRUE\nsyntax TRUE\n0\nclosed TRUE\nclosed bind TRUE\nclosed prepare TRUE\n",
    );
}
