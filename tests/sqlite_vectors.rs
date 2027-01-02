// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use bn_provider_test::Provider;

#[test]
fn vector_columns_preserve_their_components_and_missing_cells() {
    Provider::new("bn_sqlite")
        .with_companions(&["bn_data", "bn_string"])
        .assert_three_way_parity(
            "sqlite-vector-round-trip",
            r#"IMPORT BNData AS Data
IMPORT BNSqlite AS Sqlite

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Message
        STOP 1
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        STOP 1
    END IF
    Check(db.Exec("CREATE TABLE items (id INTEGER, v VECTOR BLOB(3))"))
    LET insert AS Sqlite.Statement OR Error = db.Prepare("INSERT INTO items VALUES (1, ?1)")
    IF insert IS Error THEN
        STOP 1
    END IF
    LET source AS FLOAT[3] = [0.1, -2.5, 3.25]
    Check(insert.BindVector(1, source))
    Check(insert.Exec())
    Check(db.Exec("INSERT INTO items VALUES (2, NULL)"))

    LET result AS Data.DataFrame OR Error = db.Query("SELECT v, length(v) AS bytes FROM items ORDER BY id")
    IF result IS Error THEN
        PRINT result.Message
        STOP 1
    END IF
    LET rounded AS FLOAT32 = 0.1
    LET buffer AS POINTER TO FLOAT[] = NEW FLOAT[3]
    Check(result.CopyVector(0, "v", buffer))
    PRINT buffer[0] = rounded AS FLOAT, buffer[1] = -2.5, buffer[2] = 3.25
    PRINT result.GetInt64(0, "bytes"), result.CountNA("v"), result.VectorSize("v")

    Check(db.Exec("INSERT INTO items VALUES (3, X'0000803F')"))
    LET bad AS Data.DataFrame OR Error = db.Query("SELECT v AS embedding FROM items")
    IF bad IS Error THEN
        PRINT bad.Code = Sqlite.TYPE_MISMATCH, LEN(bad.Cause) > 0
    END IF
END FUNCTION
"#,
            "TRUE TRUE TRUE\n12 1 3\nTRUE TRUE\n",
        );
}
