// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Shared integration harness for running `BNMath` programs on `bni`
//! (dynamic shared object), `bnc` (static archive), and `bnc --dynamic-libraries`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static BUILT_ARTIFACTS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

pub(crate) struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    pub(crate) fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("bn-math-{label}-{}-{id}", std::process::id()));
        drop(fs::remove_dir_all(&path));
        #[allow(unused_mut, reason = "Unix sets creation mode")]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        assert!(
            builder.create(&path).is_ok(),
            "create scratch dir {}",
            path.display()
        );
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
        assert!(
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).is_ok(),
            "set private permissions on {}",
            path.display()
        );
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
        "libbn_math.dylib"
    } else if cfg!(windows) {
        "bn_math.dll"
    } else {
        "libbn_math.so"
    }
}

pub(crate) fn static_lib_name() -> &'static str {
    if cfg!(windows) {
        "bn_math.lib"
    } else {
        "libbn_math.a"
    }
}

pub(crate) fn ensure_bn_math_built() -> (PathBuf, PathBuf) {
    BUILT_ARTIFACTS
        .get_or_init(|| {
            let profile = bnstd_profile_dir();
            let static_lib = profile.join(static_lib_name());
            let shared_lib = profile.join(shared_lib_name());
            let mut cmd = Command::new("cargo");
            cmd.arg("build")
                .arg("--manifest-path")
                .arg(bnstd_root().join("Cargo.toml"))
                .arg("-p")
                .arg("bn_math");
            if profile.ends_with("release") {
                cmd.arg("--release");
            }
            let status = cmd.status();
            assert!(
                status.is_ok_and(|s| s.success()),
                "cargo build -p bn_math failed"
            );
            assert!(
                static_lib.is_file(),
                "static library missing: {}",
                static_lib.display()
            );
            assert!(
                shared_lib.is_file(),
                "shared library missing: {}",
                shared_lib.display()
            );
            (static_lib, shared_lib)
        })
        .clone()
}

pub(crate) fn stage_dynamic_root(dir: &ScratchDir, shared_lib: &Path) -> (PathBuf, PathBuf) {
    let providers = dir.join("providers");
    let arch_dir = providers.join(dyn_target_dir());
    assert!(
        fs::create_dir_all(&arch_dir).is_ok(),
        "create dynamic provider dir"
    );
    set_owner_only_mode(&providers);
    set_owner_only_mode(&arch_dir);
    let dest = arch_dir.join(shared_lib_name());
    assert!(
        fs::copy(shared_lib, &dest).is_ok(),
        "copy shared provider to {}",
        dest.display()
    );
    set_owner_only_mode(&dest);

    let config = dir.join("bnconfig.toml");
    assert!(
        fs::write(
            &config,
            "[host.libraries]\nnative_roots = [\"providers\"]\n"
        )
        .is_ok(),
        "write bnconfig.toml"
    );
    (config, dest)
}

pub(crate) fn run_bni(source: &Path, cwd: &Path, config: &Path) -> Output {
    let output = Command::new(bni_bin())
        .current_dir(cwd)
        .env("BN_HOST_CONFIG", config)
        .env_remove("BN_LIBRARY_PATH")
        .arg("run")
        .arg("--module-path")
        .arg(bnstd_root().join("modules/bn"))
        .arg(source)
        .output();
    match output {
        Ok(out) => out,
        Err(error) => unreachable!("failed to execute bni: {error}"),
    }
}

pub(crate) fn compile_bnc_static(source: &Path, artifact: &Path, static_dir: &Path) -> Output {
    let output = Command::new(bnc_bin())
        .env("BN_RT_LIB", bn_rt_archive())
        .env_remove("BN_LIBRARY_PATH")
        .arg("--module-path")
        .arg(bnstd_root().join("modules/bn"))
        .arg("--library-path")
        .arg(static_dir)
        .arg(source)
        .arg("-o")
        .arg(artifact)
        .output();
    match output {
        Ok(out) => out,
        Err(error) => unreachable!("failed to execute static bnc: {error}"),
    }
}

