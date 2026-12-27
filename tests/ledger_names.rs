// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The test data of the core names this repository by its name, `bnstd`, and
//! the bindings its tests parse belong to no library of this repository.

use std::fs;
use std::path::Path;

/// The name this repository had before 2026-12-11.
const FORMER: &str = "bnstandardlibs::";
const CURRENT: &str = "\"bnstd::";

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The archive names of the libraries of this repository.
fn archives() -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(root().join("libraries"))
        .expect("the libraries")
        .map(|entry| entry.expect("a library").file_name())
        .map(|name| name.into_string().expect("a UTF-8 name"))
        .collect();
    names.sort();
    names
}

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// The archives `text` names, alone or as the prefix of a symbol.
fn named(text: &str) -> Vec<String> {
    archives()
        .into_iter()
        .filter(|archive| {
            text.match_indices(archive.as_str())
                .any(|(at, _)| !text[at + archive.len()..].starts_with(is_name))
        })
        .collect()
}

#[test]
fn the_ledger_names_this_repository_by_its_name() {
    let ledger = fs::read_to_string(root().join("../basicnext/tests/migration-ledger.csv"))
        .expect("migration ledger");
    let former = ledger.lines().filter(|line| line.contains(FORMER)).count();
    assert_eq!(former, 0, "rows with the former name");
    assert!(ledger.contains(CURRENT), "no row of this repository");
}

#[test]
fn the_sample_bindings_of_the_core_name_no_library() {
    let samples = fs::read_to_string(root().join("../basicnext/crates/bn_ir/src/binding_tests.rs"))
        .expect("the binding tests of the core");
    assert_eq!(named(&samples), Vec::<String>::new());
}

#[test]
fn a_planted_library_is_reported() {
    assert_eq!(named("archive\tbn_web\n"), ["bn_web"]);
    assert_eq!(named("native\tbn_web_client_close\n"), ["bn_web"]);
    assert_eq!(named("archive\tbn_webby\n"), Vec::<String>::new());
}
