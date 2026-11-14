//! The language executables do not depend on the extracted Web crates.

use std::path::Path;
use std::process::Command;

#[test]
fn core_executables_have_no_web_crate_even_with_all_features() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = root.parent().expect("workspace parent").join("basicnext");
    for executable in ["bni", "bnr"] {
        let output = Command::new(env!("CARGO"))
            .current_dir(&core)
            .args([
                "tree",
                "--locked",
                "--offline",
                "--all-features",
                "--prefix",
                "none",
                "-p",
                executable,
            ])
            .output()
            .expect("inspect core dependency graph");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let graph = String::from_utf8(output.stdout).expect("Cargo output is UTF-8");
        for line in graph.lines() {
            assert!(
                !line.starts_with("bn_web v") && !line.starts_with("bn_lib_web v"),
                "{executable} still depends on the extracted library: {line}"
            );
        }
    }
}
