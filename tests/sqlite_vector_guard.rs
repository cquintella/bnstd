// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(clippy::expect_used, reason = "integration test suite")]

use bn_core_sqlite::{
    ConnectionState, OpenMode, exec, open_connection, prepare_vector_column, query,
};
use bn_provider_test::ScratchDir;

fn memory() -> ConnectionState {
    open_connection(":memory:", OpenMode::CreateOrReadWrite, |_, _| Ok(())).expect("open")
}

fn no_vector_metadata(db: &ConnectionState) {
    let found = query(
        db,
        "SELECT name FROM sqlite_schema WHERE name = '_sqliteai_vector'",
    )
    .expect("list metadata");
    assert_eq!(found.row_count, 0);
    assert!(query(db, "SELECT vector_version()").is_err());
}

#[test]
fn ordinary_database_operations_do_not_register_the_vector_module() {
    let db = memory();
    exec(&db, "CREATE TABLE log (message TEXT)").expect("create");
    exec(&db, "INSERT INTO log VALUES ('ready')").expect("write");
    assert_eq!(
        query(&db, "SELECT message FROM log")
            .expect("read")
            .row_count,
        1
    );
    no_vector_metadata(&db);
}

#[test]
fn first_use_registers_vectors_and_checks_the_declared_width() {
    let db = memory();
    exec(
        &db,
        r#"CREATE TABLE "parts list" ("tile""color" VECTOR BLOB(2))"#,
    )
    .expect("create");
    exec(
        &db,
        r#"INSERT INTO "parts list" VALUES (X'0000803F00000000'), (NULL)"#,
    )
    .expect("write");
    no_vector_metadata(&db);
    assert_eq!(
        prepare_vector_column(&db, "parts list", "tile\"color").expect("prepare"),
        2
    );
    assert_eq!(
        query(&db, "SELECT vector_version()")
            .expect("version")
            .row_count,
        1
    );
    assert_eq!(
        prepare_vector_column(&db, "parts list", "tile\"color").expect("repeat"),
        2
    );
}

#[test]
fn unsupported_table_and_wrong_blob_fail_before_registration() {
    let db = memory();
    exec(
        &db,
        "CREATE TABLE packed (id TEXT PRIMARY KEY, v VECTOR BLOB(2)) WITHOUT ROWID",
    )
    .expect("create");
    let error = prepare_vector_column(&db, "packed", "v").expect_err("rowid required");
    assert_eq!(error.code(), bn_core_sqlite::codes::SCHEMA_ERROR);
    exec(&db, "CREATE TABLE cells (v VECTOR BLOB(2))").expect("create cells");
    exec(&db, "INSERT INTO cells VALUES (X'0000803F')").expect("short cell");
    let error = prepare_vector_column(&db, "cells", "v").expect_err("wrong length");
    assert_eq!(error.code(), bn_core_sqlite::codes::TYPE_MISMATCH);
    assert!(error.message().contains('v'));
    no_vector_metadata(&db);
}

#[test]
fn read_only_connections_can_register_only_with_existing_metadata() {
    let dir = ScratchDir::new("sqlite-vector-read-only");
    let path = dir.join("vectors.sqlite");
    let path = path.to_str().expect("UTF-8 path");
    let open = |mode| open_connection(path, mode, |_, _| Ok(())).expect("open");
    let writer = open(OpenMode::CreateOrReadWrite);
    exec(&writer, "CREATE TABLE doc (v VECTOR BLOB(2))").expect("create");
    let reader = open(OpenMode::ReadOnly);
    let error = prepare_vector_column(&reader, "doc", "v").expect_err("metadata is absent");
    assert_eq!(error.code(), bn_core_sqlite::codes::READ_ONLY);
    no_vector_metadata(&reader);
    prepare_vector_column(&writer, "doc", "v").expect("create metadata");
    assert_eq!(
        prepare_vector_column(&reader, "doc", "v").expect("read-only prepare"),
        2
    );
}

#[test]
fn registration_can_restore_metadata_after_a_caller_rolls_back() {
    let db = memory();
    exec(&db, "CREATE TABLE doc (v VECTOR BLOB(2))").expect("create");
    bn_core_sqlite::begin(&db).expect("begin");
    prepare_vector_column(&db, "doc", "v").expect("create the metadata");
    bn_core_sqlite::rollback(&db).expect("roll back");
    let metadata = "SELECT name FROM sqlite_schema WHERE name = '_sqliteai_vector'";
    assert_eq!(query(&db, metadata).expect("after rollback").row_count, 0);
    prepare_vector_column(&db, "doc", "v").expect("restore metadata");
    assert_eq!(
        query(&db, metadata).expect("after registration").row_count,
        1
    );
}
