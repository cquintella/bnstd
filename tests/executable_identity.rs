//! The externally composed interpreter reports the core toolchain version.

use std::{path::Path, process::Command};

#[test]
fn the_external_interpreter_reports_the_core_version() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let interpreter = std::env::var_os("BN_INTERPRETER")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            core.join("target/debug")
                .join(format!("bni{}", std::env::consts::EXE_SUFFIX))
        });
    let original = Command::new(interpreter)
        .arg("--version")
        .output()
        .expect("core version");
    let assembled = Command::new(env!("CARGO_BIN_EXE_bni-stdlib"))
        .arg("--version")
        .output()
        .expect("distribution version");
    assert!(original.status.success() && assembled.status.success());
    assert_eq!(assembled.stdout, original.stdout);
}
