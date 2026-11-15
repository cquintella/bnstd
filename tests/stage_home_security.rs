//! Reject path traversal in native archive names during distribution staging.

use std::{fs, path::Path, process::Command};

#[test]
fn a_descriptor_cannot_escape_the_library_archive_directory() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let scratch = std::env::temp_dir().join(format!("bn-stage-hostile-{}", std::process::id()));
    fs::create_dir(&scratch).expect("fresh test directory");
    let candidate = scratch.join("library");
    fs::create_dir_all(candidate.join("scripts")).expect("scripts");
    fs::create_dir_all(candidate.join("modules/bn")).expect("modules");
    fs::copy(
        library.join("scripts/stage-home.sh"),
        candidate.join("scripts/stage-home.sh"),
    )
    .expect("copy real staging script");
    fs::write(
        candidate.join("modules/bn/Hostile.bn"),
        "EXPORT CONST X AS INTEGER = 1\n",
    )
    .expect("module");
    fs::write(
        candidate.join("modules/bn/Hostile.binding"),
        "binding\t1\narchive\t../../outside\n",
    )
    .expect("hostile descriptor");
    let sentinel = scratch.join("outside");
    fs::write(&sentinel, "unchanged").expect("sentinel");
    let output = Command::new("bash")
        .current_dir(&candidate)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .arg("scripts/stage-home.sh")
        .arg(&core)
        .arg(scratch.join("home"))
        .output()
        .expect("run staging");
    assert!(
        !output.status.success(),
        "a path-bearing archive name must be refused"
    );
    assert_eq!(fs::read_to_string(sentinel).expect("sentinel"), "unchanged");
    fs::remove_dir_all(scratch).expect("remove scratch directory");
}
