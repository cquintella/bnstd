// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Shared integration harness for running `BNLog` programs on `bni`
//! (dynamic shared object), `bnc` (static archive), and `bnc --dynamic-libraries`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// Temporary test workspace cleaned up automatically on drop.
pub(crate) struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    pub(crate) fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("bn-log-{label}-{}-{id}", std::process::id()));
        drop(fs::remove_dir_all(&path));
        let created = fs::create_dir_all(&path);
        assert!(created.is_ok(), "create scratch dir {}", path.display());
        set_owner_only_mode(&path);
        Self { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}

pub(crate) fn set_owner_only_mode(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        drop(fs::set_permissions(path, fs::Permissions::from_mode(0o755)));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

pub(crate) fn bnstd_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

pub(crate) fn basicnext_root() -> PathBuf {
    bnstd_root()
        .parent()
        .map_or_else(|| PathBuf::from("../basicnext"), |p| p.join("basicnext"))
}

pub(crate) fn bnstd_profile_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::new());
    exe.parent()
        .and_then(Path::parent)
        .map_or_else(|| bnstd_root().join("target/debug"), Path::to_path_buf)
}

pub(crate) fn bni_bin() -> PathBuf {
    let bin = basicnext_root()
        .join("target/debug")
        .join(format!("bni{}", std::env::consts::EXE_SUFFIX));
    assert!(
        bin.is_file(),
        "bni binary missing at {} (run basicnext/scripts/build-test-prereqs.sh)",
        bin.display()
    );
    bin
}

pub(crate) fn bnc_bin() -> PathBuf {
    let bin = basicnext_root()
        .join("target/debug")
        .join(format!("bnc{}", std::env::consts::EXE_SUFFIX));
    assert!(
        bin.is_file(),
        "bnc binary missing at {} (run basicnext/scripts/build-test-prereqs.sh)",
        bin.display()
    );
    bin
}

pub(crate) fn bn_rt_archive() -> PathBuf {
    let name = if cfg!(windows) {
        "bn_rt.lib"
    } else {
        "libbn_rt.a"
    };
    let archive = basicnext_root().join("target/debug").join(name);
    assert!(
        archive.is_file(),
        "bn_rt archive missing at {} (run basicnext/scripts/build-test-prereqs.sh)",
        archive.display()
    );
    archive
}

pub(crate) fn dyn_target_dir() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

pub(crate) fn shared_lib_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "libbn_log.dylib"
    } else if cfg!(windows) {
        "bn_log.dll"
    } else {
        "libbn_log.so"
    }
}

pub(crate) fn static_lib_name() -> &'static str {
    if cfg!(windows) {
        "bn_log.lib"
    } else {
        "libbn_log.a"
    }
}

pub(crate) fn ensure_bn_log_built() -> (PathBuf, PathBuf) {
    let profile = bnstd_profile_dir();
    let static_lib = profile.join(static_lib_name());
    let shared_lib = profile.join(shared_lib_name());
    if !static_lib.is_file() || !shared_lib.is_file() {
        let mut cmd = Command::new("cargo");
        cmd.arg("build")
            .arg("--manifest-path")
            .arg(bnstd_root().join("Cargo.toml"))
            .arg("-p")
            .arg("bn_log");
        if profile.ends_with("release") {
            cmd.arg("--release");
        }
        let status = cmd.status();
        assert!(
            status.is_ok_and(|s| s.success()),
            "cargo build -p bn_log failed"
        );
    }
    assert!(static_lib.is_file(), "missing {}", static_lib.display());
    assert!(shared_lib.is_file(), "missing {}", shared_lib.display());
    (static_lib, shared_lib)
}

pub(crate) fn stage_dynamic_root(scratch: &ScratchDir, shared_lib: &Path) -> (PathBuf, PathBuf) {
    stage_dynamic_root_with_extra(scratch, shared_lib, "")
}

