//! Reject path traversal in native archive names during distribution staging.

#[path = "web_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::{fs, path::Path, process::Command};

#[test]
fn a_descriptor_cannot_escape_the_library_archive_directory() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let scratch = support::TestDir::new("stage-hostile").expect("fresh test directory");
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
}

/// `canonicalize` names a Windows folder `\\?\C:\home`. It is that folder, or
/// refused where there is none, never a new one inside the current folder.
#[test]
fn a_canonical_windows_path_is_no_folder_of_the_current_one() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let scratch = support::TestDir::new("stage-canonical").expect("fresh test directory");
    let current = scratch.join("current");
    fs::create_dir_all(&current).expect("current folder");
    let home = scratch.join("home");
    let is_windows = cfg!(windows);
    let refused = if is_windows {
        // It reaches the script without its backslashes.
        let canonical = scratch.path().canonicalize().expect("canonical folder");
        vec![canonical.join("home").to_str().expect("UTF-8").to_owned()]
    } else {
        vec![r"\\?\C:\home".to_owned(), r"\\server\home".to_owned()]
    };
    let accepted = home.to_str().expect("a UTF-8 path").to_owned();
    let refused = refused.into_iter().map(|destination| (destination, false));
    for (destination, is_accepted) in refused.chain([(accepted, true)]) {
        let output = Command::new("bash")
            .current_dir(&current)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .arg(library.join("scripts/stage-home.sh"))
            .arg(&core)
            .arg(&destination)
            .output()
            .expect("run staging");
        assert_eq!(output.status.success(), is_accepted, "{destination}");
        let created = fs::read_dir(&current).expect("current folder").count();
        assert_eq!(created, 0, "{destination}: nothing in the current folder");
    }
    assert!(home.join("share/bn/modules/bn").is_dir());
}
