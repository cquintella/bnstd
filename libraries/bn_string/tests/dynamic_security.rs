// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Shared-object loader security refusals for `BNString` on `bni` and
//! `bnc --dynamic-libraries` (0.7.md "Shared-object resolution and refusals").

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use harness::{
    ScratchDir, bni_bin, bnstd_root, compile_bnc_dynamic, ensure_bn_string_built, run_executable,
    stage_dynamic_root,
};
#[cfg(unix)]
use harness::{dyn_target_dir, set_owner_only_mode, shared_lib_name};

const SIMPLE_PROGRAM: &str = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET s AS S.String = NEW S.String(\"ok\")
    PRINT s.ToUpper().ToString()
END FUNCTION
";

fn assert_refused(label: &str, out: &Output) {
    assert_eq!(
        out.status.code(),
        Some(2),
        "{label}: expected exit 2, stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stdout.is_empty(),
        "{label}: stdout must be empty on pre-Start refusal"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("LIBRARY_LOAD_REFUSED"),
        "{label}: expected LIBRARY_LOAD_REFUSED, got:\n{stderr}"
    );
}

fn run_bni_with_env(
    dir: &Path,
    modules: &Path,
    source: &Path,
    config: &Path,
    library_path: Option<&Path>,
) -> Output {
    let mut cmd = Command::new(bni_bin());
    cmd.current_dir(dir)
        .env("BN_HOST_CONFIG", config)
        .arg("run")
        .arg("--module-path")
        .arg(modules)
        .arg(source);
    if let Some(env_path) = library_path {
        cmd.env("BN_LIBRARY_PATH", env_path);
    } else {
        cmd.env_remove("BN_LIBRARY_PATH");
    }
    match cmd.output() {
        Ok(out) => out,
        Err(error) => unreachable!("failed to run bni: {error}"),
    }
}

fn check_hash_mismatch(dir: &ScratchDir, modules: &Path, source: &Path, valid_cfg: &Path) {
    let tampered_modules = dir.join("tampered_modules");
    assert!(
        fs::create_dir_all(&tampered_modules).is_ok(),
        "create tampered modules dir"
    );
    let orig_bn = fs::read_to_string(modules.join("BNString.bn")).unwrap_or_default();
    let altered_bn = format!("EXPORT CONST HASH_DRIFT AS INTEGER = 999\n{orig_bn}");
    assert!(
        fs::write(tampered_modules.join("BNString.bn"), altered_bn).is_ok(),
        "write altered BNString.bn"
    );
    assert!(
        fs::copy(
            modules.join("BNString.binding"),
            tampered_modules.join("BNString.binding")
        )
        .is_ok(),
        "copy BNString.binding"
    );
    let interp_hash = run_bni_with_env(dir.path(), &tampered_modules, source, valid_cfg, None);
    assert_refused("bni hash mismatch", &interp_hash);
    assert!(
        String::from_utf8_lossy(&interp_hash.stderr).contains("interface hash does not match"),
        "bni must report a real interface hash mismatch: {}",
        String::from_utf8_lossy(&interp_hash.stderr)
    );
    let executable = dir.join(format!("hash_app{}", std::env::consts::EXE_SUFFIX));
    let build = Command::new(harness::bnc_bin())
        .current_dir(dir.path())
        .env("BN_RT_LIB", harness::bn_rt_archive())
        .env_remove("BN_LIBRARY_PATH")
        .arg("--module-path")
        .arg(&tampered_modules)
        .arg("--dynamic-libraries")
        .arg(source)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap_or_else(|error| unreachable!("run bnc for hash mismatch: {error}"));
    assert!(
        build.status.success(),
        "bnc: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let native_hash = run_executable(&executable, dir.path(), Some(valid_cfg));
    assert_refused("bnc hash mismatch", &native_hash);
    assert!(
        String::from_utf8_lossy(&native_hash.stderr).contains("interface hash does not match"),
        "bnc must report a real interface hash mismatch: {}",
        String::from_utf8_lossy(&native_hash.stderr)
    );
}

#[test]
fn str_test_1_runtime_enforces_loader_security() {
    let (_static_lib, shared_lib) = ensure_bn_string_built();
    let dir = ScratchDir::new("dyn-security");
    let source = dir.join("main.bn");
    assert!(fs::write(&source, SIMPLE_PROGRAM).is_ok(), "write main.bn");
    let modules = bnstd_root().join("modules/bn");

    // 1. bni check never loads or requires the shared object.
    let check_out = Command::new(bni_bin())
        .current_dir(dir.path())
        .env_remove("BN_HOST_CONFIG")
        .env_remove("BN_LIBRARY_PATH")
        .arg("check")
        .arg("--module-path")
        .arg(&modules)
        .arg(&source)
        .output();
    assert!(
        check_out.as_ref().is_ok_and(|o| o.status.success()),
        "bni check must succeed without shared object"
    );

    let (valid_cfg, staged_lib) = stage_dynamic_root(&dir, &shared_lib);
    let dyn_exe = dir.join(format!("sec_app{}", std::env::consts::EXE_SUFFIX));
    let built = compile_bnc_dynamic(&source, &dyn_exe);
    assert!(
        built.status.success(),
        "bnc --dynamic-libraries failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );

    // 2. Non-empty BN_LIBRARY_PATH is refused before Start on both backends.
    let env_dir = staged_lib.parent().unwrap_or_else(|| dir.path());
    let interp_env = run_bni_with_env(dir.path(), &modules, &source, &valid_cfg, Some(env_dir));
    assert_refused("bni BN_LIBRARY_PATH", &interp_env);
    let native_env = Command::new(&dyn_exe)
        .current_dir(dir.path())
        .env("BN_HOST_CONFIG", &valid_cfg)
        .env("BN_LIBRARY_PATH", env_dir)
        .output();
    assert_refused(
        "bnc BN_LIBRARY_PATH",
        &native_env.unwrap_or_else(|e| unreachable!("{e}")),
    );

    // 3. Missing root (empty native_roots) is refused before Start.
    let empty_cfg = dir.join("empty.toml");
    assert!(
        fs::write(&empty_cfg, "[host.libraries]\nnative_roots = []\n").is_ok(),
        "write empty.toml"
    );
    let interp_missing = run_bni_with_env(dir.path(), &modules, &source, &empty_cfg, None);
    assert_refused("bni missing root", &interp_missing);
    let native_missing = run_executable(&dyn_exe, dir.path(), Some(&empty_cfg));
    assert_refused("bnc missing root", &native_missing);

    // 4. Symlink below root is refused on Unix.
    #[cfg(unix)]
    {
        let sym_root = dir.join("sym_providers");
        let sym_arch = sym_root.join(dyn_target_dir());
        assert!(fs::create_dir_all(&sym_arch).is_ok(), "create sym arch dir");
        set_owner_only_mode(&sym_root);
        set_owner_only_mode(&sym_arch);
        let sym_path = sym_arch.join(shared_lib_name());
        assert!(
            std::os::unix::fs::symlink(&staged_lib, &sym_path).is_ok(),
            "create symlink"
        );
        let sym_cfg = dir.join("sym.toml");
        assert!(
            fs::write(
                &sym_cfg,
                "[host.libraries]\nnative_roots = [\"sym_providers\"]\n"
            )
            .is_ok(),
            "write sym.toml"
        );
        let interp_sym = run_bni_with_env(dir.path(), &modules, &source, &sym_cfg, None);
        assert_refused("bni symlink", &interp_sym);
        let native_sym = run_executable(&dyn_exe, dir.path(), Some(&sym_cfg));
        assert_refused("bnc symlink", &native_sym);
    }

    // 5. Interface hash mismatch.
    check_hash_mismatch(&dir, &modules, &source, &valid_cfg);
}
