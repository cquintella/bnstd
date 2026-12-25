// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

// `EncryptFileWithPassword` / `DecryptFileWithPassword`: the PASSWORD section
// of a `BNC1` stream (bncrypto.md, "Envelope Format").

#![allow(
    clippy::disallowed_methods,
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

use bn_core_crypto::crypto_error::CryptoFailure;
use bn_core_crypto::crypto_file::{
    NewFile, bn_decrypt_file, bn_decrypt_file_with_password, bn_encrypt_file,
    bn_encrypt_file_with_password,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// A new file the test creates exclusively; removed unless committed, as
/// the provider's host file is.
struct TestFile {
    path: PathBuf,
    file: Option<fs::File>,
}

impl Write for TestFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.file
            .as_mut()
            .expect("open until committed")
            .write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.as_mut().expect("open until committed").flush()
    }
}

impl NewFile for TestFile {
    fn commit(mut self) -> Result<(), CryptoFailure> {
        let file = self.file.take().expect("open until committed");
        file.sync_all()
            .map_err(|error| CryptoFailure::FileIo(error.to_string()))
    }
}

impl Drop for TestFile {
    fn drop(&mut self) {
        if self.file.take().is_some() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn creator(path: &Path) -> impl FnOnce() -> Result<TestFile, CryptoFailure> {
    let path = path.to_path_buf();
    move || {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| CryptoFailure::FileIo(error.to_string()))?;
        Ok(TestFile {
            path,
            file: Some(file),
        })
    }
}

fn input(path: &Path) -> Result<fs::File, CryptoFailure> {
    fs::File::open(path).map_err(|error| CryptoFailure::FileIo(error.to_string()))
}

fn seal_pw(password: &str, from: &Path, to: &Path) -> Result<(), CryptoFailure> {
    bn_encrypt_file_with_password(password, &mut input(from)?, creator(to))
}

fn open_pw(password: &str, from: &Path, to: &Path) -> Result<(), CryptoFailure> {
    bn_decrypt_file_with_password(password, &mut input(from)?, creator(to))
}

fn seal_key(key: &[u8], from: &Path, to: &Path) -> Result<(), CryptoFailure> {
    bn_encrypt_file(key, &mut input(from)?, creator(to))
}

fn open_key(key: &[u8], from: &Path, to: &Path) -> Result<(), CryptoFailure> {
    bn_decrypt_file(key, &mut input(from)?, creator(to))
}

/// Offset of the flags byte, then of the KDF section that follows it.
const FLAGS_AT: usize = 6;
const KDF_AT: usize = FLAGS_AT + 1;
const STREAM_AND_PASSWORD: u8 = 0b101;

fn temp_path(name: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    std::env::temp_dir().join(format!(
        "bn_pwfile_{name}_{nonce}_{}.tmp",
        std::process::id()
    ))
}

struct Paths {
    plain: PathBuf,
    sealed: PathBuf,
    opened: PathBuf,
}

impl Paths {
    fn new(name: &str, content: &[u8]) -> Self {
        let paths = Self {
            plain: temp_path(&format!("{name}_plain")),
            sealed: temp_path(&format!("{name}_sealed")),
            opened: temp_path(&format!("{name}_opened")),
        };
        fs::write(&paths.plain, content).expect("write the plain file");
        paths
    }
}

impl Drop for Paths {
    fn drop(&mut self) {
        for path in [&self.plain, &self.sealed, &self.opened] {
            let _ = fs::remove_file(path);
        }
    }
}

#[test]
fn a_password_file_round_trips_across_segments() {
    let content: Vec<u8> = (0_usize..150 * 1024)
        .map(|index| u8::try_from(index % 251).unwrap_or(0))
        .collect();
    let paths = Paths::new("roundtrip", &content);
    seal_pw("correct horse", &paths.plain, &paths.sealed).expect("encrypt");
    let sealed = fs::read(&paths.sealed).expect("read the sealed file");
    assert_eq!(sealed[FLAGS_AT], STREAM_AND_PASSWORD);
    // The floor cost: m=19456, t=2, p=1, little-endian.
    assert_eq!(sealed[KDF_AT..KDF_AT + 4], 19456_u32.to_le_bytes());
    assert_eq!(sealed[KDF_AT + 4..KDF_AT + 8], 2_u32.to_le_bytes());
    assert_eq!(sealed[KDF_AT + 8..KDF_AT + 12], 1_u32.to_le_bytes());
    open_pw("correct horse", &paths.sealed, &paths.opened).expect("decrypt");
    assert_eq!(
        fs::read(&paths.opened).expect("read the opened file"),
        content
    );
}

#[test]
fn a_wrong_password_is_wrong_password_and_leaves_no_output() {
    let paths = Paths::new("wrong", b"secret notes");
    seal_pw("right", &paths.plain, &paths.sealed).expect("encrypt");
    assert!(matches!(
        open_pw("wrong", &paths.sealed, &paths.opened),
        Err(CryptoFailure::WrongPassword { .. })
    ));
    assert!(!paths.opened.exists());
}

#[test]
fn a_recorded_cost_other_than_the_floor_is_refused() {
    let paths = Paths::new("cost", b"secret notes");
    seal_pw("pw", &paths.plain, &paths.sealed).expect("encrypt");
    let mut sealed = fs::read(&paths.sealed).expect("read the sealed file");
    // A hostile header asks for 4 GiB of memory.
    sealed[KDF_AT..KDF_AT + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(&paths.sealed, &sealed).expect("write the changed file");
    assert!(matches!(
        open_pw("pw", &paths.sealed, &paths.opened),
        Err(CryptoFailure::PasswordCost { .. })
    ));
    assert!(!paths.opened.exists());
}

#[test]
fn key_and_password_files_do_not_open_each_other() {
    let by_password = Paths::new("by_password", b"a");
    seal_pw("pw", &by_password.plain, &by_password.sealed).expect("encrypt");
    assert_eq!(
        open_key(&[1; 32], &by_password.sealed, &by_password.opened),
        Err(CryptoFailure::EnvelopeFormat)
    );
    let by_key = Paths::new("by_key", b"b");
    seal_key(&[1; 32], &by_key.plain, &by_key.sealed).expect("encrypt");
    assert_eq!(
        open_pw("pw", &by_key.sealed, &by_key.opened),
        Err(CryptoFailure::EnvelopeFormat)
    );
}

// Key-sealed files (moved from the binding-1 bn_crypto file envelope tests;
// the members across the C ABI are checked by bn_crypto/tests/crypto_copy.rs
// in the three execution modes).

/// `size` bytes of a repeating 0..=250 pattern.
fn pattern(size: usize) -> Vec<u8> {
    (0..size)
        .map(|index| u8::try_from(index % 251).unwrap_or(0))
        .collect()
}

#[test]
fn a_key_sealed_file_round_trips_at_every_segment_boundary() {
    let key = [0x5a_u8; 32];
    for size in [0_usize, 128, 64 * 1024, 150 * 1024] {
        let data = pattern(size);
        let paths = Paths::new(&format!("key_{size}"), &data);
        seal_key(&key, &paths.plain, &paths.sealed).expect("encrypt file");
        let sealed = fs::read(&paths.sealed).expect("read the sealed file");
        assert!(sealed.starts_with(b"BNC1"), "BNC1 magic, size {size}");
        open_key(&key, &paths.sealed, &paths.opened).expect("decrypt file");
        assert_eq!(
            fs::read(&paths.opened).expect("read the opened file"),
            data,
            "size {size}"
        );
    }
}

#[test]
fn a_key_sealed_file_never_replaces_an_existing_target() {
    let paths = Paths::new("key_exists", b"some file content");
    fs::write(&paths.sealed, b"already exists").expect("write the target");
    assert!(seal_key(&[0x33_u8; 32], &paths.plain, &paths.sealed).is_err());
    assert_eq!(
        fs::read(&paths.sealed).expect("read the target"),
        b"already exists"
    );
}

#[test]
fn a_tampered_second_segment_fails_and_leaves_no_output() {
    let key = [0x77_u8; 32];
    let paths = Paths::new("key_tamper", &pattern(140 * 1024));
    seal_key(&key, &paths.plain, &paths.sealed).expect("encrypt file");
    let mut sealed = fs::read(&paths.sealed).expect("read the sealed file");
    // Past the 31-byte header and the first 64 KiB segment.
    let at = 31 + 65_536 + 100;
    let byte = sealed
        .get_mut(at)
        .expect("the sealed file reaches the second segment");
    *byte ^= 0x42;
    fs::write(&paths.sealed, &sealed).expect("write the tampered file");
    assert!(open_key(&key, &paths.sealed, &paths.opened).is_err());
    assert!(!paths.opened.exists(), "no partial output");
}
