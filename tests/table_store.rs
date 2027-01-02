// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(clippy::expect_used, reason = "integration test suite")]

use bn_provider_test::Provider;

#[test]
fn a_columns_declared_type_survives_an_empty_or_missing_only_frame() {
    Provider::new("bn_data")
        .with_companions(&["bn_string"])
        .assert_three_way_parity(
            "table-store-column-types",
            r#"IMPORT BNData AS Data

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        STOP 1
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    Check(table.AddBooleanColumn("active", [TRUE]))
    Check(table.AddIntegerColumn("rank", [7]))
    Check(table.AddInt64Column("id", [4100000000]))
    Check(table.AddFloatColumn("rate", [0.5]))
    Check(table.AddStringColumn("text", ["hello"]))
    Check(table.AddVectorColumn("v", [1.0, 0.0], 2))
    Check(table.SetNA(0, "active"))
    PRINT table.ColumnType("active"), table.ColumnType("rank"), table.ColumnType("id")
    LET empty AS Data.DataFrame OR Error = table.Slice(0, 0, 0, 6)
    IF empty IS Error THEN
        STOP 1
    END IF
    PRINT empty.RowCount(), empty.ColumnType("active"), empty.ColumnType("rank")
    PRINT empty.ColumnType("rate"), empty.ColumnType("text"), empty.ColumnType("v"), empty.VectorSize("v")
END FUNCTION
"#,
            "BOOLEAN INTEGER INT64\n0 BOOLEAN INTEGER\nFLOAT STRING VECTOR 2\n",
        );
}

