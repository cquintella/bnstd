// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Generates one thunk per native and handle record of the log descriptor,
//! and the two thunks of the crossing fixture, with the core's shared
//! generator (`bn_thunk_build`).

#![expect(clippy::expect_used, reason = "a build script fails the build")]
#![expect(clippy::panic, reason = "a build script fails the build")]

use std::env;
use std::fs;
use std::path::Path;

use bn_ir::binding::{AbiType, MemberBinding, ResultConvention};
use bn_thunk_build::{Callee, Library, Return, Signature, Thunk};

/// The fixture's handle class, as its descriptor names it (`Echo.Make`).
const FIXTURE_CLASS: &str = "Echo";

fn main() {
    let manifest = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("manifest")).to_path_buf();
    let modules = manifest.join("../../modules/bn");
    let binding_path = modules.join("BNLog.binding");
    let source_path = modules.join("BNLog.bn");
    let fixture_path = manifest.join("fixtures/crossing.binding");
    for path in [&binding_path, &source_path, &fixture_path] {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let mut code = bn_thunk_build::library_code(&Library {
        binding: &binding_path,
        source: &source_path,
        callee: Callee::Rust("super".to_owned()),
        prefix: "Log",
        thunk_lookup: "library_thunk",
        layout_lookup: "struct_layout",
    })
    .unwrap_or_else(|error| panic!("log thunks: {error}"));
    let (string_result, handle_result) = fixture_thunks(&fixture_path);
    code.push_str(&bn_thunk_build::thunk_code(
        &string_result,
        "STRING_RESULT",
        "Log",
    ));
    code.push_str(&bn_thunk_build::thunk_code(
        &handle_result,
        "HANDLE_RESULT",
        "Log",
    ));
    code.push_str(
        "\n#[must_use]\n\
         pub fn string_result_thunk() -> Option<&'static ::bn_abi::thunk::Entry> {\n    Some(&STRING_RESULT)\n}\n\n\
         #[must_use]\n\
         pub fn handle_result_thunk() -> Option<&'static ::bn_abi::thunk::Entry> {\n    Some(&HANDLE_RESULT)\n}\n",
    );
    let out = Path::new(&env::var("OUT_DIR").expect("out dir")).join("log_thunks.rs");
    fs::write(out, code).expect("write thunks");
}

/// The fixture's `string|error` and `handle|error` thunks. Its descriptor
/// has no module: each takes one STRING, and the result is declared by its
/// convention.
fn fixture_thunks(path: &Path) -> (Thunk, Thunk) {
    let fixture = bn_thunk_build::read_table(path).unwrap_or_else(|error| panic!("{error}"));
    let module = bn_thunk_build::ModuleSource::default();
    let callee = Callee::Rust("super::fixture".to_owned());
    let mut string_result = None;
    let mut handle_result = None;
    for (member, binding) in &fixture.members {
        let MemberBinding::Native(native) = binding else {
            continue;
        };
        let result = match native.result {
            ResultConvention::ValueOrError(AbiType::String) => "STRING",
            ResultConvention::ValueOrError(AbiType::Handle) => FIXTURE_CLASS,
            other => panic!("{member}: {other:?} is not a value-or-error fixture"),
        };
        let signature = Signature {
            parameters: vec!["STRING".to_owned()],
            result: result.to_owned(),
        };
        let thunk = bn_thunk_build::native_thunk(native, &signature, &module, &callee)
            .unwrap_or_else(|error| panic!("{error}"));
        match thunk.result {
            Return::StringOrError => string_result = Some(thunk),
            Return::HandleOrError => handle_result = Some(thunk),
            _ => panic!("{member} is not a value-or-error fixture"),
        }
    }
    (
        string_result.expect("one string|error fixture"),
        handle_result.expect("one handle|error fixture"),
    )
}
