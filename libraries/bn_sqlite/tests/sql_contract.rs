// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNSqlite` programs on `bni`, static `bnc` and `bnc --dynamic-libraries`:
//! the column mapping by declared type, the error codes and the file policy
//! of `bnsqlite.md`.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const SQLITE: Provider = Provider::new("bn_sqlite").with_companions(&["bn_data"]);

/// Runs `source` in the three modes from a scratch directory holding `files`
/// (name, content), under the host configuration `extra` when given.
fn assert_in_dir(
    label: &str,
    files: &[(&str, &[u8])],
    extra: Option<&str>,
    source: &str,
    expected: &str,
) {
    let dir = ScratchDir::new(label);
    for (name, content) in files {
        assert!(fs::write(dir.join(name), content).is_ok(), "write {name}");
    }
    let main = dir.join("main.bn");
    assert!(fs::write(&main, source).is_ok(), "write main.bn");
    let outputs = match extra {
        Some(extra) => SQLITE.run_three_modes_with_config(&dir, label, &main, extra),
        None => SQLITE.run_three_modes_in(&dir, label, &main),
    };
    assert_outputs(label, outputs, expected);
}

/// Shared helpers of the programs: the code of a failed call, or 0.
const HELPERS: &str = "IMPORT BNSqlite AS Sqlite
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

FUNCTION Run(c AS Sqlite.Connection, sql AS STRING) AS VOID
    LET result AS VOID OR Error = c.Exec(sql)
    IF result IS Error THEN
        PRINT \"exec\", result.Code, result.Message
    END IF
END FUNCTION
";

#[test]
fn temporary_storage_is_fixed_in_memory_in_every_execution_mode() {
    let source = format!(
        r#"{HELPERS}
FUNCTION Start() AS VOID
    LET opened AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF opened IS Sqlite.Connection THEN
        LET mode AS Data.DataFrame OR Error = opened.Query("PRAGMA temp_store")
        IF mode IS Data.DataFrame THEN
            PRINT mode.GetInt64(0, "temp_store")
        END IF
        PRINT Code(opened.Exec("PRAGMA temp_store = MEMORY")) = Sqlite.POLICY_DENIED
        PRINT QueryCode(opened.Query("PRAGMA temp_store = MEMORY")) = Sqlite.POLICY_DENIED
        LET stmt AS Sqlite.Statement OR Error = opened.Prepare("PRAGMA temp_store = MEMORY")
        IF stmt IS Error THEN
            PRINT stmt.Code = Sqlite.POLICY_DENIED
        END IF
        LET vacuum AS Sqlite.Statement OR Error = opened.Prepare("VACUUM")
        IF vacuum IS Sqlite.Statement THEN
            PRINT Code(vacuum.Exec()) = Sqlite.POLICY_DENIED
        END IF
        LET alive AS Data.DataFrame OR Error = opened.Query("SELECT 7 AS n")
        IF alive IS Data.DataFrame THEN
            PRINT alive.GetInt64(0, "n")
        END IF
    END IF
END FUNCTION
"#
    );
    assert_in_dir(
        "sqlite-temp-storage",
        &[],
        None,
        &source,
        "2\nTRUE\nTRUE\nTRUE\nTRUE\n7\n",
    );
}

