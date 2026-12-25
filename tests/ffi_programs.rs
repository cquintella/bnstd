// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNFfi` integration and parity tests in `bnstandardlibs`.

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    dead_code,
    unreachable_pub
)]

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[path = "web_support/mod.rs"]
mod support;
use support::{TestDir, bni, compile_native, run};

const MACOS_C_LIBRARY: &str = "libSystem.B.dylib";

const PROCESS_TIMEOUT: Duration = Duration::from_secs(30);

fn shared_library_filename_for_os(base_name: &str, target_os: &str) -> String {
    if target_os == "windows" {
        format!("{base_name}.dll")
    } else if target_os == "macos" {
        format!("lib{base_name}.dylib")
    } else {
        format!("lib{base_name}.so")
    }
}

fn shared_library_compiler_flags_for_os(target_os: &str) -> &'static [&'static str] {
    if target_os == "windows" {
        &["-shared", "-o"]
    } else if target_os == "macos" {
        &["-dynamiclib", "-o"]
    } else {
        &["-shared", "-fPIC", "-o"]
    }
}

fn build_c_library(source: &Path, out_dir: &Path, base_name: &str) -> PathBuf {
    let lib_name = shared_library_filename_for_os(base_name, env::consts::OS);
    let out_path = out_dir.join(&lib_name);

    let cc = env::var("CC").unwrap_or_else(|_| "clang".to_string());
    let mut cmd = Command::new(&cc);
    cmd.args(shared_library_compiler_flags_for_os(env::consts::OS))
        .arg(&out_path)
        .arg(source);

    let status = cmd.status().unwrap_or_else(|err| {
        panic!("failed to run C compiler {cc}: {err}");
    });
    assert!(
        status.success(),
        "C library build failed for {}",
        source.display()
    );
    out_path
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// A configuration whose C library directory is `directory`.
fn ffi_configuration(directory: &TestDir) -> PathBuf {
    let path = directory.join("bnconfig.toml");
    std::fs::write(&path, "[host.libraries]\nffi_paths = [\".\"]\n").expect("write configuration");
    path
}

#[test]
fn ffi_full_suite_parity_on_both_backends() {
    let root = manifest_dir();
    let temp_dir = TestDir::new("bnffi-test").expect("create test dir");
    let c_source = root.join("tests/ffi/bnffi_test.c");
    build_c_library(&c_source, temp_dir.path(), "bnffi_test");

    let bn_source = root.join("tests/ffi/test_full_suite.bn");

    // 1. Run under interpreter (bni)
    let mut bni_cmd = bni();
    bni_cmd
        .arg("run")
        .arg("--ffi-path")
        .arg(temp_dir.path())
        .arg(&bn_source);
    let bni_out = run(&mut bni_cmd, None, PROCESS_TIMEOUT).expect("run bni");
    assert!(
        bni_out.status.success(),
        "bni run failed (status {:?}):\nstderr: {}\nstdout: {}",
        bni_out.status.code(),
        String::from_utf8_lossy(&bni_out.stderr),
        String::from_utf8_lossy(&bni_out.stdout)
    );
    let bni_stdout = String::from_utf8_lossy(&bni_out.stdout);
    assert!(
        bni_stdout.contains("ALL INTERPRETER BNFfi TESTS PASSED"),
        "unexpected bni output: {bni_stdout}"
    );

    // 2. Compile and run under native compiler (bnc)
    let native_bin = compile_native(&bn_source, &temp_dir);
    let mut native_cmd = Command::new(&native_bin);
    native_cmd.env("BN_HOST_CONFIG", ffi_configuration(&temp_dir));
    let bnc_out = run(&mut native_cmd, None, PROCESS_TIMEOUT).expect("run compiled native binary");
    assert!(
        bnc_out.status.success(),
        "bnc binary failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&bnc_out.stdout),
        String::from_utf8_lossy(&bnc_out.stderr)
    );
    let bnc_stdout = String::from_utf8_lossy(&bnc_out.stdout);
    assert!(
        bnc_stdout.contains("ALL INTERPRETER BNFfi TESTS PASSED"),
        "unexpected bnc output: {bnc_stdout}"
    );

    // Parity assertion
    assert_eq!(
        bni_stdout, bnc_stdout,
        "Interpreter and compiler outputs must match exactly"
    );
}

#[test]
fn ffi_strlen_system_library_parity() {
    let root = manifest_dir();
    let temp_dir = TestDir::new("bnffi-strlen").expect("create test dir");
    // The program names the C library of macOS; each system has its own.
    let program = fs::read_to_string(root.join("tests/ffi/test_strlen.bn"))
        .expect("read test_strlen.bn")
        .replace(
            MACOS_C_LIBRARY,
            bn_core_ffi::ffi_loader::system_c_library_name(),
        );
    let bn_source = temp_dir.join("test_strlen.bn");
    fs::write(&bn_source, program).expect("write test_strlen.bn");

    // 1. bni run
    let mut bni_cmd = bni();
    bni_cmd.arg("run").arg(&bn_source);
    let bni_out = run(&mut bni_cmd, None, PROCESS_TIMEOUT).expect("run bni");
    assert!(
        bni_out.status.success(),
        "bni run failed (status {:?}):\nstderr: {}\nstdout: {}",
        bni_out.status.code(),
        String::from_utf8_lossy(&bni_out.stderr),
        String::from_utf8_lossy(&bni_out.stdout)
    );
    let bni_stdout = String::from_utf8_lossy(&bni_out.stdout);
    assert_eq!(bni_stdout.trim(), "LENGTH:  32");

    // 2. bnc run
    let native_bin = compile_native(&bn_source, &temp_dir);
    let mut native_cmd = Command::new(&native_bin);
    let bnc_out = run(&mut native_cmd, None, PROCESS_TIMEOUT).expect("run compiled binary");
    assert!(
        bnc_out.status.success(),
        "bnc binary failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&bnc_out.stdout),
        String::from_utf8_lossy(&bnc_out.stderr)
    );
    let bnc_stdout = String::from_utf8_lossy(&bnc_out.stdout);
    assert_eq!(bnc_stdout.trim(), "LENGTH:  32");
}

#[test]
fn ffi_handle_constructor_is_private() {
    let dir = TestDir::new("bnffi-private-ctor").expect("create test dir");
    let file = dir.join("main.bn");
    fs::write(
        &file,
        "IMPORT BNFfi AS C\nFUNCTION Start() AS VOID\n    LET h AS C.Handle = NEW C.Handle()\nEND FUNCTION\n",
    )
    .expect("write source");

    let mut bni_cmd = bni();
    bni_cmd.args(["check", file.to_str().expect("path")]);
    let bni_out = run(&mut bni_cmd, None, PROCESS_TIMEOUT).expect("run bni check");
    assert!(
        !bni_out.status.success(),
        "NEW C.Handle() must be rejected because CONSTRUCTOR is PRIVATE"
    );
}

#[test]
fn ffi_rejects_string_result_and_copies_foreign_strings() {
    let root = manifest_dir();
    let temp_dir = TestDir::new("bnffi-string-gate").expect("create test dir");
    let c_source = root.join("tests/ffi/bnffi_test.c");
    build_c_library(&c_source, temp_dir.path(), "bnffi_test");

    let file = temp_dir.join("main.bn");
    fs::write(
        &file,
        r#"IMPORT BNFfi AS C
FUNCTION Start() AS INTEGER
    LET args AS C.Args = NEW C.Args()
    LET bad_out AS C.String = NEW C.String("placeholder")
    LET bad_call AS VOID OR Error = C.Call("bnffi_test", "test_static_string", args, bad_out)
    IF NOT (bad_call IS Error) THEN
        PRINT "FAIL: C.String must be rejected as a return result"
        RETURN 1
    END IF
    IF bad_call.Code <> C.INVALID_SIGNATURE THEN
        PRINT "FAIL: expected INVALID_SIGNATURE, got ", bad_call.Code
        RETURN 1
    END IF

    LET handle_out AS C.HandleResult = NEW C.HandleResult()
    LET ok AS VOID OR Error = C.Call("bnffi_test", "test_static_string", args, handle_out)
    IF ok IS Error THEN
        PRINT "FAIL: ", ok.Message
        RETURN 1
    END IF
    LET h AS C.Handle OR NULL = handle_out.Value()
    IF h IS NULL THEN
        PRINT "FAIL: null handle"
        RETURN 1
    END IF
    LET copied AS STRING OR Error = h.ReadString()
    IF copied IS Error THEN
        PRINT "FAIL: ", copied.Message
        RETURN 1
    END IF
    RELEASE copied
    LET second AS STRING OR Error = h.ReadString()
    IF second IS Error THEN
        PRINT "FAIL: ", second.Message
        RETURN 1
    END IF
    PRINT second
    RETURN 0
END FUNCTION
"#,
    )
    .expect("write source");

    let mut bni_cmd = bni();
    bni_cmd
        .arg("run")
        .arg("--ffi-path")
        .arg(temp_dir.path())
        .arg(&file);
    let bni_out = run(&mut bni_cmd, None, PROCESS_TIMEOUT).expect("run bni");
    assert!(
        bni_out.status.success(),
        "bni failed:\nstderr: {}\nstdout: {}",
        String::from_utf8_lossy(&bni_out.stderr),
        String::from_utf8_lossy(&bni_out.stdout)
    );
    assert_eq!(
        String::from_utf8_lossy(&bni_out.stdout).trim(),
        "hello from C"
    );

    let native_bin = compile_native(&file, &temp_dir);
    let mut native_cmd = Command::new(&native_bin);
    native_cmd.env("BN_HOST_CONFIG", ffi_configuration(&temp_dir));
    let bnc_out = run(&mut native_cmd, None, PROCESS_TIMEOUT).expect("run bnc");
    assert!(
        bnc_out.status.success(),
        "bnc failed:\nstderr: {}\nstdout: {}",
        String::from_utf8_lossy(&bnc_out.stderr),
        String::from_utf8_lossy(&bnc_out.stdout)
    );
    assert_eq!(
        String::from_utf8_lossy(&bnc_out.stdout).trim(),
        "hello from C"
    );
}