pub(crate) fn compile_bnc_dynamic(source: &Path, artifact: &Path) -> Output {
    let output = Command::new(bnc_bin())
        .env("BN_RT_LIB", bn_rt_archive())
        .env_remove("BN_LIBRARY_PATH")
        .arg("--module-path")
        .arg(bnstd_root().join("modules/bn"))
        .arg("--dynamic-libraries")
        .arg(source)
        .arg("-o")
        .arg(artifact)
        .output();
    match output {
        Ok(out) => out,
        Err(error) => unreachable!("failed to execute dynamic bnc: {error}"),
    }
}

pub(crate) fn run_executable(artifact: &Path, cwd: &Path, config: Option<&Path>) -> Output {
    let mut cmd = Command::new(artifact);
    cmd.current_dir(cwd).env_remove("BN_LIBRARY_PATH");
    if let Some(cfg) = config {
        cmd.env("BN_HOST_CONFIG", cfg);
    } else {
        cmd.env_remove("BN_HOST_CONFIG");
    }
    match cmd.output() {
        Ok(out) => out,
        Err(error) => unreachable!("failed to execute {}: {error}", artifact.display()),
    }
}

pub(crate) fn run_three_modes(label: &str, source_path: &Path) -> (Output, Output, Output) {
    let (static_lib, shared_lib) = ensure_bn_math_built();
    let dir = ScratchDir::new(label);
    let (config, _dest) = stage_dynamic_root(&dir, &shared_lib);

    let bni_out = run_bni(source_path, dir.path(), &config);

    let static_exe = dir.join(format!("static_app{}", std::env::consts::EXE_SUFFIX));
    let static_dir = static_lib.parent().unwrap_or_else(|| Path::new("."));
    let static_build = compile_bnc_static(source_path, &static_exe, static_dir);
    assert!(
        static_build.status.success(),
        "{label} static bnc failed: {}",
        String::from_utf8_lossy(&static_build.stderr)
    );
    let static_out = run_executable(&static_exe, dir.path(), None);

    let dyn_exe = dir.join(format!("dyn_app{}", std::env::consts::EXE_SUFFIX));
    let dyn_build = compile_bnc_dynamic(source_path, &dyn_exe);
    assert!(
        dyn_build.status.success(),
        "{label} dynamic bnc failed: {}",
        String::from_utf8_lossy(&dyn_build.stderr)
    );
    let dyn_out = run_executable(&dyn_exe, dir.path(), Some(&config));

    (bni_out, static_out, dyn_out)
}

pub(crate) fn assert_three_way_parity(label: &str, source_text: &str, expected_stdout: &str) {
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    assert!(fs::write(&source, source_text).is_ok(), "write main.bn");
    let (bni_out, static_out, dyn_out) = run_three_modes(label, &source);
    for (mode, out) in [
        ("bni", bni_out),
        ("bnc static", static_out),
        ("bnc dynamic", dyn_out),
    ] {
        assert!(
            out.status.success(),
            "{label} {mode} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert_eq!(stdout, expected_stdout, "{label} {mode} stdout");
        assert!(out.stderr.is_empty(), "{label} {mode} stderr must be empty");
    }
}

pub(crate) fn assert_three_way_stop(label: &str, source_text: &str, diagnostic: &str) {
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    assert!(fs::write(&source, source_text).is_ok(), "write main.bn");
    let (bni_out, static_out, dyn_out) = run_three_modes(label, &source);
    for (mode, out) in [
        ("bni", bni_out),
        ("bnc static", static_out),
        ("bnc dynamic", dyn_out),
    ] {
        assert!(!out.status.success(), "{label} {mode} must stop");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(diagnostic),
            "{label} {mode} expected diagnostic {diagnostic:?}, got:\n{stderr}"
        );
    }
}
