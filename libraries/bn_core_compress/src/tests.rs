// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::*;
use std::fs;

/// Plain `std::fs` access that allows every path.
struct Unrestricted;

impl FileAccess for Unrestricted {
    fn check(&self, _: &Path, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn open_read(&self, path: &Path) -> io::Result<File> {
        File::open(path)
    }
    fn create(&self, path: &Path) -> io::Result<File> {
        File::create(path)
    }
    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }
    fn is_refusal(&self, _: &io::Error) -> bool {
        false
    }
}

/// A policy that allows nothing: no file is ever opened.
struct DenyAll;

impl FileAccess for DenyAll {
    fn check(&self, _: &Path, _: bool) -> Result<(), String> {
        Err("denied for the test".to_owned())
    }
    fn open_read(&self, _: &Path) -> io::Result<File> {
        unreachable!("a denied path is never opened")
    }
    fn create(&self, _: &Path) -> io::Result<File> {
        unreachable!("a denied path is never created")
    }
    fn create_dir_all(&self, _: &Path) -> io::Result<()> {
        unreachable!("a denied directory is never created")
    }
    fn remove_file(&self, _: &Path) -> io::Result<()> {
        unreachable!("a denied path is never removed")
    }
    fn is_refusal(&self, _: &io::Error) -> bool {
        false
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bn_test_zip_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn deflate_inflate_roundtrip() {
    let input = b"Hello world! Testing Basic Next BNCompress Deflate and Inflate.";
    let compressed = deflate(input).expect("deflate failed");
    assert_ne!(compressed, input);
    assert_eq!(inflate(&compressed).expect("inflate failed"), input);
}

#[test]
fn gzip_gunzip_roundtrip() {
    let input = b"Gzip compression in Basic Next standard library BNCompress.";
    let compressed = gzip(input).expect("gzip failed");
    assert_eq!(compressed[0], 0x1f);
    assert_eq!(compressed[1], 0x8b);
    assert_eq!(gunzip(&compressed).expect("gunzip failed"), input);
}

#[test]
fn corrupt_streams_are_errors() {
    assert_eq!(
        inflate(b"not deflate").map_err(|e| e.code),
        Err(CODE_CORRUPT_DATA)
    );
    assert_eq!(
        gunzip(b"not gzip").map_err(|e| e.code),
        Err(CODE_CORRUPT_DATA)
    );
}

#[test]
fn hex_rejects_odd_length_and_non_hex() {
    assert_eq!(decode_hex("0aff"), Some(vec![0x0a, 0xff]));
    assert_eq!(decode_hex("abc"), None);
    assert_eq!(decode_hex("zz"), None);
    assert_eq!(decode_hex("é0"), None);
    assert_eq!(encode_hex(&[0x0a, 0xff]), "0aff");
}

#[test]
fn zip_archive_create_and_extract() {
    let dir = temp_dir("roundtrip");
    let zip_path = dir.join("test.zip");
    {
        let mut archive = ZipArchiveHandle::create(&zip_path, &Unrestricted).expect("create");
        archive
            .add_stored_text("mimetype", "application/epub+zip")
            .expect("add stored text");
        archive
            .add_text("chapter1.html", "<h1>Chapter 1</h1>")
            .expect("add text");
        archive
            .add_bytes("data.bin", &[1, 2, 3, 4, 5], false)
            .expect("add bytes");
        archive.close().expect("close zip");
    }
    let mut archive = ZipArchiveHandle::open(&zip_path, &Unrestricted).expect("open zip");
    assert_eq!(archive.entry_count().expect("count"), 3);
    assert_eq!(archive.entry_name(0).expect("name"), "mimetype");
    assert_eq!(archive.entry_name(1).expect("name"), "chapter1.html");
    assert_eq!(archive.entry_name(2).expect("name"), "data.bin");
    assert_eq!(
        archive.extract_text("mimetype").expect("text"),
        "application/epub+zip"
    );
    assert_eq!(
        archive.extract_bytes("data.bin").expect("bytes"),
        vec![1, 2, 3, 4, 5]
    );
    let extract_dir = dir.join("extracted");
    archive
        .extract_all(&extract_dir, &Unrestricted)
        .expect("extract all");
    assert_eq!(
        fs::read_to_string(extract_dir.join("chapter1.html")).expect("read extracted"),
        "<h1>Chapter 1</h1>"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn denied_paths_touch_nothing() {
    let dir = temp_dir("denied");
    let zip_path = dir.join("denied.zip");
    let denied = ZipArchiveHandle::create(&zip_path, &DenyAll).map(|_| ());
    assert_eq!(denied.map_err(|e| e.code), Err(CODE_POLICY_DENIED));
    assert!(
        !zip_path.exists(),
        "a denied Create must not create the file"
    );

    let mut writer = ZipArchiveHandle::create(&zip_path, &Unrestricted).expect("create");
    writer.add_text("a.txt", "a").expect("add");
    let source = dir.join("source.txt");
    fs::write(&source, "secret").expect("write source");
    assert_eq!(
        writer
            .add_file("s.txt", &source, &DenyAll)
            .map_err(|e| e.code),
        Err(CODE_POLICY_DENIED)
    );
    writer.close().expect("close");

    assert_eq!(
        ZipArchiveHandle::open(&zip_path, &DenyAll)
            .map(|_| ())
            .map_err(|e| e.code),
        Err(CODE_POLICY_DENIED)
    );
    let mut reader = ZipArchiveHandle::open(&zip_path, &Unrestricted).expect("open");
    let target = dir.join("out").join("a.txt");
    assert_eq!(
        reader
            .extract_file("a.txt", &target, &DenyAll)
            .map_err(|e| e.code),
        Err(CODE_POLICY_DENIED)
    );
    assert!(!target.exists());
    let all = dir.join("all");
    assert_eq!(
        reader.extract_all(&all, &DenyAll).map_err(|e| e.code),
        Err(CODE_POLICY_DENIED)
    );
    assert!(!all.join("a.txt").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn decompression_stops_at_the_limit() {
    let expanded = vec![0_u8; 1000];
    let compressed = gzip(&expanded).expect("gzip");
    assert_eq!(
        decode(GzDecoder::new(compressed.as_slice()), 1000).map(|bytes| bytes.len()),
        Ok(1000)
    );
    assert_eq!(
        decode(GzDecoder::new(compressed.as_slice()), 999).map_err(|e| e.code),
        Err(CODE_LIMIT_EXCEEDED)
    );
}

/// Writes `entries` (name, mode, content; a name ending in `/` is a
/// directory) into a new archive at `path`.
fn archive_with_modes(path: &Path, entries: &[(&str, u32, &[u8])]) {
    let mut writer = zip::ZipWriter::new(File::create(path).expect("create archive"));
    for (name, mode, content) in entries {
        let options = SimpleFileOptions::default().unix_permissions(*mode);
        if name.ends_with('/') {
            writer.add_directory(*name, options).expect("add directory");
        } else {
            writer.start_file(*name, options).expect("start file");
            writer.write_all(content).expect("write entry");
        }
    }
    writer.finish().expect("finish archive");
}

#[cfg(unix)]
#[test]
fn extraction_never_applies_the_entry_mode() {
    use std::os::unix::fs::PermissionsExt as _;
    const SETUID_ROOT_MODE: u32 = 0o6777;
    const SPECIAL_BITS: u32 = 0o7000;
    const EXECUTE_BITS: u32 = 0o111;

    let dir = temp_dir("entry_mode");
    let zip_path = dir.join("modes.zip");
    archive_with_modes(
        &zip_path,
        &[
            ("bin/", SETUID_ROOT_MODE, b""),
            ("bin/tool", SETUID_ROOT_MODE, b"#!/bin/sh\n"),
        ],
    );
    let out = dir.join("out");
    let single = dir.join("single");
    let mut reader = ZipArchiveHandle::open(&zip_path, &Unrestricted).expect("open");
    reader
        .extract_all(&out, &Unrestricted)
        .expect("extract all");
    reader
        .extract_file("bin/tool", &single, &Unrestricted)
        .expect("extract file");

    for path in [out.join("bin"), out.join("bin/tool"), single.clone()] {
        let mode = fs::metadata(&path).expect("metadata").permissions().mode();
        assert_eq!(mode & SPECIAL_BITS, 0, "{}: {mode:o}", path.display());
    }
    for path in [out.join("bin/tool"), single] {
        let mode = fs::metadata(&path).expect("metadata").permissions().mode();
        assert_eq!(mode & EXECUTE_BITS, 0, "{}: {mode:o}", path.display());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extraction_past_the_limit_removes_only_the_entry_that_passed_it() {
    const LIMIT_BYTES: u64 = 8;
    const MODE: u32 = 0o644;

    let dir = temp_dir("extract_limit");
    let zip_path = dir.join("limit.zip");
    archive_with_modes(
        &zip_path,
        &[
            ("first.txt", MODE, b"12345"),
            ("second.txt", MODE, b"67890"),
        ],
    );
    let out = dir.join("out");
    let mut reader = ZipArchiveHandle::open(&zip_path, &Unrestricted).expect("open");
    assert_eq!(
        reader
            .extract_all_within(&out, &Unrestricted, LIMIT_BYTES)
            .map_err(|e| e.code),
        Err(CODE_LIMIT_EXCEEDED)
    );
    assert_eq!(
        fs::read_to_string(out.join("first.txt")).expect("first stays"),
        "12345"
    );
    assert!(!out.join("second.txt").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn closed_handle_rejects_every_operation() {
    let mut handle = ZipArchiveHandle::closed();
    assert_eq!(
        handle.add_text("a", "b").map_err(|e| e.code),
        Err(CODE_INVALID_ARGUMENT)
    );
    assert_eq!(
        handle.entry_count().map_err(|e| e.code),
        Err(CODE_INVALID_ARGUMENT)
    );
    assert!(handle.close().is_ok());
}
