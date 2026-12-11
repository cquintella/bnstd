#[path = "web_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn a_source_only_library_runs_from_the_installed_home_on_both_backends() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = root.parent().expect("workspace parent").join("basicnext");
    assert!(
        !core.join("modules/bn/BNString.bn").exists(),
        "the core distribution still owns BNString"
    );
    assert!(
        root.join("modules/bn/BNString.binding").exists(),
        "BNString now ships a native binding 2 descriptor"
    );
    assert!(
        !root.join("modules/bn/BNGraphics.binding").exists(),
        "a source-only library needs no native descriptor"
    );
    let scratch = support::TestDir::new("source-library").expect("scratch directory");
    let home = scratch.join("home");
    let staged = Command::new("bash")
        .current_dir(root)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .arg("scripts/stage-home.sh")
        .arg(&core)
        .arg(&home)
        .output()
        .expect("stage the installed layout");
    assert!(
        staged.status.success(),
        "{}",
        String::from_utf8_lossy(&staged.stderr)
    );
    let source = scratch.join("main.bn");
    fs::write(&source, "IMPORT BNString AS S\nFUNCTION Start() AS VOID\n    LET text AS S.String = NEW S.String(\"ação\")\n    PRINT text.ToUpper().ToString()\nEND FUNCTION\n").expect("real source fixture");
    let interpreted = Command::new(env!("CARGO_BIN_EXE_bni-stdlib"))
        .current_dir(scratch.path())
        .env("BN_HOME", &home)
        .arg("run")
        .arg(&source)
        .output()
        .expect("interpret installed source library");
    assert!(
        interpreted.status.success(),
        "{}",
        String::from_utf8_lossy(&interpreted.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&interpreted.stdout), "AÇÃO\n");
    let compiler = std::env::var_os("BN_COMPILER")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            core.join("target/debug")
                .join(format!("bnc{}", std::env::consts::EXE_SUFFIX))
        });
    let artifact = scratch.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    let compiled = Command::new(compiler)
        .current_dir(scratch.path())
        .env("BN_HOME", &home)
        .env(
            "BN_RT_LIB",
            core.join("target/debug").join(if cfg!(windows) {
                "bn_rt.lib"
            } else {
                "libbn_rt.a"
            }),
        )
        .arg(&source)
        .arg("-o")
        .arg(&artifact)
        .output()
        .expect("compile installed source library");
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let native = Command::new(&artifact)
        .current_dir(scratch.path())
        .output()
        .expect("run native artifact");
    assert!(native.status.success());
    assert_eq!(native.stdout, interpreted.stdout);
}
