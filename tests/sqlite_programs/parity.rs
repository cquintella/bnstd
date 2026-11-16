// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{bnc, bni, workspace_root};
use std::fs;
use std::process::Command;

fn native_matches_interpreter(relative_path: &str) {
    let path = workspace_root().join(relative_path);
    let output_path = std::env::temp_dir().join(format!(
        "basicnext-parity-{}-{}",
        std::process::id(),
        relative_path.replace(['/', '.'], "_")
    ));
    let _ = fs::remove_file(&output_path);
    let built = bnc()
        .args([path.as_os_str(), "-o".as_ref(), output_path.as_os_str()])
        .output()
        .expect("run bnc");
    assert_eq!(
        built.status.code(),
        Some(0),
        "build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let compiled = Command::new(&output_path)
        .output()
        .expect("run compiled artifact");
    let interpreted = bni()
        .args(["run".as_ref(), path.as_os_str()])
        .output()
        .expect("run interpreter");
    let _ = fs::remove_file(&output_path);
    assert_eq!(
        compiled.status.code(),
        interpreted.status.code(),
        "status code"
    );
    assert_eq!(compiled.stdout, interpreted.stdout, "stdout");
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
    let probe = workspace_root().join("probe.db");
    let _ = fs::remove_file(&probe);
    let path = "tests/fixtures/dispatch-task-end-closes-sqlite.bn";
    let full_path = workspace_root().join(path);
    let temp_dir = std::env::temp_dir().join("task-end-sqlite-bnc");
    let _ = fs::create_dir_all(&temp_dir);
    let output_path = temp_dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let built = bnc()
        .args([
            "-o".as_ref(),
            output_path.as_os_str(),
            full_path.as_os_str(),
        ])
        .output()
        .expect("run bnc");
    assert_eq!(built.status.code(), Some(0));

    let _ = fs::remove_file(&probe);
    let interpreted = bni()
        .args(["run".as_ref(), full_path.as_os_str()])
        .output()
        .expect("run interpreter");
    assert_eq!(interpreted.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&interpreted.stdout),
        "database free\nrows: 1\n"
    );

    let _ = fs::remove_file(&probe);
    let compiled = Command::new(&output_path)
        .current_dir(workspace_root())
        .output()
        .expect("run compiled artifact");
    assert_eq!(compiled.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&compiled.stdout),
        "database free\nrows: 1\n"
    );

    let _ = fs::remove_file(&output_path);
    let _ = fs::remove_file(&probe);
}