pub(crate) fn stage_dynamic_root_with_extra(
    scratch: &ScratchDir,
    shared_lib: &Path,
    extra_toml: &str,
) -> (PathBuf, PathBuf) {
    let root = scratch.join("native-root");
    let target = root.join(dyn_target_dir());
    assert!(
        fs::create_dir_all(&target).is_ok(),
        "create {}",
        target.display()
    );
    set_owner_only_mode(&root);
    set_owner_only_mode(&target);
    let staged = target.join(shared_lib_name());
    assert!(
        fs::copy(shared_lib, &staged).is_ok(),
        "copy {} -> {}",
        shared_lib.display(),
        staged.display()
    );
    set_owner_only_mode(&staged);
    let config = scratch.join("bnconfig.toml");
    let escaped = root.to_string_lossy().replace('\\', "\\\\");
    let body = format!("[host.libraries]\nnative_roots = [\"{escaped}\"]\n{extra_toml}");
    assert!(fs::write(&config, body).is_ok(), "write bnconfig.toml");
    (root, config)
}

pub(crate) fn stage_static_home(scratch: &ScratchDir, static_lib: &Path) -> PathBuf {
    let home = scratch.join("static-home");
    let mods = home.join("share/bn/modules/bn");
    let libs = home.join("share/bn/lib");
    assert!(
        fs::create_dir_all(&mods).is_ok(),
        "create static modules dir"
    );
    assert!(fs::create_dir_all(&libs).is_ok(), "create static libs dir");
    let src_mods = bnstd_root().join("modules/bn");
    for name in ["BNLog.bn", "BNLog.binding"] {
        assert!(
            fs::copy(src_mods.join(name), mods.join(name)).is_ok(),
            "copy {name} to static home"
        );
    }
    assert!(
        fs::copy(static_lib, libs.join(static_lib_name())).is_ok(),
        "copy static lib to static home"
    );
    home
}

pub(crate) fn run_bni(source: &Path, config: Option<&Path>, extra_env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(bni_bin());
    cmd.arg("run")
        .arg(source)
        .env("BN_HOME", bnstd_root())
        .env_remove("BN_LIBRARY_PATH")
        .env_remove("BN_HOST_CONFIG");
    if let Some(cfg) = config {
        cmd.env("BN_HOST_CONFIG", cfg);
    }
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    cmd.output()
        .unwrap_or_else(|error| unreachable!("run bni failed: {error}"))
}

pub(crate) fn check_bni(source: &Path) -> Output {
    Command::new(bni_bin())
        .arg("check")
        .arg(source)
        .env("BN_HOME", bnstd_root())
        .env_remove("BN_LIBRARY_PATH")
        .env_remove("BN_HOST_CONFIG")
        .output()
        .unwrap_or_else(|error| unreachable!("bni check failed: {error}"))
}

pub(crate) fn compile_bnc_static(source: &Path, home: &Path, out: &Path) -> Output {
    Command::new(bnc_bin())
        .arg(source)
        .arg("-o")
        .arg(out)
        .arg("--no-log")
        .env("BN_HOME", home)
        .env("BN_RT_LIB", bn_rt_archive())
        .env_remove("BN_LIBRARY_PATH")
        .env_remove("BN_HOST_CONFIG")
        .output()
        .unwrap_or_else(|error| unreachable!("bnc static failed: {error}"))
}

pub(crate) fn compile_bnc_dynamic(source: &Path, out: &Path) -> Output {
    Command::new(bnc_bin())
        .arg("--dynamic-libraries")
        .arg(source)
        .arg("-o")
        .arg(out)
        .arg("--no-log")
        .env("BN_HOME", bnstd_root())
        .env("BN_RT_LIB", bn_rt_archive())
        .env_remove("BN_LIBRARY_PATH")
        .env_remove("BN_HOST_CONFIG")
        .output()
        .unwrap_or_else(|error| unreachable!("bnc dynamic failed: {error}"))
}

pub(crate) fn run_executable(
    exe: &Path,
    config: Option<&Path>,
    extra_env: &[(&str, &str)],
    args: &[&str],
) -> Output {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .env_remove("BN_LIBRARY_PATH")
        .env_remove("BN_HOST_CONFIG");
    if let Some(cfg) = config {
        cmd.env("BN_HOST_CONFIG", cfg);
    }
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    cmd.output()
        .unwrap_or_else(|error| unreachable!("run exe failed: {error}"))
}

pub(crate) fn escape_bn_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\")
}
