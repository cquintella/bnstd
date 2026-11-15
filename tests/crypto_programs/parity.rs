// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{TestDir, bnc, bni, compile_native, run, workspace_root};
use std::fs;
use std::process::Command;
use std::time::Duration;

const PROCESS_TIMEOUT: Duration = Duration::from_secs(30);

fn execute(command: &mut Command, input: Option<&[u8]>) -> super::support::ProcessOutput {
    run(command, input, PROCESS_TIMEOUT).expect("run child process")
}

fn native_matches_interpreter(relative_path: &str) {
    let path = workspace_root().join(relative_path);
    let output_path = std::env::temp_dir().join(format!(
        "basicnext-parity-{}-{}",
        std::process::id(),
        relative_path.replace(['/', '.'], "_")
    ));
    let _ = fs::remove_file(&output_path);
    let built = bnc()
        .args([path.as_os_str(), "-o".as_ref(), output_path.as_os_str()])
        .output()
        .expect("run bnc");
    assert_eq!(
        built.status.code(),
        Some(0),
        "build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let compiled = Command::new(&output_path)
        .output()
        .expect("run compiled artifact");
    let interpreted = bni()
        .args(["run".as_ref(), path.as_os_str()])
        .output()
        .expect("run interpreter");
    let _ = fs::remove_file(&output_path);
    assert_eq!(
        compiled.status.code(),
        interpreted.status.code(),
        "status code"
    );
    assert_eq!(compiled.stdout, interpreted.stdout, "stdout");
}

/// `BNCrypto` failures carry the shared `bn_rt::crypto_error` report (Code,
/// Operation, Message, Cause) on both backends (bncrypto.md "Errors").
#[test]
fn crypto_errors_match_across_backends() {
    let path = "tests/host/crypto_errors.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run", full_path.to_str().expect("path")])
        .output()
        .expect("run fixture");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "TRUE BNCrypto.FromHex cannot decode \"abc\" as hexadecimal\n\
         TRUE BNCrypto.SealChaCha20 the key must be 32 bytes and the nonce 12 bytes\n\
         TRUE BNCrypto.OpenAesGcm cannot open the ciphertext\n\
         TRUE the range 2..7 is outside the 3 bytes of the buffer\n\
         TRUE the start and length must not be negative; got -1 and 2\n"
    );
    native_matches_interpreter(path);
}

/// HKDF with an unsupported output key length returns `INVALID_ARGUMENT`
/// with the `BNCrypto.Hkdf` operation and specific catalog message.
#[test]
fn hkdf_invalid_length_reports_operation_and_message_on_both_backends() {
    let directory = TestDir::new("hkdf-invalid-len").expect("create directory");
    let source_path = directory.join("main.bn");
    fs::write(
        &source_path,
        r#"IMPORT BNCrypto AS Crypto
FUNCTION Start() AS INTEGER
    LET key AS Crypto.SecretKey = Crypto.NewSecretKey()
    LET salt AS Crypto.Bytes = Crypto.FromText("salt")
    LET info AS Crypto.Bytes = Crypto.FromText("info")
    LET res AS Crypto.SecretKey OR Error = Crypto.Hkdf(key, salt, info, 13)
    IF res IS Error THEN
        PRINT res.Code = Crypto.INVALID_ARGUMENT, res.Operation, res.Message
    END IF
    RETURN 0
END FUNCTION
"#,
    )
    .expect("write hkdf source");

    let artifact = compile_native(&source_path, &directory);
    let interpreted = execute(bni().arg("run").arg(&source_path), None);
    let compiled = execute(&mut Command::new(&artifact), None);
    for (backend, output) in [("bni", &interpreted), ("native", &compiled)] {
        assert_eq!(output.status.code(), Some(0), "{backend}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "TRUE BNCrypto.Hkdf derived key length must be 16, 24, 32, or 64 bytes\n",
            "{backend}"
        );
    }
}
