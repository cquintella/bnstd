use std::path::Path;
use std::process::Command;

#[test]
fn the_external_distribution_serves_the_existing_log_fixture() {
    let core = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let output = Command::new(env!("CARGO_BIN_EXE_bni-stdlib"))
        .current_dir(&core)
        .env("BN_HOME", &core)
        .args(["run", "tests/host/log_api.bn"])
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
}
