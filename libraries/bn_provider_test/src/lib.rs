// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Shared integration harness for running a bnstd library's programs on
//! `bni` (dynamic shared object), `bnc` (static archive), and
//! `bnc --dynamic-libraries`. A test names its library once with
//! [`Provider::new`]; every helper builds and stages that provider.

#![allow(
    clippy::panic,
    clippy::missing_panics_doc,
    reason = "a test harness reports a broken precondition by failing the test"
)]

pub mod fake_host;
pub mod hostile;
pub mod loopback;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

/// A scratch directory, private to the user, removed when dropped.
#[derive(Debug)]
pub struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    #[must_use]
    pub fn new(label: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("bn-provider-{label}-{}-{id}", std::process::id()));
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

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.path));
    }
}

pub fn set_owner_only_mode(path: &Path) {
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

/// The root of this repository, spelled as Cargo spells it. `canonicalize`
/// would give `\\?\C:\...` on Windows, and Cargo builds a library again when the
/// path of its source changes spelling.
#[must_use]
pub fn bnstd_root() -> PathBuf {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    package
        .ancestors()
        .nth(2)
        .map_or_else(|| package.join("../.."), Path::to_path_buf)
}

#[must_use]
pub fn basicnext_root() -> PathBuf {
    bnstd_root()
        .parent()
        .map_or_else(|| PathBuf::from("../basicnext"), |p| p.join("basicnext"))
}

#[must_use]
pub fn bnstd_profile_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::new());
    exe.parent()
        .and_then(Path::parent)
        .map_or_else(|| bnstd_root().join("target/debug"), Path::to_path_buf)
}

#[must_use]
pub fn bni_bin() -> PathBuf {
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

#[must_use]
pub fn bnc_bin() -> PathBuf {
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

#[must_use]
pub fn bn_rt_archive() -> PathBuf {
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

#[must_use]
pub fn dyn_target_dir() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Builds every library once per test process and returns the folder of the
/// results.
///
/// The folder is not that of the running `cargo test`, whose files the rest of
/// the run still needs, and the set of packages is always the same: Cargo
/// chooses the features of a dependency by the set, so another one would build
/// the same files again.
fn built_libraries() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let running = bnstd_profile_dir();
        let target = running.parent().unwrap_or(&running).join("providers");
        let release = running.ends_with("release");
        let mut build = Command::new("cargo");
        build
            .args(["build", "--locked", "--workspace", "--lib"])
            .args(["--exclude", "bn_std", "--exclude", "bn_provider_test"])
            .arg("--manifest-path")
            .arg(bnstd_root().join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            // No test debugs a library; without this the folder is several
            // times larger.
            .env("CARGO_PROFILE_DEV_DEBUG", "0");
        // `cargo test` describes the package under test to its programs; a build
        // script that reads these would run again for every package.
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if text == "OUT_DIR"
                || text.starts_with("CARGO_MANIFEST_")
                || text.starts_with("CARGO_PKG_")
            {
                build.env_remove(&name);
            }
        }
        if release {
            build.arg("--release");
        }
        assert!(
            build.status().is_ok_and(|status| status.success()),
            "cargo build of the libraries failed"
        );
        target.join(if release { "release" } else { "debug" })
    })
}

/// Runs `source` with `bni`, the module path set to bnstd's modules and the
/// host configuration `config`, from `cwd`.
#[must_use]
pub fn run_bni(source: &Path, cwd: &Path, config: &Path) -> Output {
    run_bni_with(&bni_bin(), source, cwd, config, &[], &[])
}

fn run_bni_with(
    interpreter: &Path,
    source: &Path,
    cwd: &Path,
    config: &Path,
    options: &[&str],
    arguments: &[&str],
) -> Output {
    Command::new(interpreter)
        .current_dir(cwd)
        .env("BN_HOST_CONFIG", config)
        .env_remove("BN_LIBRARY_PATH")
        .arg("run")
        .arg("--module-path")
        .arg(bnstd_root().join("modules/bn"))
        .args(options)
        .arg(source)
        .args((!arguments.is_empty()).then_some("--"))
        .args(arguments)
        .output()
        .unwrap_or_else(|error| panic!("failed to execute bni: {error}"))
}