const MAPPING: &str = "
FUNCTION Start() AS VOID
    LET opened AS Sqlite.Connection OR Error = Sqlite.Open(\":memory:\")
    IF opened IS Sqlite.Connection THEN
        Run(opened, \"CREATE TABLE t(id INTEGER PRIMARY KEY, name TEXT, score REAL, data BLOB, qty NUMERIC)\")
        Run(opened, \"INSERT INTO t(name, score, data, qty) VALUES ('ana', 1.5, CAST('xy' AS BLOB), 7)\")
        Run(opened, \"INSERT INTO t(name, score, data, qty) VALUES (NULL, 2.25, NULL, 8)\")
        PRINT opened.Changes(), opened.LastInsertRowId()
        LET q AS Data.DataFrame OR Error = opened.Query(\"SELECT id, name, score, data, qty, id * 3000000000 AS big, NULL AS empty FROM t ORDER BY id\")
        IF q IS Data.DataFrame THEN
            PRINT q.RowCount(), q.ColumnCount()
            PRINT q.GetInt64(0, \"id\"), q.GetString(0, \"name\"), q.GetFloat(0, \"score\"), q.GetString(0, \"data\"), q.GetInt64(0, \"qty\")
            PRINT q.GetString(1, \"name\") IS NA, q.GetFloat(1, \"score\"), q.GetString(1, \"data\") IS NA, q.CountNA(\"empty\")
            PRINT q.GetInt64(1, \"big\"), q.GetString(0, \"empty\") IS NA
        END IF
        IF q IS Error THEN
            PRINT \"query\", q.Code, q.Message
        END IF
        LET empty AS Data.DataFrame OR Error = opened.Query(\"SELECT id, name FROM t WHERE id > 99\")
        IF empty IS Data.DataFrame THEN
            PRINT empty.RowCount(), empty.ColumnCount(), empty.ColumnName(1)
        END IF
    END IF
END FUNCTION
";

#[test]
fn query_maps_columns_by_declared_type_and_null_to_na() {
    assert_in_dir(
        "sqlite-mapping",
        &[],
        None,
        &format!("{HELPERS}{MAPPING}"),
        "1 2\n2 7\n1 ana 1.5 xy 7\nTRUE 2.25 TRUE 2\n6000000000 TRUE\n0 2 name\n",
    );
}

const ERRORS: &str = "
FUNCTION Start() AS VOID
    LET opened AS Sqlite.Connection OR Error = Sqlite.Open(\":memory:\")
    IF opened IS Sqlite.Connection THEN
        Run(opened, \"CREATE TABLE t(n INTEGER, r REAL, b BLOB, u INTEGER UNIQUE)\")
        Run(opened, \"INSERT INTO t VALUES ('abc', 'def', CAST(X'FF' AS BLOB), 1)\")
        PRINT \"int text\", QueryCode(opened.Query(\"SELECT n FROM t\")) = Sqlite.TYPE_MISMATCH
        PRINT \"real text\", QueryCode(opened.Query(\"SELECT r FROM t\")) = Sqlite.TYPE_MISMATCH
        PRINT \"blob utf8\", QueryCode(opened.Query(\"SELECT b FROM t\")) = Sqlite.TYPE_MISMATCH
        PRINT \"duplicate\", QueryCode(opened.Query(\"SELECT u, u FROM t\")) = Sqlite.MISUSE
        PRINT \"exec rows\", Code(opened.Exec(\"SELECT u FROM t\")) = Sqlite.MISUSE
        PRINT \"query no rows\", QueryCode(opened.Query(\"DELETE FROM t WHERE u = 9\")) = Sqlite.MISUSE
        PRINT \"two statements\", Code(opened.Exec(\"DELETE FROM t; DROP TABLE t\")) = Sqlite.MISUSE
        PRINT \"syntax\", Code(opened.Exec(\"DELET FROM t\")) = Sqlite.SYNTAX_ERROR
        PRINT \"schema\", QueryCode(opened.Query(\"SELECT * FROM missing\")) = Sqlite.SCHEMA_ERROR
        PRINT \"constraint\", Code(opened.Exec(\"INSERT INTO t(u) VALUES (1)\")) = Sqlite.CONSTRAINT_VIOLATION
        PRINT \"commit\", Code(opened.Commit()) = Sqlite.MISUSE
        PRINT \"begin\", Code(opened.Begin()), Code(opened.Begin()) = Sqlite.MISUSE
        PRINT \"rollback\", Code(opened.Rollback()), Code(opened.Rollback()) = Sqlite.MISUSE
        PRINT \"close\", Code(opened.Close()), Code(opened.Close()) = Sqlite.CLOSED
        PRINT \"closed\", Code(opened.Exec(\"SELECT 1\")) = Sqlite.CLOSED
    END IF
END FUNCTION
";

#[test]
fn errors_carry_the_contract_codes() {
    assert_in_dir(
        "sqlite-errors",
        &[],
        None,
        &format!("{HELPERS}{ERRORS}"),
        "int text TRUE\nreal text TRUE\nblob utf8 TRUE\nduplicate TRUE\nexec rows TRUE\nquery no rows TRUE\ntwo statements TRUE\nsyntax TRUE\nschema TRUE\nconstraint TRUE\ncommit TRUE\nbegin 0 TRUE\nrollback 0 TRUE\nclose 0 TRUE\nclosed TRUE\n",
    );
}

/// The code of an `Open*` result, or 0 after closing the connection.
const OPEN_CODE: &str = "
FUNCTION OpenCode(result AS Sqlite.Connection OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    LET closed AS VOID OR Error = result.Close()
    IF closed IS Error THEN
        RETURN closed.Code
    END IF
    RETURN 0
END FUNCTION
";

const FILES: &str = "
FUNCTION Start() AS VOID
    LET created AS Sqlite.Connection OR Error = Sqlite.Open(\"app.db\")
    IF created IS Sqlite.Connection THEN
        Run(created, \"CREATE TABLE IF NOT EXISTS t(n INTEGER)\")
        Run(created, \"DELETE FROM t\")
        Run(created, \"INSERT INTO t VALUES (5)\")
        PRINT Code(created.Close())
    END IF
    PRINT \"missing\", OpenCode(Sqlite.OpenExisting(\"missing.db\")) = Sqlite.FILE_NOT_FOUND
    PRINT \"missing read\", OpenCode(Sqlite.OpenReadOnly(\"missing.db\")) = Sqlite.FILE_NOT_FOUND
    PRINT \"traversal\", OpenCode(Sqlite.Open(\"../app.db\")) = Sqlite.POLICY_DENIED
    LET reader AS Sqlite.Connection OR Error = Sqlite.OpenReadOnly(\"app.db\")
    IF reader IS Sqlite.Connection THEN
        LET q AS Data.DataFrame OR Error = reader.Query(\"SELECT n FROM t\")
        IF q IS Data.DataFrame THEN
            PRINT q.GetInt64(0, \"n\")
        END IF
        PRINT \"read only\", Code(reader.Exec(\"INSERT INTO t VALUES (6)\")) = Sqlite.READ_ONLY
    END IF
    PRINT \"existing\", OpenCode(Sqlite.OpenExisting(\"app.db\"))
END FUNCTION
";

#[test]
fn files_open_by_mode_and_refuse_traversal() {
    assert_in_dir(
        "sqlite-files",
        &[],
        None,
        &format!("{HELPERS}{OPEN_CODE}{FILES}"),
        "0\nmissing TRUE\nmissing read TRUE\ntraversal TRUE\n5\nread only TRUE\nexisting 0\n",
    );
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_to_a_database_is_refused() {
    let label = "sqlite-symlink";
    let dir = ScratchDir::new(label);
    assert!(fs::write(dir.join("real.db"), b"").is_ok(), "write real.db");
    assert!(
        std::os::unix::fs::symlink(dir.join("real.db"), dir.join("link.db")).is_ok(),
        "link link.db"
    );
    let main = dir.join("main.bn");
    let source = format!(
        "{HELPERS}{OPEN_CODE}
FUNCTION Start() AS VOID
    PRINT \"link\", OpenCode(Sqlite.Open(\"link.db\")) = Sqlite.POLICY_DENIED
    PRINT \"link read\", OpenCode(Sqlite.OpenReadOnly(\"link.db\")) = Sqlite.POLICY_DENIED
    PRINT \"real\", OpenCode(Sqlite.OpenReadOnly(\"real.db\"))
END FUNCTION
"
    );
    assert!(fs::write(&main, source).is_ok(), "write main.bn");
    assert_outputs(
        label,
        SQLITE.run_three_modes_in(&dir, label, &main),
        "link TRUE\nlink read TRUE\nreal 0\n",
    );
}

const READ_ONLY_POLICY: &str = "
FUNCTION Start() AS VOID
    PRINT \"write\", OpenCode(Sqlite.Open(\"app.db\")) = Sqlite.POLICY_DENIED
    PRINT \"existing\", OpenCode(Sqlite.OpenExisting(\"app.db\")) = Sqlite.POLICY_DENIED
    LET reader AS Sqlite.Connection OR Error = Sqlite.OpenReadOnly(\"app.db\")
    IF reader IS Sqlite.Connection THEN
        LET q AS Data.DataFrame OR Error = reader.Query(\"SELECT 1 AS one\")
        IF q IS Data.DataFrame THEN
            PRINT q.GetInt64(0, \"one\")
        END IF
        PRINT \"mutation\", Code(reader.Exec(\"CREATE TABLE x(a)\")) = Sqlite.POLICY_DENIED
    END IF
    PRINT \"memory\", OpenCode(Sqlite.Open(\":memory:\"))
END FUNCTION
";

#[test]
fn a_read_only_file_policy_denies_writing() {
    assert_in_dir(
        "sqlite-policy-read-only",
        &[("app.db", b"")],
        Some("[host.filesystem]\nmode = \"read-only\""),
        &format!("{HELPERS}{OPEN_CODE}{READ_ONLY_POLICY}"),
        "write TRUE\nexisting TRUE\n1\nmutation TRUE\nmemory 0\n",
    );
}

#[test]
fn a_denying_file_policy_denies_reading() {
    assert_in_dir(
        "sqlite-policy-deny",
        &[("app.db", b"")],
        Some("[host.filesystem]\nmode = \"deny\""),
        &format!(
            "{HELPERS}{OPEN_CODE}
FUNCTION Start() AS VOID
    PRINT \"read\", OpenCode(Sqlite.OpenReadOnly(\"app.db\")) = Sqlite.POLICY_DENIED
    PRINT \"memory\", OpenCode(Sqlite.Open(\":memory:\"))
END FUNCTION
"
        ),
        "read TRUE\nmemory 0\n",
    );
}

const ENGINE_BOUNDARIES: &str = "
FUNCTION CheckBoundaries(label AS STRING, conn AS Sqlite.Connection) AS VOID
    PRINT label, \"attach\", Code(conn.Exec(\"ATTACH DATABASE 'escape.db' AS other\")) = Sqlite.POLICY_DENIED
    PRINT label, \"vacuum\", Code(conn.Exec(\"VACUUM INTO 'escape_vac.db'\")) = Sqlite.POLICY_DENIED
    PRINT label, \"load_ext\", QueryCode(conn.Query(\"SELECT load_extension('nope')\")) = Sqlite.POLICY_DENIED
    PRINT label, \"temp_store\", Code(conn.Exec(\"PRAGMA temp_store = FILE\")) = Sqlite.POLICY_DENIED
    PRINT label, \"writable_schema\", Code(conn.Exec(\"PRAGMA writable_schema = ON\")) = Sqlite.POLICY_DENIED
END FUNCTION

FUNCTION Start() AS VOID
    LET disk AS Sqlite.Connection OR Error = Sqlite.Open(\"app.db\")
    IF disk IS Sqlite.Connection THEN
        Run(disk, \"CREATE TABLE IF NOT EXISTS t(n INTEGER, label TEXT)\")
        Run(disk, \"DELETE FROM t\")
        Run(disk, \"INSERT INTO t VALUES (1, 'ok')\")
        Run(disk, \"INSERT INTO t VALUES (2, NULL)\")
        LET q AS Data.DataFrame OR Error = disk.Query(\"SELECT n, label FROM t ORDER BY n\")
        IF q IS Data.DataFrame THEN
            PRINT \"row0\", q.GetInt64(0, \"n\"), q.GetString(0, \"label\")
            PRINT \"row1_na\", q.GetString(1, \"label\") IS NA
        END IF
        CheckBoundaries(\"disk\", disk)
        PRINT \"close_disk\", Code(disk.Close())
    END IF
    LET mem AS Sqlite.Connection OR Error = Sqlite.Open(\":memory:\")
    IF mem IS Sqlite.Connection THEN
        CheckBoundaries(\"mem\", mem)
        PRINT \"close_mem\", Code(mem.Close())
    END IF
    PRINT \"uri_literal\", OpenCode(Sqlite.OpenReadOnly(\"file:app.db?mode=ro\")) = Sqlite.FILE_NOT_FOUND
END FUNCTION
";

#[test]
fn engine_boundaries_block_escapes_on_disk_and_memory() {
    let label = "sqlite-engine-boundaries";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    let source = format!("{HELPERS}{OPEN_CODE}{ENGINE_BOUNDARIES}");
    assert!(fs::write(&main, source).is_ok(), "write main.bn");
    assert_outputs(
        label,
        SQLITE.run_three_modes_in(&dir, label, &main),
        concat!(
            "row0 1 ok\n",
            "row1_na TRUE\n",
            "disk attach TRUE\n",
            "disk vacuum TRUE\n",
            "disk load_ext TRUE\n",
            "disk temp_store TRUE\n",
            "disk writable_schema TRUE\n",
            "close_disk 0\n",
            "mem attach TRUE\n",
            "mem vacuum TRUE\n",
            "mem load_ext TRUE\n",
            "mem temp_store TRUE\n",
            "mem writable_schema TRUE\n",
            "close_mem 0\n",
            "uri_literal TRUE\n",
        ),
    );
    assert!(
        !dir.join("escape.db").exists(),
        "ATTACH must not create escape.db"
    );
    assert!(
        !dir.join("escape_vac.db").exists(),
        "VACUUM INTO must not create escape_vac.db"
    );
}
