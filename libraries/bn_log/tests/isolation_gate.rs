// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolation gate for `bn_core_log` and `bn_log`:
//! - Zero `basicnext` runtime crate dependencies in `Cargo.toml`
//! - Zero `bn_rt_*`, `bn_report_set`, or `bn_abi_verify_layout` symbols in
//!   both `libbn_log.a` (`staticlib`) and `libbn_log.dylib`/`.so` (`cdylib`)
//! - Every ABI-0 export and `bn_log_library_info` present in both artifacts.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::fs;
use std::path::Path;
use std::process::Command;

use harness::{bnstd_root, ensure_bn_log_built};

const REQUIRED_EXPORTS: &[&str] = &[
    "bn_log_library_info",
    "bn_log_logger_destroy",
    "bn_log_logger_new",
    "bn_log_logger_native_write",
    "bn_log_logger_native_access",
    "bn_log_logger_set_level",
    "bn_log_logger_native_set_defaults",
    "bn_log_logger_native_set_access_defaults",
    "bn_log_logger_flush",
    "bn_log_logger_close",
];

const FORBIDDEN_SUBSTRINGS: &[&str] = &["bn_rt_", "bn_report_set", "bn_abi_verify_layout"];

fn nm_symbols(artifact: &Path, is_archive: bool) -> String {
    let tool = if Command::new("llvm-nm").arg("--version").output().is_ok() {
        "llvm-nm"
    } else {
        "nm"
    };
    let output = Command::new(tool)
        .arg(artifact)
        .output()
        .unwrap_or_else(|error| unreachable!("run {tool} on {}: {error}", artifact.display()));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if is_archive {
        assert!(
            !stdout.is_empty(),
            "{tool} produced empty symbol table for {}",
            artifact.display()
        );
    } else {
        assert!(
            output.status.success(),
            "{tool} failed on {}: {}",
            artifact.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    stdout
}

#[test]
fn runtime_manifests_stay_isolated_from_basicnext_internals() {
    let root = bnstd_root();
    let core_toml = fs::read_to_string(root.join("libraries/bn_core_log/Cargo.toml"))
        .unwrap_or_else(|error| unreachable!("read bn_core_log/Cargo.toml: {error}"));
    assert!(
        !core_toml.contains("basicnext"),
        "bn_core_log must have zero basicnext dependencies"
    );

    let abi_toml = fs::read_to_string(root.join("libraries/bn_log/Cargo.toml"))
        .unwrap_or_else(|error| unreachable!("read bn_log/Cargo.toml: {error}"));
    let runtime_section = abi_toml
        .split("[build-dependencies]")
        .next()
        .unwrap_or(&abi_toml);
    assert!(
        !runtime_section.contains("basicnext"),
        "bn_log runtime dependencies must not reference basicnext: {runtime_section}"
    );
    assert!(
        abi_toml.contains("\"staticlib\"") && abi_toml.contains("\"cdylib\""),
        "bn_log must emit both staticlib and cdylib"
    );
}

#[test]
fn built_static_and_shared_artifacts_have_zero_bn_rt_symbols_and_all_exports() {
    let (static_lib, shared_lib) = ensure_bn_log_built();
    for (label, path, is_archive) in [
        ("staticlib", static_lib.as_path(), true),
        ("cdylib", shared_lib.as_path(), false),
    ] {
        let symbols = nm_symbols(path, is_archive);
        for forbidden in FORBIDDEN_SUBSTRINGS {
            let offenders: Vec<&str> = symbols
                .lines()
                .filter(|line| line.contains(forbidden))
                .collect();
            assert!(
                offenders.is_empty(),
                "{label} ({}) contains forbidden symbol '{forbidden}': {offenders:?}",
                path.display()
            );
        }
        for export in REQUIRED_EXPORTS {
            assert!(
                symbols.lines().any(|line| line.contains(export)),
                "{label} ({}) is missing required export '{export}'",
                path.display()
            );
        }
    }
}
