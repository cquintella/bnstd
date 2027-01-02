// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Gate against code written twice across the crates of the standard
//! libraries, and between them and the core. The signals are those of the
//! core's `bn_duplication_gate`, whose own gate judges the pairs inside the
//! core. `tests/duplication.allow` lists the accepted findings, each with its
//! reason; it only shrinks: a finding not listed fails, and so does a listed
//! one that no longer occurs.

#![allow(clippy::expect_used, clippy::panic, reason = "integration tests")]

use bn_duplication_gate::{Finding, Source, check_allow_list, crate_sources, findings};
use std::{
    fs,
    path::{Path, PathBuf},
};

const CORE_PREFIX: &str = "basicnext/";
/// The core's file whose copy the negative case plants in a library.
const COPIED: &str = "crates/bn_core_text/src/lib.rs";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn core_root() -> PathBuf {
    root().join("../basicnext")
}

fn core_sources() -> Vec<Source> {
    crate_sources(&core_root(), CORE_PREFIX, &["crates", "libraries"]).expect("read the core")
}

fn library_sources() -> Vec<Source> {
    crate_sources(&root(), "", &["libraries"]).expect("read the libraries")
}

/// The findings with a side in the libraries: those the core has by itself
/// are its own gate's.
fn library_findings(core: &[Source], libraries: &[Source]) -> Vec<Finding> {
    let own = findings(core);
    let all: Vec<Source> = core.iter().chain(libraries).cloned().collect();
    findings(&all)
        .into_iter()
        .filter(|finding| !own.contains(finding))
        .collect()
}

#[test]
fn no_code_is_written_twice_in_the_libraries() {
    let (core, libraries) = (core_sources(), library_sources());
    assert!(core.len() > 200, "scan found too few core files");
    assert!(libraries.len() > 100, "scan found too few library files");
    let allow = fs::read_to_string(root().join("tests/duplication.allow"))
        .expect("read tests/duplication.allow (a missing list is not an empty one)");
    if let Err(report) = check_allow_list(&library_findings(&core, &libraries), &allow) {
        panic!("{report}");
    }
}

#[test]
fn a_core_file_copied_into_a_library_is_refused() {
    let (core, mut libraries) = (core_sources(), library_sources());
    let before = library_findings(&core, &libraries);
    let copy = fs::read_to_string(core_root().join(Path::new(COPIED))).expect("read a core file");
    let planted = "libraries/bn_math/src/planted.rs";
    libraries.push(Source::new("bn_math", planted, &copy));
    let new: Vec<Finding> = library_findings(&core, &libraries)
        .into_iter()
        .filter(|finding| !before.contains(finding))
        .collect();
    assert!(
        new.iter()
            .any(|finding| finding.key.contains(planted) && finding.key.contains(COPIED)),
        "the copy is not found: {new:?}"
    );
    let report = check_allow_list(&new, "").expect_err("a copy is accepted");
    assert!(report.contains(planted), "{report}");
}

/// The concerns the core owns are judged in the libraries too: a count of
/// object references or a reader of `HOST.Env` written in one is refused.
#[test]
fn a_second_owner_of_a_core_concern_is_refused_in_a_library() {
    for (concern, planted) in [
        (
            "object reference counts",
            "struct Slot { strong_count: usize }\n",
        ),
        (
            "HOST.Env reader",
            "// HOST.Env.Get\nfn get(name: &str) { std::env::var_os(name); }\n",
        ),
    ] {
        let path = "libraries/bn_math/src/planted.rs";
        let found = findings(&[Source::new("bn_math", path, planted)]);
        let key = format!("{concern}: {path}");
        assert!(
            found.iter().any(|f| f.kind == "owner" && f.key == key),
            "{concern}: {found:?}"
        );
        assert!(check_allow_list(&found, "").is_err(), "{concern}");
    }
}
