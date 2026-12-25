// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The libraries and the core build with one Rust: the `[toolchain]` tables of
//! the two repositories are equal. Without the pin each machine takes its own
//! default, and a newer one warns about code the others accept.

#![allow(clippy::expect_used, reason = "integration tests")]

use std::{fs, path::Path};

const PIN: &str = "rust-toolchain.toml";
const TABLE: &str = "[toolchain]";

fn toolchain(repository: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(repository)
        .join(PIN);
    let text = fs::read_to_string(path).expect("read rust-toolchain.toml");
    let start = text.find(TABLE).expect("a [toolchain] table");
    text.get(start..)
        .expect("the table starts at a character")
        .trim_end()
        .replace("\r\n", "\n")
}

#[test]
fn the_libraries_build_with_the_toolchain_of_the_core() {
    let libraries = toolchain(".");
    assert!(libraries.contains("channel = "), "{libraries}");
    assert_eq!(libraries, toolchain("../basicnext"));
}
