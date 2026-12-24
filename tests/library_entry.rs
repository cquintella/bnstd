// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A native member enters its library through the shared entry of
//! `bn_provider_abi`, which checks the call before the library's code runs.

use std::fs;
use std::path::{Path, PathBuf};

/// The library that owns the entry.
const HOME: &str = "bn_provider_abi";
/// The macros that declare a member.
const FORMS: [&str; 5] = [
    "member",
    "na_member",
    "stop_member",
    "void_member",
    "void_stop_member",
];

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read a source directory") {
        let path = entry.expect("read an entry").path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

/// The source files of every library but the home of the entry.
fn library_sources() -> Vec<PathBuf> {
    let libraries = Path::new(env!("CARGO_MANIFEST_DIR")).join("libraries");
    let mut files = Vec::new();
    for library in fs::read_dir(libraries).expect("read libraries") {
        let library = library.expect("read a library").path();
        let source = library.join("src");
        if source.is_dir() && !library.ends_with(HOME) {
            rust_files(&source, &mut files);
        }
    }
    assert!(!files.is_empty(), "no library source was read");
    files
}

#[test]
fn the_member_macros_have_one_home() {
    let copies: Vec<String> = library_sources()
        .iter()
        .flat_map(|path| {
            let text = fs::read_to_string(path).expect("read a source file");
            FORMS
                .iter()
                .filter(|form| text.contains(&format!("macro_rules! {form} ")))
                .map(|form| format!("{}: {form}", path.display()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        copies.is_empty(),
        "declare members with {HOME}: {copies:#?}"
    );
}
