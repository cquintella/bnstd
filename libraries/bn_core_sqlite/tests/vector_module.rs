// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `sqlite-vector` is built into this crate from the sources it keeps.

#![expect(clippy::expect_used, reason = "a failed step fails the test")]
#![expect(
    clippy::disallowed_methods,
    reason = "reads the kept sources, no input of a program"
)]

use std::fmt::Write as _;
use std::path::Path;

use bn_core_sqlite::vector::register;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

fn registered() -> Connection {
    let connection = Connection::open_in_memory().expect("open");
    register(&connection).expect("register");
    connection
}

fn text(connection: &Connection, sql: &str) -> rusqlite::Result<String> {
    connection.query_row(sql, [], |row| row.get(0))
}

fn cell(vector: [f32; 2]) -> Vec<u8> {
    vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

#[test]
fn the_kept_version_answers_after_it_is_registered() {
    let connection = Connection::open_in_memory().expect("open");
    let before = text(&connection, "SELECT vector_version()");
    assert!(before.is_err(), "not registered yet: {before:?}");
    register(&connection).expect("register");
    register(&connection).expect("a second call changes nothing");
    let version = text(&connection, "SELECT vector_version()").expect("version");
    assert_eq!(version, "1.2.0");
}

#[test]
fn the_kernels_are_those_every_processor_of_the_family_has() {
    let backend = text(&registered(), "SELECT vector_backend()").expect("backend");
    let arm = cfg!(target_arch = "aarch64");
    assert_eq!(backend, if arm { "NEON" } else { "SSE2" });
}

#[test]
fn a_search_gives_the_closest_rows() {
    let connection = registered();
    insert_documents(&connection);
    let mut search = connection.prepare(SEARCH).expect("search");
    let rows: Vec<i64> = search
        .query_map([cell([3.0, 0.0])], |row| row.get(0))
        .and_then(Iterator::collect)
        .expect("rows");
    assert_eq!(rows, [2, 3]);
}

const SEARCH: &str = "SELECT rowid FROM vector_full_scan('docs', 'v', ?1, 2)";

fn insert_documents(connection: &Connection) {
    connection
        .execute_batch("CREATE TABLE docs (id INTEGER PRIMARY KEY, v VECTOR BLOB(2))")
        .expect("table");
    for vector in [[0.0, 1.0], [1.0, 0.0], [1.0, 1.0]] {
        connection
            .execute("INSERT INTO docs (v) VALUES (?1)", [cell(vector)])
            .expect("insert");
    }
    let start = "SELECT vector_init('docs', 'v', 'type=FLOAT32,dimension=2,distance=COSINE')";
    connection.query_row(start, [], |_| Ok(())).expect("init");
}

#[test]
fn connections_of_many_threads_register_at_once() {
    std::thread::scope(|scope| {
        for _ in 0..16 {
            scope.spawn(registered);
        }
    });
}

#[test]
fn a_library_named_by_the_program_is_still_refused() {
    let refused = text(&registered(), "SELECT load_extension('other')").expect_err("refused");
    assert_eq!(refused.to_string(), "not authorized");
}

#[test]
fn the_kept_sources_are_the_published_ones() {
    let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/sqlite-vector");
    let list = std::fs::read_to_string(kept.join("SHA256SUMS")).expect("SHA256SUMS");
    let mut files = 0;
    for line in list.lines() {
        let (expected, name) = line.split_once("  ").expect("a sum and a name");
        let bytes = std::fs::read(kept.join(name)).expect("a kept file");
        let mut sum = String::new();
        for byte in Sha256::digest(&bytes) {
            write!(sum, "{byte:02x}").expect("a string takes text");
        }
        assert_eq!(sum, expected, "{name}");
        files += 1;
    }
    assert_eq!(files, 19, "every file of the folder is listed");
}

#[test]
fn registrations_and_vector_queries_share_the_initialized_kernels() {
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                let connection = registered();
                insert_documents(&connection);
                let mut statement = connection.prepare(SEARCH).expect("search");
                for _ in 0..64 {
                    let other = registered();
                    let other_version = text(&other, "SELECT vector_version()").expect("version");
                    assert_eq!(other_version, "1.2.0");
                    let nearest: i64 = statement
                        .query_row([cell([3.0, 0.0])], |row| row.get(0))
                        .expect("query");
                    assert_eq!(nearest, 2);
                }
            });
        }
    });
}
