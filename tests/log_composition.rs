use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn the_external_distribution_serves_the_existing_log_fixture() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let scratch = std::env::temp_dir().join(format!("bn-log-composition-{}", std::process::id()));
    fs::create_dir_all(&scratch).expect("fresh scratch directory");
    let home = scratch.join("home");
    let staged = Command::new("bash")
        .current_dir(library)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .arg("scripts/stage-home.sh")
        .arg(&core)
        .arg(&home)
        .output()
        .expect("stage distribution");
    assert!(
        staged.status.success(),
        "{}",
        String::from_utf8_lossy(&staged.stderr)
    );
    let output = Command::new(env!("CARGO_BIN_EXE_bni-stdlib"))
        .current_dir(&core)
        .env("BN_HOME", &home)
        .arg("run")
        .arg(library.join("tests/host/log_api.bn"))
        .output()
        .expect("run the existing log fixture");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).expect("fixture output");
    assert!(
        text.contains("signed in"),
        "the native logger must reach captured output: {text}"
    );
    assert!(
        text.contains("written now"),
        "the level change must reach the same native logger: {text}"
    );
    assert!(
        !text.contains("not written"),
        "filtered messages must remain filtered: {text}"
    );
    fs::remove_dir_all(scratch).expect("remove scratch directory");
}
