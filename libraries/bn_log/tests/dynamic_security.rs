// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Shared-object dynamic loader security tests for `BNLog`:
//! - `bni check` succeeds without any shared object on disk
//! - `bni run` and `bnc --dynamic-libraries` refuse `BN_LIBRARY_PATH`,
//!   missing root, symlinked provider, and interface-hash mismatch with
//!   `LIBRARY_LOAD_REFUSED` (exit status 2 before `Start`).

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::fs;
use std::path::{Path, PathBuf};

use harness::{
    ScratchDir, bnstd_profile_dir, check_bni, compile_bnc_dynamic, dyn_target_dir,
    ensure_bn_log_built, run_bni, run_executable, set_owner_only_mode, shared_lib_name,
    stage_dynamic_root,
};

fn assert_refused(label: &str, output: &std::process::Output) {
    assert_eq!(
        output.status.code(),
        Some(2),
        "{label}: expected exit 2, got {:?}, stdout={}, stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("LIBRARY_LOAD_REFUSED"),
        "{label}: expected LIBRARY_LOAD_REFUSED, got: {stderr}"
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout).contains("SHOULD_NOT_RUN"),
        "{label}: Start() must not run on refusal"
    );
}

fn write_config(path: &Path, native_root: &Path) {
    let escaped = native_root.to_string_lossy().replace('\\', "\\\\");
    let body = format!("[host.libraries]\nnative_roots = [\"{escaped}\"]\n");
    assert!(
        fs::write(path, body).is_ok(),
        "write config {}",
        path.display()
    );
}

fn prepare_empty_root(scratch: &ScratchDir, name: &str) -> (PathBuf, PathBuf) {
    let root = scratch.join(name);
    let target = root.join(dyn_target_dir());
    assert!(
        fs::create_dir_all(&target).is_ok(),
        "create target dir {name}"
    );
    set_owner_only_mode(&root);
    set_owner_only_mode(&target);
    let cfg = scratch.join(format!("{name}.toml"));
    write_config(&cfg, &root);
    (target, cfg)
}

#[test]
fn bni_check_succeeds_without_shared_object_and_runtime_enforces_loader_security() {
    let (_, shared_lib) = ensure_bn_log_built();
    let scratch = ScratchDir::new("dyn-sec");

    let source = scratch.join("probe.bn");
    assert!(
        fs::write(
            &source,
            r#"IMPORT BNLog AS Log
FUNCTION Start() AS VOID
    PRINT "SHOULD_NOT_RUN"
    LET l AS Log.Logger OR Error = Log.Logger.New("p", "JSON", "NULL")
    PRINT l IS Error
END FUNCTION
"#
        )
        .is_ok(),
        "write probe source"
    );

    let checked = check_bni(&source);
    assert!(
        checked.status.success(),
        "bni check must succeed without shared object: {}",
        String::from_utf8_lossy(&checked.stderr)
    );

    let dyn_exe = scratch.join(format!("probe-dyn{}", std::env::consts::EXE_SUFFIX));
    let built = compile_bnc_dynamic(&source, &dyn_exe);
    assert!(
        built.status.success(),
        "bnc --dynamic-libraries failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );

    let (valid_root, valid_cfg) = stage_dynamic_root(&scratch, &shared_lib);
    let root_str = valid_root.to_string_lossy().into_owned();
    assert_refused(
        "bni BN_LIBRARY_PATH",
        &run_bni(&source, Some(&valid_cfg), &[("BN_LIBRARY_PATH", &root_str)]),
    );
    assert_refused(
        "bnc-dyn BN_LIBRARY_PATH",
        &run_executable(
            &dyn_exe,
            Some(&valid_cfg),
            &[("BN_LIBRARY_PATH", &root_str)],
            &[],
        ),
    );

    let (_, empty_cfg) = prepare_empty_root(&scratch, "empty-root");
    assert_refused("bni missing lib", &run_bni(&source, Some(&empty_cfg), &[]));
    assert_refused(
        "bnc-dyn missing lib",
        &run_executable(&dyn_exe, Some(&empty_cfg), &[], &[]),
    );

    #[cfg(unix)]
    {
        let (link_target, link_cfg) = prepare_empty_root(&scratch, "symlink-root");
        assert!(
            std::os::unix::fs::symlink(&shared_lib, link_target.join(shared_lib_name())).is_ok(),
            "create provider symlink"
        );
        assert_refused("bni symlink", &run_bni(&source, Some(&link_cfg), &[]));
        assert_refused(
            "bnc-dyn symlink",
            &run_executable(&dyn_exe, Some(&link_cfg), &[], &[]),
        );
    }

    let wrong_name = if cfg!(target_os = "macos") {
        "libbn_string.dylib"
    } else if cfg!(windows) {
        "bn_string.dll"
    } else {
        "libbn_string.so"
    };
    let wrong_src = bnstd_profile_dir().join(wrong_name);
    if wrong_src.is_file() {
        let (bad_target, bad_cfg) = prepare_empty_root(&scratch, "hash-mismatch-root");
        assert!(
            fs::copy(&wrong_src, bad_target.join(shared_lib_name())).is_ok(),
            "copy mismatched provider"
        );
        assert_refused("bni hash mismatch", &run_bni(&source, Some(&bad_cfg), &[]));
        assert_refused(
            "bnc-dyn hash mismatch",
            &run_executable(&dyn_exe, Some(&bad_cfg), &[], &[]),
        );
    }
}