#[test]
fn table_store_round_trips_types_and_rolls_back_failed_appends() {
    Provider::new("bn_sqlite")
        .with_companions(&["bn_data", "bn_string"])
        .assert_three_way_parity(
            "sqlite-table-store",
            r#"IMPORT BNData AS Data
IMPORT BNSqlite AS Sqlite

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Message
        STOP 1
    END IF
END FUNCTION

FUNCTION Code(result AS VOID OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION Verify(store AS Data.TableStore) AS VOID
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    Check(table.AddBooleanColumn("active", [TRUE, FALSE]))
    Check(table.AddIntegerColumn("rank", [7, -1]))
    Check(table.AddInt64Column("id", [4100000000, 3]))
    Check(table.AddFloatColumn("rate", [0.5, 1.25]))
    LET label AS STRING = "a\" ; DROP"
    Check(table.AddStringColumn(label, ["hello", "world"]))
    Check(table.AddVectorColumn("v", [1.0, 2.0, 3.0, 4.0], 2))
    Check(table.SetNA(1, "active"))
    Check(table.SetNA(1, "v"))
    Check(store.SaveTable(label, table))
    Check(store.AppendTable(label, table))
    LET loaded AS Data.DataFrame OR Error = store.LoadTable(label)
    IF loaded IS Error THEN
        PRINT loaded.Message
        STOP 1
    END IF
    PRINT loaded.RowCount(), loaded.ColumnType("active"), loaded.ColumnType("rank"), loaded.ColumnType("id")
    PRINT loaded.GetBoolean(0, "active"), loaded.GetInteger(0, "rank"), loaded.GetInt64(0, "id")
    PRINT loaded.GetFloat(0, "rate"), loaded.GetString(0, label), loaded.CountNA("active"), loaded.CountNA("v")
    LET buffer AS POINTER TO FLOAT[] = NEW FLOAT[2]
    Check(loaded.CopyVector(2, "v", buffer))
    PRINT buffer[0] = 1.0, buffer[1] = 2.0
    LET empty AS Data.DataFrame OR Error = table.Slice(0, 0, 0, 6)
    IF empty IS Error THEN
        STOP 1
    END IF
    Check(store.SaveTable(label, empty))
    LET noRows AS Data.DataFrame OR Error = store.LoadTable(label)
    IF noRows IS Error THEN
        STOP 1
    END IF
    PRINT noRows.RowCount(), noRows.ColumnType("active"), noRows.ColumnType("rank"), noRows.VectorSize("v")
    LET bad AS Data.DataFrame = NEW Data.DataFrame()
    Check(bad.AddIntegerColumn("different", [1]))
    PRINT Code(store.AppendTable(label, bad)) = Sqlite.TYPE_MISMATCH
    LET wrongSize AS Data.DataFrame = NEW Data.DataFrame()
    Check(wrongSize.AddBooleanColumn("active", [TRUE]))
    Check(wrongSize.AddIntegerColumn("rank", [7]))
    Check(wrongSize.AddInt64Column("id", [4100000000]))
    Check(wrongSize.AddFloatColumn("rate", [0.5]))
    Check(wrongSize.AddStringColumn(label, ["hello"]))
    Check(wrongSize.AddVectorColumn("v", [1.0, 2.0, 3.0], 3))
    PRINT Code(store.AppendTable(label, wrongSize)) = Sqlite.TYPE_MISMATCH
    PRINT Code(store.AppendTable("absent", bad)) = Sqlite.SCHEMA_ERROR
    LET missing AS Data.DataFrame OR Error = store.LoadTable("absent")
    IF missing IS Error THEN
        PRINT missing.Code = Sqlite.SCHEMA_ERROR
    END IF
END FUNCTION

FUNCTION FailedAppend(store AS Data.TableStore) AS VOID
    LET frame AS Data.DataFrame = NEW Data.DataFrame()
    Check(frame.AddIntegerColumn("n", [2, -1]))
    PRINT Code(store.AppendTable("guarded", frame)) = Sqlite.CONSTRAINT_VIOLATION
    LET conflicting AS Data.DataFrame = NEW Data.DataFrame()
    Check(conflicting.AddIntegerColumn("x", [2]))
    Check(conflicting.AddIntegerColumn("X", [3]))
    PRINT Code(store.SaveTable("guarded", conflicting)) <> 0
    LET kept AS Data.DataFrame OR Error = store.LoadTable("guarded")
    IF kept IS Error THEN
        STOP 1
    END IF
    PRINT kept.RowCount(), kept.GetInteger(0, "n")
END FUNCTION

FUNCTION Start() AS VOID
    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        STOP 1
    END IF
    Check(db.Exec("CREATE TABLE guarded (n INT32 CHECK (n > 0))"))
    Check(db.Begin())
    Check(db.Exec("INSERT INTO guarded VALUES (1)"))
    Verify(db)
    FailedAppend(db)
    Check(db.Commit())
END FUNCTION
"#,
            "4 BOOLEAN INTEGER INT64\nTRUE 7 4100000000\n0.5 hello 2 2\nTRUE TRUE\n0 BOOLEAN INTEGER 2\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\n1 1\n",
        );
}

#[test]
fn read_only_store_reads_tables_and_refuses_both_writes() {
    use bn_core_sqlite::{OpenMode, WritePlan, codes, load_table, open_connection, write_table};

    let dir = bn_provider_test::ScratchDir::new("sqlite-table-store-read-only");
    let path = dir.join("tables.sqlite");
    let path = path.to_str().expect("UTF-8 path");
    let open = |mode| open_connection(path, mode, |_, _| Ok(())).expect("open");
    let mut frame = WritePlan::default();
    frame.column("ready", "BOOLEAN", 0).expect("column");
    let writer = open(OpenMode::CreateOrReadWrite);
    write_table(&writer, "queue", &frame, false).expect("save");
    let reader = open(OpenMode::ReadOnly);
    let loaded = load_table(&reader, "queue").expect("load");
    assert_eq!(loaded.row_count, 0);
    for append in [false, true] {
        let error = write_table(&reader, "queue", &frame, append).expect_err("read-only");
        assert_eq!(error.code(), codes::READ_ONLY);
    }
}

#[test]
fn generated_columns_are_read_and_never_written() {
    Provider::new("bn_sqlite")
        .with_companions(&["bn_data", "bn_string"])
        .assert_three_way_parity(
            "sqlite-table-store-generated",
            r#"IMPORT BNData AS Data
IMPORT BNSqlite AS Sqlite

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Message
        STOP 1
    END IF
END FUNCTION

FUNCTION Code(result AS VOID OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION Show(result AS Data.DataFrame OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Message
        STOP 1
    END IF
    FOR column AS INTEGER = 0 TO result.ColumnCount() - 1
        LET name AS STRING OR Error = result.ColumnName(column)
        IF name IS Error THEN
            STOP 1
        END IF
        PRINT name, result.ColumnType(name), result.CountNA(name)
    END FOR
    FOR row AS INTEGER = 0 TO result.RowCount() - 1
        PRINT result.GetInt64(row, "twice"), result.GetString(row, "loud")
    END FOR
END FUNCTION

FUNCTION Start() AS VOID
    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        STOP 1
    END IF
    Check(db.Exec("CREATE TABLE items (id INT64, twice INT64 GENERATED ALWAYS AS (id * 2) VIRTUAL, v VECTOR BLOB(2), v_model TEXT, loud TEXT AS (upper(v_model)) STORED)"))
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    Check(table.AddInt64Column("id", [5, 6]))
    Check(table.AddVectorColumn("v", [0.0, 1.0, 1.0, 0.0], 2))
    Check(table.AddStringColumn("v_model", ["lexical", "lexical"]))
    Check(db.AppendTable("items", table))
    Show(db.Query("SELECT * FROM items"))
    LET loaded AS Data.DataFrame OR Error = db.LoadTable("items")
    Show(loaded)
    Show(db.Nearest("items", "v", [1.0, 0.0], "lexical", 1))
    IF loaded IS Error THEN
        STOP 1
    END IF
    PRINT Code(db.AppendTable("items", loaded)) = Sqlite.TYPE_MISMATCH
    LET after AS Data.DataFrame OR Error = db.LoadTable("items")
    IF after IS Error THEN
        STOP 1
    END IF
    PRINT after.RowCount()
    Check(db.Exec("ALTER TABLE items ADD COLUMN score REAL AS (0.5) VIRTUAL"))
    LET clash AS Data.DataFrame OR Error = db.Nearest("items", "v", [1.0, 0.0], "lexical", 1)
    IF clash IS Error THEN
        PRINT clash.Code = Sqlite.SCHEMA_ERROR
    END IF
END FUNCTION
"#,
            "id INT64 0\ntwice INT64 0\nv VECTOR 0\nv_model STRING 0\nloud STRING 0\n10 LEXICAL\n12 LEXICAL\n\
             id INT64 0\ntwice INT64 0\nv VECTOR 0\nv_model STRING 0\nloud STRING 0\n10 LEXICAL\n12 LEXICAL\n\
             id INT64 0\ntwice INT64 0\nv VECTOR 0\nv_model STRING 0\nloud STRING 0\nscore FLOAT 0\n12 LEXICAL\n\
             TRUE\n2\nTRUE\n",
        );
}

#[test]
fn vector_width_spelling_does_not_decide_an_append() {
    Provider::new("bn_sqlite")
        .with_companions(&["bn_data", "bn_string"])
        .assert_three_way_parity(
            "sqlite-table-store-width",
            r#"IMPORT BNData AS Data
IMPORT BNSqlite AS Sqlite

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Message
        STOP 1
    END IF
END FUNCTION

FUNCTION Append(db AS Sqlite.Connection, declaration AS STRING, table AS Data.DataFrame) AS VOID
    Check(db.Exec("DROP TABLE IF EXISTS items"))
    Check(db.Exec("CREATE TABLE items (x " + declaration + ")"))
    LET added AS VOID OR Error = db.AppendTable("items", table)
    LET count AS Data.DataFrame OR Error = db.Query("SELECT count(*) AS n FROM items")
    IF count IS Error THEN
        STOP 1
    END IF
    IF added IS Error THEN
        PRINT declaration, added.Code = Sqlite.TYPE_MISMATCH, count.GetInt64(0, "n")
    ELSE
        LET loaded AS Data.DataFrame OR Error = db.LoadTable("items")
        IF loaded IS Error THEN
            STOP 1
        END IF
        PRINT declaration, loaded.ColumnType("x"), count.GetInt64(0, "n")
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        STOP 1
    END IF
    LET vectors AS Data.DataFrame = NEW Data.DataFrame()
    Check(vectors.AddVectorColumn("x", [1.0, 2.0], 2))
    Append(db, "VECTOR BLOB(2)", vectors)
    Append(db, "VECTOR BLOB ( 2 )", vectors)
    Append(db, "vector blob( 02 )", vectors)
    Append(db, "VECTOR BLOB ( 3 )", vectors)
    Append(db, "VECTOR BLOB", vectors)
    Append(db, "BLOB", vectors)
    LET longs AS Data.DataFrame = NEW Data.DataFrame()
    Check(longs.AddInt64Column("x", [7]))
    Append(db, "BIGINT", longs)
    Append(db, "INT32", longs)
    Append(db, "NUMERIC", longs)
    LET integers AS Data.DataFrame = NEW Data.DataFrame()
    Check(integers.AddIntegerColumn("x", [7]))
    Append(db, "int32", integers)
    Append(db, "INTEGER", integers)
    LET flags AS Data.DataFrame = NEW Data.DataFrame()
    Check(flags.AddBooleanColumn("x", [TRUE]))
    Append(db, "boolean", flags)
    Append(db, "INTEGER", flags)
    LET floats AS Data.DataFrame = NEW Data.DataFrame()
    Check(floats.AddFloatColumn("x", [0.5]))
    Append(db, "DOUBLE", floats)
    Append(db, "TEXT", floats)
    LET texts AS Data.DataFrame = NEW Data.DataFrame()
    Check(texts.AddStringColumn("x", ["7"]))
    Append(db, "VARCHAR(9)", texts)
    Append(db, "INTEGER", texts)
END FUNCTION
"#,
            "VECTOR BLOB(2) VECTOR 1\nVECTOR BLOB ( 2 ) VECTOR 1\nvector blob( 02 ) VECTOR 1\n\
             VECTOR BLOB ( 3 ) TRUE 0\nVECTOR BLOB TRUE 0\nBLOB TRUE 0\n\
             BIGINT INT64 1\nINT32 TRUE 0\nNUMERIC TRUE 0\n\
             int32 INTEGER 1\nINTEGER TRUE 0\n\
             boolean BOOLEAN 1\nINTEGER TRUE 0\n\
             DOUBLE FLOAT 1\nTEXT TRUE 0\n\
             VARCHAR(9) STRING 1\nINTEGER TRUE 0\n",
        );
}

#[test]
fn a_missing_value_is_not_stored_as_a_new_rowid() {
    Provider::new("bn_sqlite")
        .with_companions(&["bn_data", "bn_string"])
        .assert_three_way_parity(
            "sqlite-table-store-rowid",
            r#"IMPORT BNData AS Data
IMPORT BNSqlite AS Sqlite

FUNCTION Check(result AS VOID OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Message
        STOP 1
    END IF
END FUNCTION

FUNCTION Append(db AS Sqlite.Connection, definition AS STRING, table AS Data.DataFrame) AS VOID
    Check(db.Exec("DROP TABLE IF EXISTS items"))
    Check(db.Exec("CREATE TABLE items (" + definition))
    LET added AS VOID OR Error = db.AppendTable("items", table)
    IF added IS Error THEN
        PRINT added.Code = Sqlite.CONSTRAINT_VIOLATION, added.Message
    END IF
    LET loaded AS Data.DataFrame OR Error = db.LoadTable("items")
    IF loaded IS Error THEN
        STOP 1
    END IF
    PRINT loaded.RowCount(), loaded.CountNA("id")
END FUNCTION

FUNCTION Start() AS VOID
    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        STOP 1
    END IF
    LET table AS Data.DataFrame = NEW Data.DataFrame()
    Check(table.AddInt64Column("id", [7, 9]))
    Append(db, "id INTEGER PRIMARY KEY)", table)
    Check(table.SetNA(1, "id"))
    Append(db, "id INTEGER PRIMARY KEY)", table)
    Append(db, "id INTEGER, PRIMARY KEY (id))", table)
    Append(db, "id BIGINT PRIMARY KEY)", table)
    Append(db, "id INTEGER)", table)
END FUNCTION
"#,
            "2 0\n\
             TRUE database constraint violation: column id is the rowid of the table and stores no missing value\n0 0\n\
             TRUE database constraint violation: column id is the rowid of the table and stores no missing value\n0 0\n\
             2 1\n2 1\n",
        );
}

#[test]
fn a_result_above_one_gibibyte_is_refused() {
    // Generated texts of 16000000 bytes: 68 rows pass the limit, so the
    // database itself stays small.
    Provider::new("bn_sqlite")
        .with_companions(&["bn_data", "bn_string"])
        .assert_three_way_parity(
            "sqlite-result-bytes",
            r#"IMPORT BNData AS Data
IMPORT BNSqlite AS Sqlite

FUNCTION Show(result AS Data.DataFrame OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Code = Sqlite.LIMIT_EXCEEDED, result.Message
    ELSE
        PRINT result.RowCount()
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        STOP 1
    END IF
    LET made AS VOID OR Error = db.Exec("CREATE TABLE items (id INT64, big TEXT AS (hex(zeroblob(8000000))) VIRTUAL)")
    LET filled AS VOID OR Error = db.Exec("WITH RECURSIVE c(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 68) INSERT INTO items SELECT i FROM c")
    IF made IS Error OR filled IS Error THEN
        STOP 1
    END IF
    Show(db.LoadTable("items"))
    Show(db.Query("SELECT big FROM items"))
    Show(db.Query("SELECT big FROM items LIMIT 1"))
END FUNCTION
"#,
            "TRUE database limit exceeded: the texts and vectors of a query result hold more than 1073741824 bytes\n\
             TRUE database limit exceeded: the texts and vectors of a query result hold more than 1073741824 bytes\n1\n",
        );
}
