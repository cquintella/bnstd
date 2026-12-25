//! A missing native archive is rejected before staging mutates a new home.

use std::{fs, path::Path, process::Command};

#[path = "web_support/mod.rs"]
#[allow(dead_code)]
mod support;

#[test]
fn an_empty_destination_is_rejected_before_archive_lookup() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new(support::bash_program())
        .current_dir(library)
        .env("CARGO_TARGET_DIR", library.join("modules"))
        .arg("scripts/stage-home.sh")
        .arg(library.join("../basicnext"))
        .arg("")
        .output()
        .expect("run staging");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .starts_with("Invalid standard library staging destination:"),
        "staging should reject the empty destination before checking archives"
    );
}

#[test]
fn private_tmpdir_has_zero_new_files_after_green_build_and_run() {
    let private_tmp = support::TestDir::new("private-tmp").expect("create private tmp");
    let work = support::TestDir::new("private-tmp-work").expect("create work dir");
    let source = work.join("hello.bn");
    fs::write(
        &source,
        "FUNCTION Start() AS VOID\nPRINT \"ok\"\nEND FUNCTION\n",
    )
    .expect("write");
    let artifact = work.join(format!("hello{}", std::env::consts::EXE_SUFFIX));

    let built = support::run(
        support::bnc()
            .current_dir(work.path())
            .env("TMPDIR", private_tmp.path())
            .args([source.as_os_str(), "-o".as_ref(), artifact.as_os_str()]),
        None,
        std::time::Duration::from_secs(30),
    )
    .expect("run bnc");
    assert!(built.status.success(), "bnc failed");

    let ran_bnc = support::run(
        Command::new(&artifact)
            .current_dir(work.path())
            .env("TMPDIR", private_tmp.path()),
        None,
        std::time::Duration::from_secs(30),
    )
    .expect("run bnc artifact");
    assert!(ran_bnc.status.success());

    let ran_bni = support::run(
        support::bni()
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
fn a_missing_archive_does_not_create_a_partial_home() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let scratch = support::TestDir::new("stage-missing").expect("fresh test directory");
    let candidate = scratch.join("library");
    fs::create_dir_all(candidate.join("scripts")).expect("scripts");
    fs::create_dir_all(candidate.join("modules/bn")).expect("modules");
    fs::copy(
        library.join("scripts/stage-home.sh"),
        candidate.join("scripts/stage-home.sh"),
    )
    .expect("copy staging script");
    fs::write(
        candidate.join("modules/bn/Missing.bn"),
        "EXPORT CONST X AS INTEGER = 1\n",
    )
    .expect("module");
    fs::write(
        candidate.join("modules/bn/Missing.binding"),
        "binding\t1\narchive\tmissing_archive\n",
    )
    .expect("descriptor");
    let home = scratch.join("home");
    let output = Command::new("bash")
        .current_dir(&candidate)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env_remove("CARGO_TARGET_DIR")
        .arg("scripts/stage-home.sh")
        .arg(&core)
        .arg(&home)
        .output()
        .expect("run staging");
    assert!(!output.status.success(), "missing archive must be refused");
    assert!(
        !home.exists(),
        "failed staging must not create a partial home"
    );
}
