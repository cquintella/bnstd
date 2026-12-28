// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use bn_provider_test::Provider;

#[test]
fn exact_order_scores_and_model_checks_match_the_in_memory_search() {
    Provider::new("bn_sqlite")
        .with_companions(&["bn_data", "bn_string"])
        .assert_three_way_parity(
            "sqlite-store-nearest",
            r#"IMPORT BNData AS Data
IMPORT BNSqlite AS Sqlite

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Message
        STOP 1
    END IF
END FUNCTION

FUNCTION Compare(store AS Data.TableStore, source AS Data.DataFrame, name AS STRING) AS VOID
    LET query AS FLOAT[2] = [1.0, 0.0]
    LET memory AS Data.DataFrame OR Error = Data.Nearest(source, "v", query, "lexical", 3)
    LET stored AS Data.DataFrame OR Error = store.Nearest(name, "v", query, "lexical", 3)
    IF memory IS Error THEN
        PRINT memory.Message
        STOP 1
    END IF
    IF stored IS Error THEN
        PRINT stored.Message
        STOP 1
    END IF
    PRINT memory.RowCount() = stored.RowCount()
    FOR row AS INTEGER = 0 TO stored.RowCount() - 1
        LET text AS STRING OR NA OR Error = stored.GetString(row, "label")
        LET expectedText AS STRING OR NA OR Error = memory.GetString(row, "label")
        LET score AS FLOAT OR NA OR Error = stored.GetFloat(row, "score")
        LET expectedScore AS FLOAT OR NA OR Error = memory.GetFloat(row, "score")
        IF text IS STRING AND expectedText IS STRING AND score IS FLOAT AND expectedScore IS FLOAT THEN
            PRINT text, text = expectedText, score = expectedScore
        ELSE
            STOP 1
        END IF
    END FOR
    LET wrong AS Data.DataFrame OR Error = store.Nearest(name, "v", query, "wrong", 1)
    IF wrong IS Error THEN
        PRINT wrong.Code = Sqlite.TYPE_MISMATCH
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        STOP 1
    END IF
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    Check(table.AddStringColumn("label", ["far", "wider", "closer", "tie", "missing"]))
    Check(table.AddVectorColumn("v", [0.0, 1.0, 1.0, 0.0001, 1.0, 0.00009, 1.0, 0.00009, 0.0, 0.0], 2))
    Check(table.AddStringColumn("v_model", ["lexical", "lexical", "lexical", "lexical", "ignored"]))
    Check(table.SetNA(4, "v"))
    Check(db.SaveTable("a\" ; DROP", table))
    Compare(db, table, "a\" ; DROP")
    Check(db.SaveTable("generated", table))
    Check(db.Exec("ALTER TABLE generated ADD COLUMN rowid INT32 GENERATED ALWAYS AS (1) VIRTUAL"))
    Compare(db, table, "generated")
    Check(table.AddIntegerColumn("rowid", [5, 4, 3, 2, 1]))
    Check(db.SaveTable("shadowed", table))
    Compare(db, table, "shadowed")
END FUNCTION
"#,
            "TRUE\ncloser TRUE TRUE\ntie TRUE TRUE\nwider TRUE TRUE\nTRUE\nTRUE\ncloser TRUE TRUE\ntie TRUE TRUE\nwider TRUE TRUE\nTRUE\nTRUE\ncloser TRUE TRUE\ntie TRUE TRUE\nwider TRUE TRUE\nTRUE\n",
        );
}
