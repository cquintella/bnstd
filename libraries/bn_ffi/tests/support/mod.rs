// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

use bn_provider_test::{Provider, ScratchDir, assert_outputs, bnstd_root};

pub(crate) const FFI: Provider = Provider::new("bn_ffi");

/// Marker in the test programs replaced by the absolute path of the C library.
pub(crate) const LIBRARY_MARKER: &str = "@LIBRARY@";

fn build_c_library(dir: &ScratchDir) -> PathBuf {
    let (name, flags): (&str, &[&str]) = if cfg!(windows) {
        ("bnffi_test.dll", &["-shared"])
    } else if cfg!(target_os = "macos") {
        ("libbnffi_test.dylib", &["-dynamiclib"])
    } else {
        ("libbnffi_test.so", &["-shared", "-fPIC"])
    };
    let library = dir.join(name);
    let compiler = std::env::var("CC").unwrap_or_else(|_| "clang".to_owned());
    let status = Command::new(compiler)
        .args(flags)
        .arg("-o")
        .arg(&library)
        .arg(bnstd_root().join("tests/ffi/bnffi_test.c"))
        .status()
        .expect("run the C compiler");
    assert!(status.success(), "the C test library builds");
    library
}

fn staged_program(dir: &ScratchDir, program: &str) -> PathBuf {
    let library = build_c_library(dir);
    let path = library.display().to_string().replace('\\', "/");
    let source = dir.join("main.bn");
    fs::write(&source, program.replace(LIBRARY_MARKER, &path)).expect("write main.bn");
    source
}

#[allow(dead_code, reason = "shared between integration tests")]
pub(crate) fn assert_program(label: &str, program: &str, expected: &str) {
    let dir = ScratchDir::new(label);
    let source = staged_program(&dir, program);
    assert_outputs(
        label,
        FFI.run_three_modes_in(&dir, label, &source),
        expected,
    );
}

#[allow(dead_code, reason = "shared between integration tests")]
pub(crate) fn run_program(label: &str, program: &str) -> (Output, Output, Output) {
    let dir = ScratchDir::new(label);
    let source = staged_program(&dir, program);
    FFI.run_three_modes_in(&dir, label, &source)
}
