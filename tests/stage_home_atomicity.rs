//! A missing native archive is rejected before staging mutates a new home.

use std::{fs, path::Path, process::Command};

#[test]
fn a_missing_archive_does_not_create_a_partial_home() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let scratch = std::env::temp_dir().join(format!("bn-stage-missing-{}", std::process::id()));
    fs::create_dir(&scratch).expect("fresh test directory");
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
    fs::remove_dir_all(scratch).expect("remove scratch directory");
}
