// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{TestDir, bnc, bni, dual_parity, run, workspace_root};
use std::fs;
use std::process::Command;

fn native_matches_interpreter(relative_path: &str) {
    dual_parity(relative_path, None);
}

#[test]
fn private_tmpdir_has_zero_new_files_after_green_build_and_run() {
    let private_tmp = TestDir::new("private-tmp").expect("create private tmp");
    let work = TestDir::new("private-tmp-work").expect("create work dir");
    let source = work.join("hello.bn");
    fs::write(
        &source,
        "FUNCTION Start() AS VOID\nPRINT \"ok\"\nEND FUNCTION\n",
    )
    .expect("write");
    let artifact = work.join(format!("hello{}", std::env::consts::EXE_SUFFIX));

    let built = run(
        bnc()
            .current_dir(work.path())
            .env("TMPDIR", private_tmp.path())
            .args([source.as_os_str(), "-o".as_ref(), artifact.as_os_str()]),
        None,
        std::time::Duration::from_secs(30),
    )
    .expect("run bnc");
    assert!(built.status.success(), "bnc failed");

    let ran_bnc = run(
        Command::new(&artifact)
            .current_dir(work.path())
            .env("TMPDIR", private_tmp.path()),
        None,
        std::time::Duration::from_secs(30),
    )
    .expect("run bnc artifact");
    assert!(ran_bnc.status.success());

    let ran_bni = run(
        bni()
            .current_dir(work.path())
            .env("TMPDIR", private_tmp.path())
            .args(["run".as_ref(), source.as_os_str()]),
        None,
        std::time::Duration::from_secs(30),
    )
    .expect("run bni");
    assert!(ran_bni.status.success());

    let leftover: Vec<_> = fs::read_dir(private_tmp.path())
        .expect("read private tmp")
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .collect();
    assert!(
        leftover.is_empty(),
        "private TMPDIR must have zero leftover files after green build/run: {leftover:?}"
    );
}

#[test]
fn sqlite_example_tour_matches_across_backends() {
    let path = "examples/sqlite.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run sqlite example");
    assert_eq!(output.status.code(), Some(0));
    native_matches_interpreter(path);
}

#[test]
fn sqlite_basic_matches_across_backends() {
    let path = "tests/host/sqlite_basic.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run sqlite basic");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "CHANGES: 1\nLAST_ID: 3\nROWS: 3\nCOLS: 3\nROW0: 1 Alpha 10.5\nROW2: 3 Gamma 35.75\nBASIC_COMPLETE\n"
    );
    native_matches_interpreter(path);
}

#[test]
fn sqlite_modes_matches_across_backends() {
    let path = "tests/host/sqlite_modes.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run sqlite modes");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "OPEN_EXISTING_MISSING: 1 BNSqlite.OpenExisting\nOPEN_AND_POPULATED\nEXIST_ROWS: 1\nRO_QUERY_ROWS: 1\nRO_WRITE_REJECTED: 7 BNSqlite.Connection.Exec\nMODES_COMPLETE\n"
    );
    native_matches_interpreter(path);
}

#[test]
fn sqlite_transactions_matches_across_backends() {
    let path = "tests/host/sqlite_transactions.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run sqlite transactions");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "AFTER_ROLLBACK_COUNT: 0\nAFTER_COMMIT: 2 Committed\nTX_COMPLETE\n"
    );
    native_matches_interpreter(path);
}

#[test]
fn sqlite_memory_matches_across_backends() {
    let path = "tests/host/sqlite_memory.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run sqlite memory");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "MEM_VAL_1: 15\nISOLATION_VERIFIED: TRUE\nMEMORY_COMPLETE\n"
    );
    native_matches_interpreter(path);
}

#[test]
fn sqlite_security_matches_across_backends() {
    let path = "tests/host/sqlite_security.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run sqlite security");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "PATH_TRAVERSAL_REJECTED: TRUE\nRO_TRAVERSAL_REJECTED: TRUE\nEX_TRAVERSAL_REJECTED: TRUE\nMULTI_EXEC_REJECTED: TRUE\nMULTI_QUERY_REJECTED: TRUE\nSECURITY_COMPLETE\n"
    );
    native_matches_interpreter(path);
}

#[test]
fn sqlite_errors_matches_across_backends() {
    let path = "tests/host/sqlite_errors.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run sqlite errors");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "SYNTAX_ERROR_VERIFIED: TRUE\nSCHEMA_ERROR_VERIFIED: TRUE\nCONSTRAINT_VERIFIED: TRUE\nMISUSE_EXEC_VERIFIED: TRUE\nMISUSE_QUERY_VERIFIED: TRUE\nCLOSED_EXEC_VERIFIED: TRUE\nCLOSED_CLOSE_VERIFIED: TRUE\nERRORS_COMPLETE\n"
    );
    native_matches_interpreter(path);
}

#[test]
fn sqlite_types_and_empty_blob_match_on_both_backends() {
    let path = "tests/fixtures/sqlite-types-and-empty-blob.bn";
    native_matches_interpreter(path);
    let nul_path = "tests/fixtures/sqlite-nul.bn";
    native_matches_interpreter(nul_path);
}

#[test]
fn the_end_of_an_async_task_closes_its_connections() {
    let path = "tests/fixtures/dispatch-task-end-closes-sqlite.bn";
    let full_path = workspace_root().join(path);
    let directory = TestDir::new("task-end-sqlite").expect("create directory");
    let output_path = directory.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let built = bnc()
        .args([
            "-o".as_ref(),
            output_path.as_os_str(),
            full_path.as_os_str(),
        ])
        .output()
        .expect("run bnc");
    assert_eq!(built.status.code(), Some(0));

    let interpreted_dir = TestDir::new("task-end-sqlite-bni").expect("create directory");
    let interpreted = bni()
        .args(["run".as_ref(), full_path.as_os_str()])
        .current_dir(interpreted_dir.path())
        .output()
        .expect("run interpreter");
    assert_eq!(interpreted.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&interpreted.stdout),
        "database free\nrows: 1\n"
    );

    let native_dir = TestDir::new("task-end-sqlite-native").expect("create directory");
    let compiled = Command::new(&output_path)
        .current_dir(native_dir.path())
        .output()
        .expect("run compiled artifact");
    assert_eq!(compiled.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&compiled.stdout),
        "database free\nrows: 1\n"
    );
}
