use std::path::Path;
use std::process::Command;

fn is_library_dependency(line: &str) -> bool {
    line.replace('\\', "/").contains("/libraries/")
}

#[test]
fn library_paths_are_detected_with_unix_and_windows_separators() {
    assert!(is_library_dependency("pkg (/workspace/libraries/example)"));
    assert!(is_library_dependency(
        r"pkg (C:\workspace\libraries\example)"
    ));
    assert!(!is_library_dependency("pkg (/workspace/crates/example)"));
}

#[test]
fn a_core_interpreter_has_no_library_dependency() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = root.parent().expect("workspace parent").join("basicnext");
    let output = Command::new(env!("CARGO"))
        .current_dir(&core)
        .args([
            "tree",
            "--locked",
            "--offline",
            "-p",
            "bni",
            "--no-default-features",
            "--prefix",
            "none",
        ])
        .output()
        .expect("inspect the actual Cargo dependency graph");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let graph = String::from_utf8(output.stdout).expect("Cargo emits UTF-8");
    for line in graph.lines() {
        assert!(
            !is_library_dependency(line),
            "core depends on a library: {line}"
        );
    }
}
