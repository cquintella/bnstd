//! Verify the complete installed BNWeb package on both toolchain backends.

#[path = "web_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::{fs, path::Path, process::Command};

#[test]
fn bnweb_is_owned_and_runs_from_the_external_distribution() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    for path in [
        "libraries/bn_web",
        "modules/bn/BNWeb.bn",
        "modules/bn/BNWeb.binding",
    ] {
        assert!(!core.join(path).exists(), "core still owns {path}");
        assert!(library.join(path).exists(), "library is missing {path}");
    }
    // The library owns its contract; the core language definition does not
    // carry it.
    assert!(
        library.join("language/0.7/bnweb.md").exists(),
        "the library must own its contract"
    );
    assert!(
        !core.join("language/0.7/bnweb.md").exists(),
        "the core still carries the library contract"
    );
    let scratch = support::TestDir::new("web-extraction").expect("fresh scratch directory");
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
    let source = library.join("tests/fixtures/bnweb-values.bn");
    let interpreted = Command::new(env!("CARGO_BIN_EXE_bni-stdlib"))
        .current_dir(scratch.path())
        .env("BN_HOME", &home)
        .arg("run")
        .arg(&source)
        .output()
        .expect("run interpreted BNWeb fixture");
    assert!(
        interpreted.status.success(),
        "{}",
        String::from_utf8_lossy(&interpreted.stderr)
    );
    assert_eq!(interpreted.stdout, b"201 BasicNext FALSE\n");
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
        .env_remove("BN_WEB_LIB")
        .arg(&source)
        .arg("-o")
        .arg(&artifact)
        .output()
        .expect("compile BNWeb fixture");
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let native = Command::new(artifact)
        .current_dir(scratch.path())
        .output()
        .expect("run native BNWeb fixture");
    assert!(
        native.status.success(),
        "{}",
        String::from_utf8_lossy(&native.stderr)
    );
    assert_eq!(native.stdout, interpreted.stdout);
}

#[test]
fn external_web_uses_the_source_directory_for_https_trust_roots() {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = library
        .parent()
        .expect("workspace parent")
        .join("basicnext");
    let scratch = support::TestDir::new("web-roots").expect("fresh scratch directory");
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
    let source = scratch.join("https_private_ca.bn");
    let example_src = if library.join("examples/bnweb/https_private_ca.bn").exists() {
        library.join("examples/bnweb/https_private_ca.bn")
    } else {
        core.join("examples/bnweb/https_private_ca.bn")
    };
    fs::copy(example_src, &source).expect("copy actual example");
    fs::write(scratch.join("bn-cacert.pem"), "not a certificate\n").expect("write invalid CA");
    let output = Command::new(env!("CARGO_BIN_EXE_bni-stdlib"))
        .current_dir(library)
        .env("BN_HOME", &home)
        .env_remove("BN_CA_FILE")
        .env_remove("SSL_CERT_FILE")
        .env_remove("SSL_CERT_DIR")
        .arg("run")
        .arg(&source)
        .arg("--")
        .arg("https://127.0.0.1:1/")
        .output()
        .expect("execute actual HTTPS client");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !output.status.success(),
        "invalid source-local CA must fail"
    );
    assert!(stdout.contains("TLS trust roots unavailable:"), "{stdout}");
    assert!(stdout.contains("bn-cacert.pem"), "{stdout}");
    assert!(stdout.contains("holds no valid certificate"), "{stdout}");
}
