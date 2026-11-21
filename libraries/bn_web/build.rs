// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Generates this library's catalog (`catalog/`) and `BNWeb` thunks with the
//! core's shared generators (`bn_catalog_build` and `bn_thunk_build`).

#![expect(clippy::expect_used, reason = "a build script fails the build")]
#![expect(clippy::panic, reason = "a build script fails the build")]

use std::env;
use std::fs;
use std::path::Path;

use bn_thunk_build::{Callee, Library};

fn main() {
    let manifest = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("manifest dir")).to_path_buf();
    bn_catalog_build::generate(&manifest.join("catalog"));
    let modules = manifest.join("../../modules/bn");
    let binding = modules.join("BNWeb.binding");
    let source = modules.join("BNWeb.bn");
    bn_catalog_build::generate_module_constants(&source);
    for path in [&binding, &source] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let code = bn_thunk_build::library_code_excluding(
        &Library {
            binding: &binding,
            source: &source,
            callee: Callee::Rust("crate".to_owned()),
            prefix: "Web",
            thunk_lookup: "generated_thunk",
            layout_lookup: "struct_layout",
        },
        &["bn_web_server_add_filter", "bn_web_server_route"],
    )
    .unwrap_or_else(|error| panic!("web thunks: {error}"));
    let out = Path::new(&env::var("OUT_DIR").expect("out dir")).join("web_thunks.rs");
    fs::write(out, code).expect("write thunks");
}
