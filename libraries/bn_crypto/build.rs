// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Generates this library's catalog (`catalog/`) with the generator the
//! core uses for its own.

#![expect(clippy::expect_used, reason = "a build script fails the build")]
#![expect(clippy::panic, reason = "a build script fails the build")]

fn main() {
    let manifest =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    bn_catalog_build::generate(&manifest.join("catalog"));
    let modules = manifest.join("../../modules/bn");
    let binding = modules.join("BNCrypto.binding");
    let source = modules.join("BNCrypto.bn");
    for path in [&binding, &source] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    bn_catalog_build::generate_module_constants(&source);
    let code = bn_thunk_build::library_code(&bn_thunk_build::Library {
        binding: &binding,
        source: &source,
        callee: bn_thunk_build::Callee::Rust("crate".to_owned()),
        prefix: "Crypto",
        thunk_lookup: "library_thunk",
        layout_lookup: "struct_layout",
    })
    .unwrap_or_else(|error| panic!("crypto thunks: {error}"));
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("out dir"))
        .join("crypto_thunks.rs");
    std::fs::write(out, code).expect("write crypto thunks");
}
