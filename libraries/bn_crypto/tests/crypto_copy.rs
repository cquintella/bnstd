// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! BNCrypto as an isolated ABI 0 (`binding 2`) provider: its artifacts hold
//! no host-owned symbol and export every declared one, `Bytes` values are
//! shared by assignment and copied only by the members that say so, and the
//! file members leave nothing behind on an error path (`bncrypto.md`,
//! "Types and Memory Safety" and "Options & Streaming"). Each program runs
//! under `bni`, static `bnc` and `bnc --dynamic-libraries`.

use std::fs;

use bn_ir::binding::{HandleBinding, MemberBinding};
use bn_provider_test::{
    Provider, ScratchDir, assert_no_host_owned_symbols, assert_outputs, bnstd_root, defined_exports,
};

const CRYPTO: Provider = Provider::new("bn_crypto");
const LIBRARY_INFO: &str = "bn_crypto_library_info";

/// The runtime dependencies an isolated provider may have: the SDK, its own
/// pure core crate, and the audited cryptographic crates (DEC-68 approved).
const ALLOWED_RUNTIME_DEPENDENCIES: &[&str] = &[
    "bn_core_crypto",
    "bn_provider_abi",
    "aes-gcm",
    "argon2",
    "blake2",
    "blake3",
    "chacha20poly1305",
    "crc32fast",
    "crc32c",
    "adler2",
    "xxhash-rust",
    "curve25519-dalek",
    "ed25519-dalek",
    "getrandom",
    "hkdf",
    "hmac",
    "ml-dsa",
    "ml-kem",
    "p256",
    "pkcs8",
    "scrypt",
    "sha1",
    "sha2",
    "sha3",
    "subtle",
    "uuid",
    "x25519-dalek",
    "zeroize",
];

fn declared_symbols() -> Vec<String> {
    let modules = bnstd_root().join("modules/bn");
    let table = bn_thunk_build::read_resolved_table(
        &modules.join("BNCrypto.binding"),
        &modules.join("BNCrypto.bn"),
    )
    .unwrap_or_else(|error| unreachable!("resolve BNCrypto descriptor: {error}"));
    let mut declared: Vec<String> = table
        .members
        .values()
        .filter_map(|member| match member {
            MemberBinding::Native(native) => Some(native.symbol.clone()),
            MemberBinding::Body => None,
        })
        .collect();
    for HandleBinding::Arc { destructor } in table.handles.values() {
        declared.push(destructor.clone());
    }
    declared.sort_unstable();
    declared.dedup();
    declared
}

#[test]
fn the_descriptor_is_binding_2() {
    let descriptor = fs::read_to_string(bnstd_root().join("modules/bn/BNCrypto.binding"))
        .unwrap_or_else(|error| unreachable!("read BNCrypto.binding: {error}"));
    assert!(
        descriptor.lines().any(|line| line == "binding\t2"),
        "BNCrypto.binding must declare binding 2"
    );
}

#[test]
fn runtime_dependencies_stay_inside_the_sdk_and_the_audited_crypto_crates() {
    let manifest = fs::read_to_string(bnstd_root().join("libraries/bn_crypto/Cargo.toml"))
        .unwrap_or_else(|error| unreachable!("read bn_crypto/Cargo.toml: {error}"));
    let runtime_section = manifest
        .split("[dependencies]")
        .nth(1)
        .and_then(|rest| rest.split("\n[").next())
        .unwrap_or_default();
    for line in runtime_section.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let dependency = trimmed.split('=').next().map(str::trim).unwrap_or_default();
        assert!(
            ALLOWED_RUNTIME_DEPENDENCIES.contains(&dependency),
            "bn_crypto runtime dependency `{dependency}` violates provider isolation"
        );
    }
}

#[test]
fn artifacts_have_zero_host_owned_symbols_and_export_every_declared_symbol() {
    let declared = declared_symbols();
    assert!(
        !declared.is_empty(),
        "the descriptor declares native members"
    );
    let (static_lib, shared_lib) = CRYPTO.ensure_built();
    for (label, path, is_archive) in [
        ("staticlib", &static_lib, true),
        ("cdylib", &shared_lib, false),
    ] {
        assert_no_host_owned_symbols(label, path, is_archive);
        let exported = defined_exports(path, is_archive);
        for required in declared.iter().map(String::as_str).chain([LIBRARY_INFO]) {
            assert!(
                exported.iter().any(|symbol| symbol == required),
                "{label} ({}) missing required export `{required}`",
                path.display()
            );
        }
    }
}

