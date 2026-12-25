// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::*;
use std::fs::{self, File};

/// Staged file wrapper for `bn_core_compress` unit tests: writes into a
/// sibling `.stage` file and renames on commit, or removes the stage on
/// discard.
struct TestFile {
    file: File,
    stage: Option<(PathBuf, PathBuf)>,
}

impl Read for TestFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Write for TestFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for TestFile {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

/// Plain `std::fs` access that allows every path.
struct Unrestricted;

impl FileAccess for Unrestricted {
    type File = TestFile;

    fn open_read(&self, path: &Path) -> io::Result<Self::File> {
        Ok(TestFile {
            file: File::open(path)?,
            stage: None,
        })
    }

    fn create_staged(&self, path: &Path, _replace: bool) -> io::Result<Self::File> {
        let stage = path.with_extension("stage.tmp");
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&stage)?;
        Ok(TestFile {
            file,
            stage: Some((stage, path.to_path_buf())),
        })
    }

    fn commit_file(&self, file: Self::File) -> io::Result<()> {
        let TestFile { file, stage } = file;
        drop(file);
        if let Some((stage, dest)) = stage {
            fs::rename(stage, dest)?;
        }
        Ok(())
    }

    fn discard_file(&self, file: Self::File) -> io::Result<()> {
        let TestFile { file, stage } = file;
        drop(file);
        if let Some((stage, _)) = stage {
            let _ = fs::remove_file(stage);
        }
        Ok(())
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    fn is_refusal(&self, _: &io::Error) -> bool {
        false
    }
}

/// A policy that allows nothing: every operation fails with `PermissionDenied`.
struct DenyAll;

impl FileAccess for DenyAll {
    type File = TestFile;

    fn open_read(&self, _: &Path) -> io::Result<Self::File> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "denied for the test",
        ))
    }

    fn create_staged(&self, _: &Path, _: bool) -> io::Result<Self::File> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "denied for the test",
        ))
    }

    fn commit_file(&self, _: Self::File) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "denied for the test",
        ))
    }

    fn discard_file(&self, _: Self::File) -> io::Result<()> {
        Ok(())
    }

    fn create_dir_all(&self, _: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "denied for the test",
        ))
    }

    fn is_refusal(&self, error: &io::Error) -> bool {
        error.kind() == io::ErrorKind::PermissionDenied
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
        archive.close_with(&Unrestricted).expect("close zip");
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
    writer.close_with(&Unrestricted).expect("close");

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
    let mut handle = ZipArchiveHandle::<TestFile>::closed();
    assert_eq!(
        handle.add_text("a", "b").map_err(|e| e.code),
        Err(CODE_INVALID_ARGUMENT)
    );
    assert_eq!(
        handle.entry_count().map_err(|e| e.code),
        Err(CODE_INVALID_ARGUMENT)
    );
    assert!(handle.close_with(&Unrestricted).is_ok());
}

/// A stream that yields one chunk and then fails with a distinct I/O error
/// (verifies `COMPRESS-STREAM-1` / `B369`: original read error is preserved
/// and the staged archive is discarded on mid-stream read failure).
struct FailingReader {
    inner: io::Cursor<Vec<u8>>,
    fail_after: usize,
    read_so_far: usize,
}

impl Read for FailingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.read_so_far >= self.fail_after {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "simulated mid-stream disk failure",
            ));
        }
        let max = buf.len().min(self.fail_after - self.read_so_far);
        let n = self.inner.read(&mut buf[..max])?;
        self.read_so_far += n;
        Ok(n)
    }
}

impl Write for FailingReader {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for FailingReader {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

struct MidStreamFailAccess {
    discarded: std::sync::atomic::AtomicUsize,
}

impl FileAccess for MidStreamFailAccess {
    type File = FailingReader;

    fn open_read(&self, _: &Path) -> io::Result<Self::File> {
        Ok(FailingReader {
            inner: io::Cursor::new(vec![b'A'; STREAM_BUFFER_SIZE * 3]),
            fail_after: STREAM_BUFFER_SIZE + 17,
            read_so_far: 0,
        })
    }

    fn create_staged(&self, _: &Path, _: bool) -> io::Result<Self::File> {
        Ok(FailingReader {
            inner: io::Cursor::new(Vec::new()),
            fail_after: usize::MAX,
            read_so_far: 0,
        })
    }

    fn commit_file(&self, _: Self::File) -> io::Result<()> {
        unreachable!("failed archive must never commit")
    }

    fn discard_file(&self, _: Self::File) -> io::Result<()> {
        self.discarded
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn create_dir_all(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }

    fn is_refusal(&self, _: &io::Error) -> bool {
        false
    }
}

#[test]
fn add_file_read_failure_preserves_error_and_discards_staged_archive() {
    let access = MidStreamFailAccess {
        discarded: std::sync::atomic::AtomicUsize::new(0),
    };
    let mut archive = ZipArchiveHandle::create("out.zip", &access).expect("create");
    let err = archive
        .add_file("big.bin", "source.bin", &access)
        .expect_err("mid-stream read error");
    assert_eq!(err.code, CODE_IO_ERROR);
    assert!(
        err.cause.contains("simulated mid-stream disk failure"),
        "original read error must be preserved, got: {}",
        err.cause
    );
    // Both the input reader and the aborted staged archive were discarded.
    assert_eq!(
        access.discarded.load(std::sync::atomic::Ordering::SeqCst),
        2
    );
    // Archive is now closed so subsequent writes fail cleanly.
    assert_eq!(
        archive.add_text("after.txt", "x").map_err(|e| e.code),
        Err(CODE_INVALID_ARGUMENT)
    );
}
