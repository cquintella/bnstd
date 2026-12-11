// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! SDK isolation and symbol-boundary gate for `bn_string`.
//!
//! Verifies that:
//! - `bn_core_string` has zero `basicnext` dependencies and forbids `unsafe`;
//! - `bn_string` depends at run time only on `bn_core_string`;
//! - neither `libbn_string.a` nor the shared object defines or imports any
//!   `bn_rt_*` symbol;
//! - every required `bn_string_*` entry point and `bn_string_library_info` is
//!   exported by the built artifacts.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[allow(dead_code, reason = "shared integration harness")]
mod harness;

const REQUIRED_EXPORTS: &[&str] = &[
    "bn_string_library_info",
    "bn_string_native_to_number_kind",
    "bn_string_native_to_int32",
    "bn_string_native_to_int64",
    "bn_string_native_to_float",
    "bn_string_string_destroy",
    "bn_string_string_new",
    "bn_string_string_len",
    "bn_string_string_length",
    "bn_string_string_is_empty",
    "bn_string_string_to_lower",
    "bn_string_string_to_upper",
    "bn_string_to_lower",
    "bn_string_to_upper",
    "bn_string_string_native_char_at",
    "bn_string_string_concat",
    "bn_string_string_contains",
    "bn_string_string_native_index_of",
    "bn_string_string_trim",
    "bn_string_string_native_tokenizer",
    "bn_string_string_native_number_kind",
    "bn_string_string_native_number_int32",
    "bn_string_string_native_number_int64",
    "bn_string_string_native_number_float",
    "bn_string_string_to_string",
    "bn_string_tokenizer_destroy",
    "bn_string_tokenizer_new",
    "bn_string_tokenizer_reset",
    "bn_string_tokenizer_native_next",
];

fn bnstd_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

fn target_profile_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::new());
    exe.parent()
        .and_then(Path::parent)
        .map_or_else(|| bnstd_root().join("target/debug"), Path::to_path_buf)
}

fn shared_lib_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "libbn_string.dylib"
    } else if cfg!(windows) {
        "bn_string.dll"
    } else {
        "libbn_string.so"
    }
}

fn static_lib_name() -> &'static str {
    if cfg!(windows) {
        "bn_string.lib"
    } else {
        "libbn_string.a"
    }
}

fn ensure_artifacts_built(profile_dir: &Path) -> (PathBuf, PathBuf) {
    let (static_lib, shared_lib) = harness::ensure_bn_string_built();
    assert_eq!(
        static_lib,
        profile_dir.join(static_lib_name()),
        "static artifact profile"
    );
    assert_eq!(
        shared_lib,
        profile_dir.join(shared_lib_name()),
        "shared artifact profile"
    );
    assert!(
        static_lib.is_file(),
        "static archive missing at {}",
        static_lib.display()
    );
    assert!(
        shared_lib.is_file(),
        "shared object missing at {}",
        shared_lib.display()
    );
    (static_lib, shared_lib)
}

#[test]
fn runtime_manifests_stay_isolated_from_basicnext_internals() {
    let root = bnstd_root();
    let core_manifest =
        fs::read_to_string(root.join("libraries/bn_core_string/Cargo.toml")).unwrap_or_default();
    assert!(
        !core_manifest.contains("basicnext"),
        "bn_core_string must not depend on basicnext"
    );
    let core_lib =
        fs::read_to_string(root.join("libraries/bn_core_string/src/lib.rs")).unwrap_or_default();
    assert!(
        core_lib.contains("#![forbid(unsafe_code)]"),
        "bn_core_string must forbid unsafe_code"
    );

    let provider_manifest =
        fs::read_to_string(root.join("libraries/bn_string/Cargo.toml")).unwrap_or_default();
    let runtime_section = provider_manifest
        .split("[dependencies]")
        .nth(1)
        .and_then(|rest| rest.split('[').next())
        .unwrap_or_default();
    for line in runtime_section.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let dep = trimmed.split('=').next().map(str::trim).unwrap_or_default();
        assert!(
            matches!(dep, "bn_core_string" | "bn_provider_abi"),
            "bn_string runtime dependency `{dep}` violates SDK isolation"
        );
    }
    let abi_manifest =
        fs::read_to_string(root.join("libraries/bn_provider_abi/Cargo.toml")).unwrap_or_default();
    assert!(
        !abi_manifest.contains("basicnext"),
        "shared provider ABI must not depend on basicnext"
    );
}

fn nm_output(path: &Path, dynamic_only: bool, is_archive: bool) -> String {
    let tool = if Command::new("llvm-nm").arg("--version").output().is_ok() {
        "llvm-nm"
    } else {
        "nm"
    };
    let mut cmd = Command::new(tool);
    if dynamic_only {
        cmd.arg("-g");
    }
    let output = cmd.arg(path).output();
    let Ok(output) = output else {
        unreachable!("failed to invoke nm on {}", path.display());
    };
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if is_archive {
        // Apple `nm` exits 1 when any `.o` member inside a Rust staticlib has
        // no symbol table, while still printing all symbols from valid members.
        assert!(
            !stdout.is_empty(),
            "nm produced no symbols for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    } else {
        assert!(
            output.status.success(),
            "nm failed on {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    stdout
}

#[cfg(windows)]
fn coff_output(path: &Path, option: &str) -> String {
    let output = Command::new("llvm-readobj")
        .arg(option)
        .arg(path)
        .output()
        .unwrap_or_else(|error| unreachable!("run llvm-readobj: {error}"));
    assert!(
        output.status.success(),
        "llvm-readobj failed for {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn str_test_1_built_artifacts_have_zero_bn_rt_symbols_and_all_exports() {
    let profile = target_profile_dir();
    let (static_lib, shared_lib) = ensure_artifacts_built(&profile);

    {
        for (label, path, is_archive) in [
            ("staticlib", &static_lib, true),
            ("cdylib", &shared_lib, false),
        ] {
            #[cfg(windows)]
            let symbols = if is_archive {
                nm_output(path, false, true)
            } else {
                format!(
                    "{}\n{}",
                    coff_output(path, "--coff-imports"),
                    coff_output(path, "--coff-exports")
                )
            };
            #[cfg(not(windows))]
            let symbols = nm_output(path, false, is_archive);
            for line in symbols.lines() {
                assert!(
                    !line.contains("bn_rt_")
                        && !line.contains("bn_report_set")
                        && !line.contains("bn_abi_verify_layout"),
                    "{label} must not define or import core runtime/host-owned ABI symbols: {line}"
                );
            }
            #[cfg(windows)]
            let exported = if is_archive {
                nm_output(path, true, true)
            } else {
                coff_output(path, "--coff-exports")
            };
            #[cfg(not(windows))]
            let exported = nm_output(path, true, is_archive);
            for required in REQUIRED_EXPORTS {
                assert!(
                    exported.lines().any(|line| {
                        let mut fields = line.split_whitespace().rev();
                        let symbol = fields.next().unwrap_or_default();
                        let kind = fields.next().unwrap_or_default();
                        (symbol == *required || symbol.strip_prefix('_') == Some(*required))
                            && (kind != "U")
                    }),
                    "{label} ({}) missing required export `{required}`",
                    path.display()
                );
            }
        }
    }
}