/// Runs a built executable from `cwd`, with the host configuration `config`
/// or none.
#[must_use]
pub fn run_executable(artifact: &Path, cwd: &Path, config: Option<&Path>) -> Output {
    run_executable_with(artifact, cwd, config, &[])
}

fn run_executable_with(
    artifact: &Path,
    cwd: &Path,
    config: Option<&Path>,
    arguments: &[&str],
) -> Output {
    let mut cmd = Command::new(artifact);
    cmd.current_dir(cwd).env_remove("BN_LIBRARY_PATH");
    if let Some(cfg) = config {
        cmd.env("BN_HOST_CONFIG", cfg);
    } else {
        cmd.env_remove("BN_HOST_CONFIG");
    }
    cmd.args(arguments)
        .output()
        .unwrap_or_else(|error| panic!("failed to execute {}: {error}", artifact.display()))
}

/// Installs the built libraries where a program under `--sandbox` may load
/// them: the archives in `<dir>/share/bn/lib`, for a `bnc` whose `BN_HOME` is
/// `dir`, and the shared objects in `<dir>/lib`, the native home of an
/// executable in `dir` and of the `bni` copied to `<dir>/bin`, which is
/// returned. `--sandbox` refuses what `--library-path` and `native_roots` name.
#[must_use]
pub fn install_native_home(dir: &Path, packages: &[&'static str]) -> PathBuf {
    let bin = dir.join("bin");
    let interpreter = bin.join(format!("bni{}", std::env::consts::EXE_SUFFIX));
    assert!(
        fs::create_dir_all(&bin).is_ok() && fs::copy(bni_bin(), &interpreter).is_ok(),
        "install {}",
        interpreter.display()
    );
    let archives = dir.join("share/bn/lib");
    let home = dir.join("lib");
    let objects = home.join(dyn_target_dir());
    for folder in [&archives, &objects] {
        assert!(
            fs::create_dir_all(folder).is_ok(),
            "create {}",
            folder.display()
        );
    }
    set_owner_only_mode(&home);
    set_owner_only_mode(&objects);
    for package in packages {
        let provider = Provider::new(package);
        let (archive, object) = provider.ensure_built();
        let installed = objects.join(provider.shared_lib_name());
        for (from, to) in [
            (archive, archives.join(provider.static_lib_name())),
            (object, installed.clone()),
        ] {
            assert!(fs::copy(&from, &to).is_ok(), "install {}", to.display());
        }
        set_owner_only_mode(&installed);
    }
    interpreter
}

/// Compiles `source` with `bnc` against the static archives in `static_dir`.
#[must_use]
pub fn compile_bnc_static(source: &Path, artifact: &Path, static_dir: &Path) -> Output {
    compile_bnc_static_with(source, artifact, static_dir, &[])
}

fn compile_bnc_static_with(
    source: &Path,
    artifact: &Path,
    static_dir: &Path,
    options: &[&str],
) -> Output {
    let mut command = Command::new(bnc_bin());
    if let Some(home) = artifact
        .parent()
        .filter(|_| options.contains(&SANDBOX_OPTION))
    {
        command.env("BN_HOME", home);
    }
    command
        .env("BN_RT_LIB", bn_rt_archive())
        .env_remove("BN_LIBRARY_PATH")
        .arg("--module-path")
        .arg(bnstd_root().join("modules/bn"))
        .arg("--library-path")
        .arg(static_dir)
        .args(options)
        .arg(source)
        .arg("-o")
        .arg(artifact)
        .output()
        .unwrap_or_else(|error| panic!("failed to execute static bnc: {error}"))
}

/// Compiles `source` with `bnc --dynamic-libraries`.
#[must_use]
pub fn compile_bnc_dynamic(source: &Path, artifact: &Path) -> Output {
    compile_bnc_dynamic_with(source, artifact, &[])
}

fn compile_bnc_dynamic_with(source: &Path, artifact: &Path, options: &[&str]) -> Output {
    Command::new(bnc_bin())
        .env("BN_RT_LIB", bn_rt_archive())
        .env_remove("BN_LIBRARY_PATH")
        .arg("--module-path")
        .arg(bnstd_root().join("modules/bn"))
        .arg("--dynamic-libraries")
        .args(options)
        .arg(source)
        .arg("-o")
        .arg(artifact)
        .output()
        .unwrap_or_else(|error| panic!("failed to execute dynamic bnc: {error}"))
}

/// The option whose programs load libraries only from the native home.
const SANDBOX_OPTION: &str = "--sandbox";

/// One bnstd library under test, named by its Cargo package (`bn_math`),
/// which is also its archive name.
#[derive(Clone, Copy, Debug)]
pub struct Provider {
    package: &'static str,
    /// Providers this one's module imports, staged beside it.
    companions: &'static [&'static str],
}

