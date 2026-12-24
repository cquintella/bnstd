// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Generates one constant per entry of `catalog/provider.txt`. The shared
//! provider ABI takes nothing from the core, its catalog generator included,
//! so this reads the plain form only: `key = value`, without escapes.

#![expect(clippy::expect_used, reason = "a build script fails the build")]

use std::fmt::Write as _;
use std::path::PathBuf;

const CATALOG: &str = "catalog/provider.txt";

fn main() {
    println!("cargo:rerun-if-changed={CATALOG}");
    println!("cargo:rerun-if-changed=build.rs");
    let text = std::fs::read_to_string(CATALOG).expect("the provider catalog");
    let mut out = String::from("/// The entries of `provider.txt`.\npub mod provider {\n");
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once(" = ").expect("`key = value`");
        assert!(!value.contains('\\'), "an escape in `{line}`");
        let name = key.replace('.', "_").to_ascii_uppercase();
        writeln!(
            out,
            "    /// `{key}`\n    pub const {name}: &str = {value:?};"
        )
        .expect("a String");
    }
    out.push_str("}\n");
    let target = PathBuf::from(std::env::var_os("OUT_DIR").expect("out dir")).join("catalog.rs");
    std::fs::write(target, out).expect("write the constants");
}
