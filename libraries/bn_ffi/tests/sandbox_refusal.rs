// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `--sandbox` refuses a program that imports `BNFfi` before `Start`, in
//! `bni`, static `bnc` and `bnc --dynamic-libraries` (bnffi.md, section 4).

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test runs the toolchain"
)]

use std::fs;
use std::process::{Command, Output};

use bn_provider_test::{ScratchDir, bn_rt_archive, bnc_bin, bnstd_root, install_native_home};

const PROGRAM: &str = "\
IMPORT BNFfi AS C

FUNCTION Start() AS VOID
    PRINT \"ran\"
    LET value AS C.Int32 = NEW C.Int32(1)
    PRINT value.Value()
    RELEASE value
END FUNCTION
";

const REFUSAL: &str = "error[LIBRARY_LOAD_REFUSED]: --sandbox refuses `BNFfi`: it runs native code that the program chooses, which the sandbox cannot confine; run without --sandbox only if you trust the program";

fn assert_refused(mode: &str, output: &Output) {
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim_end(),
        REFUSAL,
        "{mode}"
    );
    assert_eq!(output.status.code(), Some(2), "{mode}");
    assert!(output.stdout.is_empty(), "{mode}: the program ran");
}

/// The three modes under `--sandbox`, with `modules` as the module path.
fn sandboxed(dir: &ScratchDir, modules: &std::path::Path) -> [Output; 3] {
    let source = dir.join("main.bn");
    fs::write(&source, PROGRAM).expect("write main.bn");
    let mut interpreted = Command::new(install_native_home(dir.path(), &["bn_ffi"]));
    interpreted.arg("run");
    let build = |flags: &[&str]| {
        let mut command = Command::new(bnc_bin());
        command
            .env("BN_HOME", dir.path())
            .env("BN_RT_LIB", bn_rt_archive())
            .arg("-o")
            .arg(dir.join("app.out"))
            .args(flags);
        command
    };
    [interpreted, build(&[]), build(&["--dynamic-libraries"])].map(|mut command| {
        command
            .current_dir(dir.path())
            .env_remove("BN_HOST_CONFIG")
            .env_remove("BN_LIBRARY_PATH")
            .arg("--sandbox")
            .arg("--module-path")
            .arg(modules)
            .arg(&source)
            .output()
            .expect("run the toolchain")
    })
}

#[test]
fn a_program_that_imports_bnffi_is_refused_before_start() {
    let dir = ScratchDir::new("ffi-sandbox");
    let outputs = sandboxed(&dir, &bnstd_root().join("modules/bn"));
    for (mode, output) in ["bni", "static bnc", "dynamic bnc"].iter().zip(&outputs) {
        assert_refused(mode, output);
    }
    assert!(!dir.join("app.out").exists(), "bnc wrote an executable");
}

/// A copy of the descriptor without `uses NativeCode` does not open the
/// library: its interface hash is another one.
#[test]
fn a_descriptor_without_the_mark_does_not_match_the_library() {
    let dir = ScratchDir::new("ffi-sandbox-copy");
    let modules = dir.join("copied");
    fs::create_dir(&modules).expect("create the module directory");
    let shipped = bnstd_root().join("modules/bn");
    fs::copy(shipped.join("BNFfi.bn"), modules.join("BNFfi.bn")).expect("copy the module");
    let descriptor = fs::read_to_string(shipped.join("BNFfi.binding")).expect("read descriptor");
    let unmarked = descriptor.replace("uses\tNativeCode\n", "");
    assert_ne!(unmarked, descriptor, "the shipped descriptor has the mark");
    fs::write(modules.join("BNFfi.binding"), unmarked).expect("write the descriptor");

    let [interpreted, linked, loaded] = sandboxed(&dir, &modules);
    for (mode, output) in [("bni", &interpreted), ("static bnc", &linked)] {
        assert!(!output.status.success(), "{mode} accepted the copy");
        assert!(output.stdout.is_empty(), "{mode}: the program ran");
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(errors.contains("interface hash"), "{mode}: {errors}");
    }
    // The dynamic executable checks the library when it starts.
    assert!(loaded.status.success(), "dynamic bnc builds");
    let started = Command::new(dir.join("app.out"))
        .current_dir(dir.path())
        .env_remove("BN_HOST_CONFIG")
        .env_remove("BN_LIBRARY_PATH")
        .output()
        .expect("run the executable");
    assert_eq!(started.status.code(), Some(2));
    assert!(started.stdout.is_empty(), "the program ran");
    let errors = String::from_utf8_lossy(&started.stderr);
    assert!(errors.contains("interface hash"), "{errors}");
}
