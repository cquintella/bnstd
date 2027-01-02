// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The release package works as the installers leave it: unpacked over the
//! prefix of an installed core, with no setting but the prefix itself.
//!
//! `BNSTD_PACKAGE` names the package to try, as the workflow that builds it
//! does; without it, the test packages the libraries of this build.

#![allow(clippy::expect_used, clippy::panic, reason = "integration tests")]

use bn_provider_test::{ScratchDir, bn_rt_archive, bnc_bin, bni_bin, bnstd_root, dyn_target_dir};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCRIPT: &str = "scripts/package-release.sh";
const PACKAGE: &str = "BNSTD_PACKAGE";
const MODULES: &str = "share/bn/modules/bn";
const RELEASE: &str = "share/bn/bnstd.release";
const EXE: &str = std::env::consts::EXE_SUFFIX;

/// A library, what a program that imports it as `L` runs, and what it prints.
/// Each program calls the library's provider, when it has one.
const PROGRAMS: [(&str, &str, &str); 13] = [
    (
        "BNCompress",
        "LET v AS L.Bytes = NEW L.Bytes()\nPRINT v.Length()",
        "0",
    ),
    (
        "BNCrypto",
        "LET v AS L.Hasher OR Error = L.Hasher.New(L.Alg.SHA256)\nPRINT v IS Error",
        "FALSE",
    ),
    (
        "BNData",
        "LET v AS L.DataFrame = NEW L.DataFrame()\nPRINT v.RowCount()",
        "0",
    ),
    (
        "BNDispatch",
        "LET v AS L.Mutex OR Error = L.Mutex.New()\nPRINT v IS Error",
        "FALSE",
    ),
    (
        "BNFfi",
        "LET v AS L.Int8 = NEW L.Int8(5)\nPRINT v.Value()",
        "5",
    ),
    ("BNGraphics", "PRINT L.Color.RED", "16711680"),
    (
        "BNJson",
        "LET v AS L.Json OR Error = L.Json.Parse(\"[1]\")\nPRINT v IS Error",
        "FALSE",
    ),
    ("BNLog", "PRINT L.Level.DEBUG", "7"),
    ("BNMath", "PRINT L.MAX(1.5, 2.5)", "2.5"),
    ("BNPallet", "PRINT L.RED", "16711680"),
    (
        "BNSqlite",
        "LET v AS L.Connection OR Error = L.Open(\":memory:\")\nPRINT v IS Error",
        "FALSE",
    ),
    ("BNString", "PRINT L.ToUpper(\"abc\")", "ABC"),
    (
        "BNWeb",
        "LET v AS L.Server = NEW L.Server()\nPRINT v.IsReady()",
        "FALSE",
    ),
];

fn succeeded(what: &str, output: &Output) -> String {
    assert!(
        output.status.success(),
        "{what}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone())
        .expect("UTF-8 output")
        .replace("\r\n", "\n")
}

fn bash(arguments: &[&str]) -> Command {
    let mut command = Command::new("bash");
    command
        // An explicit PATH makes Windows search it before System32, whose
        // `bash.exe` is the WSL launcher, not Git Bash.
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .current_dir(bnstd_root())
        .args(arguments);
    command
}

/// The path as the tools of Git Bash read it on Windows.
fn shell_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    text.strip_prefix("//?/").unwrap_or(&text).to_owned()
}

/// The package to try.
fn package(scratch: &ScratchDir) -> PathBuf {
    if let Some(package) = std::env::var_os(PACKAGE) {
        return bnstd_root().join(package);
    }
    let output = scratch.join("dist");
    let arguments = [SCRIPT, "--debug", "--no-build", &shell_path(&output)];
    let built = bash(&arguments).output().expect("run the packaging script");
    succeeded("package", &built);
    output.join(format!("bnstd-{}.tar.gz", dyn_target_dir()))
}

/// An installed core with the package unpacked over its prefix.
fn installed(scratch: &ScratchDir) -> PathBuf {
    let prefix = scratch.join("prefix");
    let programs = prefix.join("bin");
    let libraries = prefix.join("lib");
    fs::create_dir_all(&programs).expect("bin");
    fs::create_dir_all(&libraries).expect("lib");
    fs::copy(bni_bin(), programs.join(format!("bni{EXE}"))).expect("copy bni");
    fs::copy(bnc_bin(), programs.join(format!("bnc{EXE}"))).expect("copy bnc");
    let runtime = bn_rt_archive();
    let name = runtime.file_name().expect("the runtime's name");
    fs::copy(&runtime, libraries.join(name)).expect("copy the runtime");
    let (archive, root) = (shell_path(&package(scratch)), shell_path(&prefix));
    let unpack = "cd \"$2\" && tar -xzf - < \"$1\"";
    let mut unpacked = bash(&["-c", unpack, "unpack", &archive, &root]);
    succeeded("unpack", &unpacked.output().expect("run tar"));
    prefix
}

