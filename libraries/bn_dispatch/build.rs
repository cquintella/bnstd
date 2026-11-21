// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Generates one thunk per native and handle record of the BNDispatch
//! descriptor with the core's shared generator (`bn_thunk_build`).

#![expect(clippy::expect_used, reason = "a build script fails the build")]
#![expect(clippy::panic, reason = "a build script fails the build")]

use std::env;
use std::fs;
use std::path::Path;

use bn_thunk_build::{Callee, Library};

fn main() {
    let manifest = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("manifest")).to_path_buf();
    let modules = manifest.join("../../modules/bn");
    let binding = modules.join("BNDispatch.binding");
    let source = modules.join("BNDispatch.bn");
    for path in [&binding, &source] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let code = bn_thunk_build::library_code(&Library {
        binding: &binding,
        source: &source,
        callee: Callee::Rust("crate".to_owned()),
        prefix: "Dispatch",
        thunk_lookup: "generated_library_thunk",
        layout_lookup: "struct_layout",
    })
    .unwrap_or_else(|error| panic!("dispatch thunks: {error}"));
    let out = Path::new(&env::var("OUT_DIR").expect("out dir")).join("dispatch_thunks.rs");
    fs::write(out, code).expect("write thunks");
}