impl Provider {
    #[must_use]
    pub const fn new(package: &'static str) -> Self {
        Self {
            package,
            companions: &[],
        }
    }

    /// The same provider, staged with `companions`: the providers of the
    /// libraries its module imports (`BNSqlite` builds a `BNData`
    /// `DataFrame`), built and copied into the same root.
    #[must_use]
    pub const fn with_companions(self, companions: &'static [&'static str]) -> Self {
        Self {
            package: self.package,
            companions,
        }
    }

    /// The provider's shared object file name on this platform.
    #[must_use]
    pub fn shared_lib_name(self) -> String {
        if cfg!(target_os = "macos") {
            format!("lib{}.dylib", self.package)
        } else if cfg!(windows) {
            format!("{}.dll", self.package)
        } else {
            format!("lib{}.so", self.package)
        }
    }

    /// The provider's static archive file name on this platform.
    #[must_use]
    pub fn static_lib_name(self) -> String {
        if cfg!(windows) {
            format!("{}.lib", self.package)
        } else {
            format!("lib{}.a", self.package)
        }
    }

    /// Builds the provider, with every other library, and returns its static
    /// archive and shared object.
    #[must_use]
    pub fn ensure_built(self) -> (PathBuf, PathBuf) {
        let folder = built_libraries();
        let static_lib = folder.join(self.static_lib_name());
        let shared_lib = folder.join(self.shared_lib_name());
        for library in [&static_lib, &shared_lib] {
            assert!(library.is_file(), "library missing: {}", library.display());
        }
        (static_lib, shared_lib)
    }

    /// Copies the shared object into a private `providers/<os>-<arch>/` root
    /// under `dir` and writes the `bnconfig.toml` naming it; returns the
    /// configuration and the copied object.
    #[must_use]
    pub fn stage_dynamic_root(self, dir: &ScratchDir, shared_lib: &Path) -> (PathBuf, PathBuf) {
        let providers = dir.join("providers");
        let arch_dir = providers.join(dyn_target_dir());
        assert!(
            fs::create_dir_all(&arch_dir).is_ok(),
            "create dynamic provider dir"
        );
        set_owner_only_mode(&providers);
        set_owner_only_mode(&arch_dir);
        let dest = arch_dir.join(self.shared_lib_name());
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

    /// Runs `source_path` on `bni`, a static `bnc` build and a
    /// `bnc --dynamic-libraries` build, each from the same scratch
    /// directory, and returns the three outputs in that order.
    #[must_use]
    pub fn run_three_modes(self, label: &str, source_path: &Path) -> (Output, Output, Output) {
        let dir = ScratchDir::new(label);
        self.run_three_modes_in(&dir, label, source_path)
    }

    /// [`Self::run_three_modes`] from `dir`, so a program may read and write
    /// files the test placed there.
    #[must_use]
    pub fn run_three_modes_in(
        self,
        dir: &ScratchDir,
        label: &str,
        source_path: &Path,
    ) -> (Output, Output, Output) {
        self.run_three_modes_configured(dir, label, source_path, None, &[], &[])
    }

    /// Runs the example with the same program arguments in every execution mode.
    #[must_use]
    pub fn run_three_modes_with_arguments(
        self,
        dir: &ScratchDir,
        label: &str,
        source_path: &Path,
        arguments: &[&str],
    ) -> (Output, Output, Output) {
        self.run_three_modes_configured(dir, label, source_path, None, &[], arguments)
    }

    /// [`Self::run_three_modes_in`] under a host configuration that adds
    /// `extra` (TOML, such as `[host.filesystem]` settings) to the provider
    /// root's; the three modes, the static executable included, read it.
    #[must_use]
    pub fn run_three_modes_with_config(
        self,
        dir: &ScratchDir,
        label: &str,
        source_path: &Path,
        extra: &str,
    ) -> (Output, Output, Output) {
        self.run_three_modes_configured(dir, label, source_path, Some(extra), &[], &[])
    }

    /// [`Self::run_three_modes_in`] with `options` given to `bni run` and to
    /// both builds of `bnc`, such as `--sandbox --read-root <directory>`.
    #[must_use]
    pub fn run_three_modes_with_options(
        self,
        dir: &ScratchDir,
        label: &str,
        source_path: &Path,
        options: &[&str],
    ) -> (Output, Output, Output) {
        self.run_three_modes_configured(dir, label, source_path, None, options, &[])
    }

    fn run_three_modes_configured(
        self,
        dir: &ScratchDir,
        label: &str,
        source_path: &Path,
        extra: Option<&str>,
        options: &[&str],
        arguments: &[&str],
    ) -> (Output, Output, Output) {
        let (static_lib, shared_lib) = self.ensure_built();
        let (config, _dest) = self.stage_dynamic_root(dir, &shared_lib);
        for companion in self.companions {
            let companion = Self::new(companion);
            let (_, companion_lib) = companion.ensure_built();
            let dest = dir
                .join("providers")
                .join(dyn_target_dir())
                .join(companion.shared_lib_name());
            assert!(
                fs::copy(&companion_lib, &dest).is_ok(),
                "copy companion provider to {}",
                dest.display()
            );
            set_owner_only_mode(&dest);
        }
        let interpreter = if options.contains(&SANDBOX_OPTION) {
            let mut packages = self.companions.to_vec();
            packages.push(self.package);
            install_native_home(dir.path(), &packages)
        } else {
            bni_bin()
        };
        if let Some(extra) = extra {
            let staged = fs::read_to_string(&config).unwrap_or_default();
            assert!(
                fs::write(&config, format!("{staged}{extra}\n")).is_ok(),
                "write bnconfig.toml"
            );
        }
        let static_config = extra.map(|_| config.as_path());

        let bni_out = run_bni_with(
            &interpreter,
            source_path,
            dir.path(),
            &config,
            options,
            arguments,
        );

        let static_exe = dir.join(format!("static_app{}", std::env::consts::EXE_SUFFIX));
        let static_dir = static_lib.parent().unwrap_or_else(|| Path::new("."));
        let static_build = compile_bnc_static_with(source_path, &static_exe, static_dir, options);
        assert!(
            static_build.status.success(),
            "{label} static bnc failed: {}",
            String::from_utf8_lossy(&static_build.stderr)
        );
        let static_out = run_executable_with(&static_exe, dir.path(), static_config, arguments);

        let dyn_exe = dir.join(format!("dyn_app{}", std::env::consts::EXE_SUFFIX));
        let dyn_build = compile_bnc_dynamic_with(source_path, &dyn_exe, options);
        assert!(
            dyn_build.status.success(),
            "{label} dynamic bnc failed: {}",
            String::from_utf8_lossy(&dyn_build.stderr)
        );
        let dyn_out = run_executable_with(&dyn_exe, dir.path(), Some(&config), arguments);

        (bni_out, static_out, dyn_out)
    }

    /// The three modes print `expected_stdout` exactly, exit 0 and write
    /// nothing to stderr.
    pub fn assert_three_way_parity(self, label: &str, source_text: &str, expected_stdout: &str) {
        let dir = ScratchDir::new(label);
        let source = dir.join("main.bn");
        assert!(fs::write(&source, source_text).is_ok(), "write main.bn");
        let outputs = self.run_three_modes_in(&dir, label, &source);
        assert_outputs(label, outputs, expected_stdout);
    }

    /// The three modes stop, each naming `diagnostic` on stderr.
    pub fn assert_three_way_stop(self, label: &str, source_text: &str, diagnostic: &str) {
        let dir = ScratchDir::new(label);
        let source = dir.join("main.bn");
        assert!(fs::write(&source, source_text).is_ok(), "write main.bn");
        let (bni_out, static_out, dyn_out) = self.run_three_modes_in(&dir, label, &source);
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
}

/// Each of the three outputs succeeded with `expected_stdout` and an empty
/// stderr.
pub fn assert_outputs(label: &str, outputs: (Output, Output, Output), expected_stdout: &str) {
    let (bni_out, static_out, dyn_out) = outputs;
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

/// Symbol listing of `path`; prefers `llvm-nm`, which reads the bitcode
/// attributes of the Rust toolchain that Apple `nm` may reject.
#[must_use]
pub fn nm_output(path: &Path, dynamic_only: bool, is_archive: bool) -> String {
    let tool = if Command::new("llvm-nm").arg("--version").output().is_ok() {
        "llvm-nm"
    } else {
        "nm"
    };
    let mut cmd = Command::new(tool);
    if dynamic_only {
        cmd.arg("-g");
    }
    let output = cmd
        .arg(path)
        .output()
        .unwrap_or_else(|error| panic!("failed to invoke nm on {}: {error}", path.display()));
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

/// `llvm-readobj <option> path` on a COFF object (`--coff-imports`,
/// `--coff-exports`).
#[cfg(windows)]
#[must_use]
pub fn coff_output(path: &Path, option: &str) -> String {
    let output = Command::new("llvm-readobj")
        .arg(option)
        .arg(path)
        .output()
        .unwrap_or_else(|error| panic!("run llvm-readobj: {error}"));
    assert!(
        output.status.success(),
        "llvm-readobj failed for {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Every symbol `path` defines or imports, one per line, in the tool's
/// format.
#[must_use]
pub fn all_symbols(path: &Path, is_archive: bool) -> String {
    #[cfg(windows)]
    if !is_archive {
        return format!(
            "{}\n{}",
            coff_output(path, "--coff-imports"),
            coff_output(path, "--coff-exports")
        );
    }
    nm_output(path, false, is_archive)
}

/// The global symbols `path` defines (not the ones it imports), without a
/// platform `_` prefix.
#[must_use]
pub fn defined_exports(path: &Path, is_archive: bool) -> Vec<String> {
    #[cfg(windows)]
    if !is_archive {
        return coff_output(path, "--coff-exports")
            .lines()
            .filter_map(|line| line.trim().strip_prefix("Name: "))
            .map(|name| name.trim().to_owned())
            .collect();
    }
    nm_output(path, true, is_archive)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace().rev();
            let symbol = fields.next()?;
            let kind = fields.next()?;
            (kind != "U").then(|| symbol.strip_prefix('_').unwrap_or(symbol).to_owned())
        })
        .collect()
}

/// `path` (a provider archive or shared object) neither defines nor imports a
/// symbol the core runtime or the host owns: a provider reaches the host only
/// through the table it is given.
pub fn assert_no_host_owned_symbols(label: &str, path: &Path, is_archive: bool) {
    for line in all_symbols(path, is_archive).lines() {
        assert!(
            !line.contains("bn_rt_")
                && !line.contains("bn_report_set")
                && !line.contains("bn_abi_verify_layout"),
            "{label} must not define or import core runtime/host-owned ABI symbols: {line}"
        );
    }
}

/// `bni check` and `bnc` of `source` both refuse it with `diagnostic` before
/// it runs, and `bnc` writes no artifact.
pub fn assert_refused_before_running(label: &str, source: &str, diagnostic: &str) {
    let dir = ScratchDir::new(label);
    let file = dir.join("main.bn");
    assert!(fs::write(&file, source).is_ok(), "write main.bn");
    let modules = bnstd_root().join("modules/bn");
    let checked = Command::new(bni_bin())
        .arg("check")
        .arg("--module-path")
        .arg(&modules)
        .arg(&file)
        .output()
        .unwrap_or_else(|error| panic!("bni check: {error}"));
    let artifact = dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let built = Command::new(bnc_bin())
        .arg("--module-path")
        .arg(&modules)
        .arg(&file)
        .arg("-o")
        .arg(&artifact)
        .output()
        .unwrap_or_else(|error| panic!("bnc: {error}"));
    for (tool, output) in [("bni check", &checked), ("bnc", &built)] {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{label} {tool}: {stderr}");
        assert!(stderr.contains(diagnostic), "{label} {tool}: {stderr}");
    }
    assert!(!artifact.exists(), "{label}: bnc wrote no artifact");
}