const ALIASING: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET a AS Crypto.Bytes = Crypto.FromText(\"abcd\")
    LET alias AS Crypto.Bytes = a
    LET part AS Crypto.Bytes OR Error = Crypto.Slice(a, 1, 2)
    LET joined AS Crypto.Bytes = Crypto.Concat(a, a)
    Crypto.Zeroize(a)
    PRINT a.ToHex()
    PRINT alias.ToHex()
    IF part IS Crypto.Bytes THEN
        PRINT part.ToHex()
        RELEASE part
    END IF
    PRINT joined.ToHex()
    RELEASE joined
    RELEASE alias
    RELEASE a
END FUNCTION
";

/// Assignment shares one buffer (zeroizing `a` is seen through `alias`);
/// `Slice` and `Concat` return copies that the zeroize does not reach.
#[test]
fn assignment_shares_a_buffer_and_slice_and_concat_copy_it() {
    CRYPTO.assert_three_way_parity(
        "crypto-aliasing",
        ALIASING,
        "00000000\n00000000\n6263\n6162636461626364\n",
    );
}

const ERRORS: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET key AS Crypto.SecretKey = Crypto.NewSecretKey()
    LET other AS Crypto.SecretKey = Crypto.NewSecretKey()
    LET sealed AS Crypto.Bytes OR Error = Crypto.Encrypt(key, Crypto.FromText(\"secret\"))
    IF sealed IS Crypto.Bytes THEN
        LET wrong AS Crypto.Bytes OR Error = Crypto.Decrypt(other, sealed)
        PRINT wrong IS Error
        LET right AS Crypto.Bytes OR Error = Crypto.Decrypt(key, sealed)
        IF right IS Crypto.Bytes THEN
            LET text AS STRING OR Error = right.ToText()
            IF text IS STRING THEN
                PRINT text
            END IF
        END IF
    END IF
    LET bad AS Crypto.Bytes OR Error = Crypto.Slice(Crypto.FromText(\"ab\"), 1, 5)
    PRINT bad IS Error
END FUNCTION
";

/// A failed `Decrypt` and an out-of-range `Slice` are `Error` values that
/// leave no buffer behind, and the program goes on with the right key.
#[test]
fn failures_are_errors_and_the_successful_path_still_works() {
    CRYPTO.assert_three_way_parity("crypto-errors", ERRORS, "TRUE\nsecret\nTRUE\n");
}

const FILES: &str = "IMPORT BNCrypto AS Crypto
IMPORT HOST.FileSystem AS FS

FUNCTION Start() AS VOID
    LET key AS Crypto.SecretKey = Crypto.NewSecretKey()
    LET sealed AS VOID OR Error = Crypto.EncryptFile(key, \"plain.txt\", \"sealed.bin\")
    PRINT sealed IS Error
    LET again AS VOID OR Error = Crypto.EncryptFile(key, \"plain.txt\", \"taken.bin\")
    PRINT again IS Error
    LET other AS Crypto.SecretKey = Crypto.NewSecretKey()
    LET opened AS VOID OR Error = Crypto.DecryptFile(other, \"sealed.bin\", \"opened.txt\")
    PRINT opened IS Error
    PRINT FS.Exists(\"opened.txt\")
    LET right AS VOID OR Error = Crypto.DecryptFile(key, \"sealed.bin\", \"round.txt\")
    PRINT right IS Error
    LET file AS FS.File OR Error = FS.Open(\"round.txt\", FS.READ)
    IF file IS FS.File THEN
        LET text AS STRING OR Error = file.ReadAll()
        IF text IS STRING THEN
            PRINT text
        END IF
        file.Close()
    END IF
    LET d1 AS VOID OR Error = FS.DeleteFile(\"round.txt\")
    LET d2 AS VOID OR Error = FS.DeleteFile(\"sealed.bin\")
    PRINT d1 IS Error, d2 IS Error
END FUNCTION
";

/// `EncryptFile` creates its target as a new file and refuses an existing
/// one, leaving it untouched; a `DecryptFile` that fails to authenticate
/// leaves no output at all; the right key round-trips. The program removes
/// its own outputs, so the three modes run one after another in one folder.
#[test]
fn file_members_create_new_files_and_leave_nothing_on_failure() {
    let dir = ScratchDir::new("crypto-files");
    assert!(
        fs::write(dir.join("plain.txt"), "attack at dawn").is_ok(),
        "write plain.txt"
    );
    assert!(
        fs::write(dir.join("taken.bin"), "keep").is_ok(),
        "write taken.bin"
    );
    let main = dir.join("main.bn");
    assert!(fs::write(&main, FILES).is_ok(), "write main.bn");
    assert_outputs(
        "crypto-files",
        CRYPTO.run_three_modes_in(&dir, "crypto-files", &main),
        "FALSE\nTRUE\nTRUE\nFALSE\nFALSE\nattack at dawn\nFALSE FALSE\n",
    );
    assert_eq!(
        fs::read_to_string(dir.join("taken.bin")).ok().as_deref(),
        Some("keep"),
        "an existing target is never overwritten"
    );
    assert!(
        !dir.join("opened.txt").exists(),
        "no partial output after a failed decryption"
    );
}