/// The files below `directory`, relative to `root`.
fn files(root: &Path, directory: &Path, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(directory).expect("read a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files(root, &path, found);
        } else {
            let path = path.strip_prefix(root).expect("a path of the prefix");
            found.insert(path.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// What `source` prints with the installed `bni`, and as a program that the
/// installed `bnc` builds with the libraries linked in and loaded.
fn outputs(prefix: &Path, directory: &Path, source: &str) -> [(&'static str, String); 3] {
    fs::create_dir_all(directory).expect("a directory for the program");
    let main = directory.join("main.bn");
    fs::write(&main, source).expect("write the program");
    let tool = |name: &str| {
        let mut command = Command::new(prefix.join("bin").join(format!("{name}{EXE}")));
        command.current_dir(directory);
        clean(&mut command);
        command
    };
    let interpreted = tool("bni").arg("run").arg(&main).output().expect("bni");
    // A program finds the shared objects beside itself.
    let beside = directory.join("lib").join(dyn_target_dir());
    fs::create_dir_all(&beside).expect("the program's libraries");
    for entry in fs::read_dir(prefix.join("lib").join(dyn_target_dir())).expect("providers") {
        let from = entry.expect("a provider").path();
        let name = from.file_name().expect("a name");
        fs::copy(&from, beside.join(name)).expect("copy a provider");
    }
    let native = |name: &str, options: &[&str]| {
        let program = directory.join(format!("{name}{EXE}"));
        let mut build = tool("bnc");
        build.args(options).arg(&main).arg("-o").arg(&program);
        succeeded(name, &build.output().expect("bnc"));
        let mut run = Command::new(&program);
        run.current_dir(directory);
        clean(&mut run);
        succeeded(name, &run.output().expect("run the program"))
    };
    [
        ("bni", succeeded("bni", &interpreted)),
        ("static", native("static", &[])),
        ("dynamic", native("dynamic", &["--dynamic-libraries"])),
    ]
}

/// Removes every setting that would point outside the prefix.
fn clean(command: &mut Command) {
    for name in ["BN_HOME", "BN_HOST_CONFIG", "BN_LIBRARY_PATH", "BN_RT_LIB"] {
        command.env_remove(name);
    }
}

fn program(imports: &str, body: &str) -> String {
    format!("{imports}\nFUNCTION Start() AS VOID\n{body}\nEND FUNCTION\n")
}

#[test]
fn a_program_of_each_library_runs_from_the_unpacked_package() {
    let scratch = ScratchDir::new("release-package");
    let prefix = installed(&scratch);
    let shipped = fs::read_dir(prefix.join(MODULES)).expect("the modules");
    let shipped: BTreeSet<String> = shipped
        .filter_map(|entry| {
            entry
                .expect("a module")
                .path()
                .file_name()?
                .to_str()?
                .strip_suffix(".bn")
                .map(str::to_owned)
        })
        .collect();
    let tried: BTreeSet<String> = PROGRAMS
        .iter()
        .map(|(name, ..)| (*name).to_owned())
        .collect();
    assert_eq!(shipped, tried, "each library of the package has a program");
    for (library, body, expected) in PROGRAMS {
        let source = program(&format!("IMPORT {library} AS L"), body);
        for (mode, printed) in outputs(&prefix, &scratch.join(library), &source) {
            assert_eq!(printed.trim_end(), expected, "{library} {mode}");
        }
    }
}

#[test]
fn one_program_uses_every_provider_of_the_package() {
    let scratch = ScratchDir::new("release-package-all");
    let prefix = installed(&scratch);
    let (mut imports, mut body, mut lines) = (String::new(), String::new(), String::new());
    for (at, (library, text, expected)) in PROGRAMS.iter().enumerate() {
        imports.push_str(&format!("IMPORT {library} AS L{at}\n"));
        let text = text.replace("L.", &format!("L{at}."));
        let text = text.replace("LET v ", &format!("LET v{at} "));
        body.push_str(&text.replace("PRINT v", &format!("PRINT v{at}")));
        body.push('\n');
        lines.push_str(&format!("{expected}\n"));
    }
    let source = program(&imports, &body);
    for (mode, printed) in outputs(&prefix, &scratch.join("all"), &source) {
        assert_eq!(printed, lines, "{mode}");
    }
}

#[test]
fn the_release_record_names_every_file_and_what_the_package_needs() {
    let scratch = ScratchDir::new("release-package-record");
    let target = scratch.join("only");
    fs::create_dir_all(&target).expect("a directory");
    let (archive, root) = (shell_path(&package(&scratch)), shell_path(&target));
    let mut unpack = bash(&[
        "-c",
        "cd \"$2\" && tar -xzf - < \"$1\"",
        "unpack",
        &archive,
        &root,
    ]);
    succeeded("unpack", &unpack.output().expect("run tar"));
    let mut found = BTreeSet::new();
    files(&target, &target, &mut found);
    assert!(found.remove(RELEASE), "no {RELEASE}");
    let record = fs::read_to_string(target.join(RELEASE)).expect("the record");
    let field = |name: &str| -> BTreeSet<String> {
        let fields = record.lines().filter_map(|line| line.split_once('\t'));
        fields
            .filter(|(key, _)| *key == name)
            .map(|(_, value)| value.to_owned())
            .collect()
    };
    assert_eq!(field("file"), found);
    for (name, owner) in [
        ("sqlite-vector", "SQLite Cloud, Inc."),
        ("fp16", "Facebook Inc."),
    ] {
        let license = target.join(format!("share/bn/licenses/{name}.txt"));
        let text = fs::read_to_string(license).expect("the license of kept code");
        assert!(text.contains(owner), "{name}");
    }
    assert_eq!(
        field("version"),
        BTreeSet::from([env!("CARGO_PKG_VERSION").to_owned()])
    );
    let core = field("core");
    assert_eq!(core.len(), 1, "{core:?}");
    assert!(
        core.iter().all(|version| version.split('.').count() == 3),
        "{core:?}"
    );
}

#[test]
fn the_checksums_name_every_package() {
    let scratch = ScratchDir::new("release-package-sums");
    let directory = scratch.path();
    // The SHA-256 of "abc" (FIPS 180-4).
    let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    fs::write(directory.join("bnstd-one.tar.gz"), "abc").expect("write a package");
    fs::write(directory.join("bnstd-two.tar.gz"), "abc").expect("write a package");
    fs::write(directory.join("notes.txt"), "not a package").expect("write a note");
    let sums = bash(&[SCRIPT, "--sums", &shell_path(directory)]).output();
    succeeded("sums", &sums.expect("run the script"));
    let sums = fs::read_to_string(directory.join("SHA256SUMS")).expect("the sums");
    let lines = format!("{expected}  bnstd-one.tar.gz\n{expected}  bnstd-two.tar.gz\n");
    assert_eq!(sums, lines);
}

/// The license texts in the package name every package of a registry that
/// `Cargo.lock` has: their code is inside the providers.
#[test]
fn the_package_carries_the_licenses_of_every_locked_crate() {
    let scratch = ScratchDir::new("release-package-licenses");
    let prefix = installed(&scratch);
    let texts = fs::read_to_string(prefix.join("share/bn/licenses/bnstd-rust-crates.txt"))
        .expect("the license texts");
    let lock = fs::read_to_string(bnstd_root().join("Cargo.lock")).expect("read Cargo.lock");
    let value = |block: &str, field: &str| {
        let line = block.lines().find(|line| line.starts_with(field));
        line.and_then(|line| line.split('"').nth(1))
            .expect("a field of the lock")
            .to_owned()
    };
    let mut count = 0;
    for block in lock.split("[[package]]") {
        if !block.contains("\nsource = \"registry+") {
            continue;
        }
        let name = format!(
            "* {} {}",
            value(block, "name = "),
            value(block, "version = ")
        );
        assert!(texts.lines().any(|line| line == name), "no license: {name}");
        count += 1;
    }
    assert!(count > 100, "the scan of Cargo.lock found too few");
    let library = fs::read_to_string(prefix.join("share/bn/licenses/bnstd-rust-library.txt"))
        .expect("the license texts of the standard library of Rust");
    for text in [
        "The Rust Project Developers",
        "Apache License",
        "hashbrown-",
    ] {
        assert!(library.contains(text), "no {text:?} in the library");
    }
}

/// A package without a license text stops the packaging, and nothing is written.
#[test]
fn a_crate_without_licenses_text_is_refused() {
    let scratch = ScratchDir::new("release-package-unlicensed");
    let empty = scratch.join("kept");
    fs::create_dir_all(&empty).expect("a folder");
    let output = scratch.join("out.txt");
    let script = "../basicnext/scripts/third-party-licenses.sh";
    let run = bash(&[
        script,
        "--kept",
        &shell_path(&empty),
        "Cargo.lock",
        &shell_path(&output),
    ])
    .output()
    .expect("run the script");
    let said = String::from_utf8_lossy(&run.stderr).into_owned();
    assert_eq!(run.status.code(), Some(1), "{said}");
    assert!(said.contains("libffi 5.2.0 has no license text"), "{said}");
    assert!(!output.exists());
}

/// A package that no registry serves stops the packaging: its text is unknown.
#[test]
fn a_crate_of_another_source_stops_the_licenses() {
    let scratch = ScratchDir::new("release-package-git-source");
    let lock = scratch.join("Cargo.lock");
    let text = "[[package]]\nname = \"planted\"\nversion = \"1.0.0\"\n\
                source = \"git+https://example.invalid/planted#0\"\n";
    let known = fs::read_to_string(bnstd_root().join("Cargo.lock")).expect("read Cargo.lock");
    fs::write(&lock, format!("{known}\n{text}")).expect("a lock");
    let output = scratch.join("out.txt");
    let script = "../basicnext/scripts/third-party-licenses.sh";
    let run = bash(&[script, &shell_path(&lock), &shell_path(&output)])
        .output()
        .expect("run the script");
    let said = String::from_utf8_lossy(&run.stderr).into_owned();
    assert_eq!(run.status.code(), Some(1), "{said}");
    assert!(
        said.contains("git+https://example.invalid/planted"),
        "{said}"
    );
    assert!(!output.exists());
}
