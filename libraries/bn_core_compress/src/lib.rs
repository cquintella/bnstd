// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bn_core_compress` — compression and archive processing domain core.
//!
//! Exposes Deflate, Gzip, and `ZipArchive` functionality without coupling to
//! the Basic Next frontend, AST, IR, or any interpreter/compiler driver.
//!
//! The core never touches a file on its own: every path it reads or writes
//! goes through the caller's [`FileAccess`], which applies the execution
//! policy of the backend (`HOST.FileSystem` in `bni`, `bn_rt`'s policy in
//! compiled programs), as `language/0.6/bncompress.md` requires. Opening
//! through it, not only asking it, keeps a symlink from redirecting a
//! write outside a `--write-root`.

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "DEC-55 tier 3"
)]

pub mod catalog;

use flate2::Compression;
use flate2::read::{DeflateDecoder, GzDecoder};
use flate2::write::{DeflateEncoder, GzEncoder};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

pub const CODE_OK: i32 = 0;
pub const CODE_INVALID_ARGUMENT: i32 = 1;
pub const CODE_NOT_FOUND: i32 = 2;
pub const CODE_IO_ERROR: i32 = 3;
pub const CODE_CORRUPT_DATA: i32 = 4;
pub const CODE_ZIP_SLIP: i32 = 5;
pub const CODE_POLICY_DENIED: i32 = 6;
pub const CODE_LIMIT_EXCEEDED: i32 = 7;
pub const CODE_INTERNAL_ERROR: i32 = 8;

/// The most bytes one decompression may produce: one call of `Inflate` or
/// `Gunzip`, one extracted entry, or all entries of one `ExtractAll`
/// (bncompress.md, "Limits").
pub const MAX_DECOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;

/// Bounded streaming scratch buffer size (64 KiB) used by `AddFile`,
/// `ExtractFile`, and `ExtractAll`.
pub const STREAM_BUFFER_SIZE: usize = 64 * 1024;

/// The file access of the calling provider under the host's live execution
/// policy. Every file read, staged write, and directory creation goes directly
/// through this boundary without touching `std::fs` in the provider.
pub trait FileAccess {
    /// Random-access file stream owned by the host (e.g. `HostHandle`).
    type File: Read + Write + Seek + 'static;

    /// Opens `path` for reading and seeking.
    ///
    /// # Errors
    ///
    /// The refusal of the policy or the system error.
    fn open_read(&self, path: &Path) -> io::Result<Self::File>;

    /// Stages a new owner-only file for `path`. When `replace` is `true`,
    /// committing replaces an existing regular file atomically while refusing
    /// symbolic links and directories.
    ///
    /// # Errors
    ///
    /// The refusal of the policy or the system error.
    fn create_staged(&self, path: &Path, replace: bool) -> io::Result<Self::File>;

    /// Closes and publishes a staged file handle.
    ///
    /// # Errors
    ///
    /// Publication or close failure.
    fn commit_file(&self, file: Self::File) -> io::Result<()>;

    /// Discards a staged file handle (removing only the private stage) or
    /// closes a read handle.
    ///
    /// # Errors
    ///
    /// Discard or close failure.
    fn discard_file(&self, file: Self::File) -> io::Result<()>;

    /// Creates the directory `path` and its missing ancestors without
    /// traversing symbolic links.
    ///
    /// # Errors
    ///
    /// The refusal of the policy or the system error.
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;

    /// Whether `error` is a refusal of the policy (a symlink, a path outside
    /// the roots, read-only/deny policy), reported as `POLICY_DENIED`.
    fn is_refusal(&self, error: &io::Error) -> bool;
}

fn catalog(key: &str) -> String {
    catalog::text(key).to_owned()
}

/// A `BNCompress` failure: a stable `code` (the module's `INTEGER`
/// constants), a catalog `message`, and the underlying `cause`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressError {
    pub code: i32,
    pub message: String,
    pub cause: String,
}

impl CompressError {
    #[must_use]
    pub fn new(code: i32, message: impl Into<String>, cause: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            cause: cause.into(),
        }
    }

    #[must_use]
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        let message = message.into();
        Self::new(CODE_INVALID_ARGUMENT, message.clone(), message)
    }

    /// A `Bytes` handle that is unknown or already released.
    #[must_use]
    pub fn missing_buffer() -> Self {
        let message = catalog("error.missing_buffer.message");
        Self::new(CODE_NOT_FOUND, message.clone(), message)
    }

    /// A `ZipArchive` handle that is unknown or already released.
    #[must_use]
    pub fn missing_archive() -> Self {
        let message = catalog("error.missing_archive.message");
        Self::new(CODE_NOT_FOUND, message.clone(), message)
    }

    /// An entry index that is negative or past the last entry.
    #[must_use]
    pub fn invalid_index() -> Self {
        Self::invalid_argument(catalog("error.invalid_index.message"))
    }

    /// A buffer that is not valid UTF-8 where text is required.
    #[must_use]
    pub fn invalid_utf8(cause: impl Into<String>) -> Self {
        Self::corrupt("error.invalid_utf8.message", cause)
    }

    /// A text argument that reaches the C ABI null or not valid UTF-8.
    #[must_use]
    pub fn invalid_text() -> Self {
        Self::invalid_argument(catalog("error.invalid_text.message"))
    }

    /// Text that is not an even-length hexadecimal string.
    #[must_use]
    pub fn malformed_hex() -> Self {
        Self::invalid_argument(catalog("error.malformed_hex.message"))
    }

    fn policy_denied(path: &Path, reason: String) -> Self {
        Self::new(
            CODE_POLICY_DENIED,
            catalog::fill("error.policy_denied.message", &[("path", &path.display())]),
            reason,
        )
    }

    fn limit_exceeded(limit: u64) -> Self {
        let message = catalog::fill("error.limit_exceeded.message", &[("limit", &limit)]);
        Self::new(CODE_LIMIT_EXCEEDED, message.clone(), message)
    }

    fn zip_slip(entry: &str) -> Self {
        let message = catalog::fill("error.zip_slip.message", &[("entry", &entry)]);
        Self::new(CODE_ZIP_SLIP, message.clone(), message)
    }

    fn corrupt(key: &str, cause: impl Into<String>) -> Self {
        Self::new(CODE_CORRUPT_DATA, catalog(key), cause)
    }

    fn state(key: &str) -> Self {
        Self::invalid_argument(catalog(key))
    }
}

impl std::fmt::Display for CompressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for CompressError {}

impl From<io::Error> for CompressError {
    fn from(err: io::Error) -> Self {
        let code = if err.kind() == io::ErrorKind::NotFound {
            CODE_NOT_FOUND
        } else {
            CODE_IO_ERROR
        };
        let text = err.to_string();
        Self::new(code, text.clone(), text)
    }
}

impl From<zip::result::ZipError> for CompressError {
    fn from(err: zip::result::ZipError) -> Self {
        match err {
            zip::result::ZipError::FileNotFound => {
                let message = catalog("error.entry_not_found.message");
                Self::new(CODE_NOT_FOUND, message.clone(), message)
            }
            zip::result::ZipError::InvalidArchive(cause) => {
                Self::corrupt("error.invalid_archive.message", cause.to_string())
            }
            zip::result::ZipError::UnsupportedArchive(cause) => {
                Self::corrupt("error.unsupported_archive.message", cause.to_string())
            }
            zip::result::ZipError::Io(error) => Self::from(error),
            other => {
                let text = other.to_string();
                Self::new(CODE_IO_ERROR, text.clone(), text)
            }
        }
    }
}

/// Creates the missing parent directories of `path` through the host's policy.
fn create_parent<A: FileAccess>(access: &A, path: &Path) -> Result<(), CompressError> {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            performed(access, parent, access.create_dir_all(parent))
        }
        _ => Ok(()),
    }
}

/// Maps an I/O error from `access` on `path` into `POLICY_DENIED` or `CompressError`.
fn map_io_error<A: FileAccess>(access: &A, path: &Path, error: io::Error) -> CompressError {
    if access.is_refusal(&error) {
        CompressError::policy_denied(path, error.to_string())
    } else {
        error.into()
    }
}

/// The outcome of an operation of `access` on `path`: a refusal of the
/// policy (a symlink on the way, a path outside the roots) is
/// `POLICY_DENIED`; any other failure is the I/O error.
fn performed<T, A: FileAccess>(
    access: &A,
    path: &Path,
    result: io::Result<T>,
) -> Result<T, CompressError> {
    result.map_err(|error| map_io_error(access, path, error))
}

/// Stages `path` for atomic replacement write, creating missing parent
/// directories first through the host's policy.
fn create_staged_file<A: FileAccess>(access: &A, path: &Path) -> Result<A::File, CompressError> {
    create_parent(access, path)?;
    performed(access, path, access.create_staged(path, true))
}

/// Streams from `reader` into `writer` using a bounded [`STREAM_BUFFER_SIZE`]
/// scratch buffer, returning `Ok(total_bytes)` or `Err(LimitExceeded)` if the
/// stream produces more than `limit` bytes.
fn copy_bounded_streaming(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
) -> Result<u64, CompressError> {
    let mut scratch = vec![0_u8; STREAM_BUFFER_SIZE];
    let mut written = 0_u64;
    loop {
        let count = reader.read(&mut scratch)?;
        if count == 0 {
            return Ok(written);
        }
        let next = written.saturating_add(count as u64);
        if next > limit {
            return Err(CompressError::limit_exceeded(limit));
        }
        writer.write_all(&scratch[..count])?;
        written = next;
    }
}

fn encode(mut encoder: impl Write, data: &[u8]) -> Result<(), CompressError> {
    encoder
        .write_all(data)
        .map_err(|e| CompressError::corrupt("error.compress_failed.message", e.to_string()))
}

/// Reads `reader` to its end, refusing to hold more than `limit` bytes: one
/// byte past the limit is read only to detect it, never kept.
fn read_bounded(
    reader: impl Read,
    limit: u64,
) -> Result<Result<Vec<u8>, CompressError>, io::Error> {
    let mut out = Vec::new();
    let read = reader.take(limit.saturating_add(1)).read_to_end(&mut out)?;
    Ok(if u64::try_from(read).map_or(true, |read| read > limit) {
        Err(CompressError::limit_exceeded(limit))
    } else {
        Ok(out)
    })
}

fn decode(decoder: impl Read, limit: u64) -> Result<Vec<u8>, CompressError> {
    read_bounded(decoder, limit)
        .map_err(|e| CompressError::corrupt("error.decompress_failed.message", e.to_string()))?
}

/// Compresses `data` using standard DEFLATE.
///
/// # Errors
///
/// `CORRUPT_DATA` when the encoder fails.
pub fn deflate(data: &[u8]) -> Result<Vec<u8>, CompressError> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encode(&mut encoder, data)?;
    encoder
        .finish()
        .map_err(|e| CompressError::corrupt("error.compress_failed.message", e.to_string()))
}

/// Decompresses DEFLATE `data` up to `limit` decompressed bytes.
///
/// # Errors
///
/// `CORRUPT_DATA` when `data` is not a valid DEFLATE stream, or `LIMIT_EXCEEDED` if output exceeds `limit`.
pub fn inflate_bounded(data: &[u8], limit: u64) -> Result<Vec<u8>, CompressError> {
    decode(DeflateDecoder::new(data), limit)
}

/// Decompresses DEFLATE `data`.
///
/// # Errors
///
/// `CORRUPT_DATA` when `data` is not a valid DEFLATE stream.
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, CompressError> {
    inflate_bounded(data, MAX_DECOMPRESSED_BYTES)
}

/// Compresses `data` using standard Gzip.
///
/// # Errors
///
/// `CORRUPT_DATA` when the encoder fails.
pub fn gzip(data: &[u8]) -> Result<Vec<u8>, CompressError> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encode(&mut encoder, data)?;
    encoder
        .finish()
        .map_err(|e| CompressError::corrupt("error.compress_failed.message", e.to_string()))
}

/// Decompresses Gzip `data` up to `limit` decompressed bytes.
///
/// # Errors
///
/// `CORRUPT_DATA` when `data` is not a valid Gzip stream, or `LIMIT_EXCEEDED` if output exceeds `limit`.
pub fn gunzip_bounded(data: &[u8], limit: u64) -> Result<Vec<u8>, CompressError> {
    decode(GzDecoder::new(data), limit)
}

/// Decompresses Gzip `data`.
///
/// # Errors
///
/// `CORRUPT_DATA` when `data` is not a valid Gzip stream.
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, CompressError> {
    gunzip_bounded(data, MAX_DECOMPRESSED_BYTES)
}

/// Decodes hexadecimal ASCII into bytes; `None` for odd length or a non-hex digit.
#[must_use]
pub fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| {
            text.get(i..i + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
        })
        .collect()
}

/// Encodes bytes into lowercase hexadecimal ASCII.
#[must_use]
pub fn encode_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// The state of an archive handle.
#[derive(Debug)]
pub enum ZipMode<F: Read + Write + Seek> {
    Reading(Box<zip::ZipArchive<F>>),
    Writing(Option<Box<zip::ZipWriter<F>>>),
    Closed,
}

/// An open ZIP archive, read or written through the caller's policy.
pub struct ZipArchiveHandle<F: Read + Write + Seek> {
    mode: ZipMode<F>,
    path: PathBuf,
}

impl<F: Read + Write + Seek> std::fmt::Debug for ZipArchiveHandle<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mode = match self.mode {
            ZipMode::Reading(_) => "reading",
            ZipMode::Writing(_) => "writing",
            ZipMode::Closed => "closed",
        };
        f.debug_struct("ZipArchiveHandle")
            .field("mode", &mode)
            .field("path", &self.path)
            .finish()
    }
}

impl<F: Read + Write + Seek> ZipArchiveHandle<F> {
    /// A handle that holds no file: the state of an object made by `NEW`
    /// before `Create` or `Open`, and of every handle after `Close`.
    #[must_use]
    pub const fn closed() -> Self {
        Self {
            mode: ZipMode::Closed,
            path: PathBuf::new(),
        }
    }

    /// Creates (or replaces on close) the archive at `path` for writing.
    ///
    /// # Errors
    ///
    /// `POLICY_DENIED` when the policy does not allow writing `path` or its
    /// missing parent directory; `IO_ERROR` / `NOT_FOUND` from the system.
    pub fn create<A>(path: impl AsRef<Path>, access: &A) -> Result<Self, CompressError>
    where
        A: FileAccess<File = F>,
    {
        let path = path.as_ref().to_path_buf();
        let file = create_staged_file(access, &path)?;
        Ok(Self {
            mode: ZipMode::Writing(Some(Box::new(zip::ZipWriter::new(file)))),
            path,
        })
    }

    /// Opens the existing archive at `path` for reading.
    ///
    /// # Errors
    ///
    /// `POLICY_DENIED` when the policy does not allow reading `path`;
    /// `NOT_FOUND`, `IO_ERROR` or `CORRUPT_DATA` otherwise.
    pub fn open<A>(path: impl AsRef<Path>, access: &A) -> Result<Self, CompressError>
    where
        A: FileAccess<File = F>,
    {
        let path = path.as_ref().to_path_buf();
        let file = performed(access, &path, access.open_read(&path))?;
        let archive = zip::ZipArchive::new(file)?;
        Ok(Self {
            mode: ZipMode::Reading(Box::new(archive)),
            path,
        })
    }

    fn writer(&mut self) -> Result<&mut zip::ZipWriter<F>, CompressError> {
        match &mut self.mode {
            ZipMode::Writing(Some(writer)) => Ok(writer.as_mut()),
            ZipMode::Writing(None) | ZipMode::Closed => {
                Err(CompressError::state("error.archive_closed.message"))
            }
            ZipMode::Reading(_) => Err(CompressError::state("error.archive_reading.message")),
        }
    }

    fn reader(&mut self) -> Result<&mut zip::ZipArchive<F>, CompressError> {
        match &mut self.mode {
            ZipMode::Reading(archive) => Ok(archive),
            ZipMode::Writing(_) => Err(CompressError::state("error.archive_writing.message")),
            ZipMode::Closed => Err(CompressError::state("error.archive_closed.message")),
        }
    }

    /// Adds `data` as `entry_name`, STORED when `stored`, otherwise DEFLATE.
    ///
    /// # Errors
    ///
    /// `INVALID_ARGUMENT` when the archive is not open for writing;
    /// `IO_ERROR` from the writer.
    pub fn add_bytes(
        &mut self,
        entry_name: &str,
        data: &[u8],
        stored: bool,
    ) -> Result<(), CompressError> {
        let method = if stored {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let writer = self.writer()?;
        writer.start_file(
            entry_name,
            SimpleFileOptions::default().compression_method(method),
        )?;
        writer.write_all(data)?;
        Ok(())
    }

    /// Streams the file at `disk_path` into the archive as `entry_name`
    /// (DEFLATE) using a bounded [`STREAM_BUFFER_SIZE`] scratch buffer.
    ///
    /// If reading `disk_path` fails after writing has started, the original
    /// read error is preserved and the staged archive is aborted/discarded so
    /// no truncated or corrupted entry can ever be published.
    ///
    /// # Errors
    ///
    /// `POLICY_DENIED` when the policy does not allow reading `disk_path`;
    /// otherwise as [`Self::add_bytes`] and the read.
    pub fn add_file<A>(
        &mut self,
        entry_name: &str,
        disk_path: impl AsRef<Path>,
        access: &A,
    ) -> Result<(), CompressError>
    where
        A: FileAccess<File = F>,
    {
        let disk_path = disk_path.as_ref();
        // Verify archive is open for writing before opening the input file.
        self.writer()?;
        let mut reader = performed(access, disk_path, access.open_read(disk_path))?;
        let mut scratch = vec![0_u8; STREAM_BUFFER_SIZE];
        let mut started = false;
        let result = (|| -> Result<(), CompressError> {
            let writer = self.writer()?;
            writer.start_file(
                entry_name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )?;
            started = true;
            loop {
                match reader.read(&mut scratch) {
                    Ok(0) => return Ok(()),
                    Ok(count) => {
                        writer.write_all(&scratch[..count])?;
                    }
                    Err(read_error) => {
                        return Err(map_io_error(access, disk_path, read_error));
                    }
                }
            }
        })();
        let _ = access.discard_file(reader);
        if result.is_err() && started {
            self.abort_with(access);
        }
        result
    }

    /// Adds `content` as a DEFLATE text entry.
    ///
    /// # Errors
    ///
    /// As [`Self::add_bytes`].
    pub fn add_text(&mut self, entry_name: &str, content: &str) -> Result<(), CompressError> {
        self.add_bytes(entry_name, content.as_bytes(), false)
    }

    /// Adds `content` as a STORED text entry.
    ///
    /// # Errors
    ///
    /// As [`Self::add_bytes`].
    pub fn add_stored_text(
        &mut self,
        entry_name: &str,
        content: &str,
    ) -> Result<(), CompressError> {
        self.add_bytes(entry_name, content.as_bytes(), true)
    }

    /// Adds `data` as a STORED entry.
    ///
    /// # Errors
    ///
    /// As [`Self::add_bytes`].
    pub fn add_stored_bytes(&mut self, entry_name: &str, data: &[u8]) -> Result<(), CompressError> {
        self.add_bytes(entry_name, data, true)
    }

    /// The number of entries of an archive open for reading.
    ///
    /// # Errors
    ///
    /// `INVALID_ARGUMENT` when the archive is not open for reading.
    pub fn entry_count(&mut self) -> Result<usize, CompressError> {
        Ok(self.reader()?.len())
    }

    /// The name of the entry at `index`.
    ///
    /// # Errors
    ///
    /// `INVALID_ARGUMENT` when the archive is not open for reading;
    /// `NOT_FOUND` for an index past the last entry.
    pub fn entry_name(&mut self, index: usize) -> Result<String, CompressError> {
        Ok(self.reader()?.by_index(index)?.name()?.into_owned())
    }

    /// The uncompressed bytes of `entry_name`.
    ///
    /// The size declared in the entry's header is not trusted for
    /// pre-allocation: a forged header could claim any size.
    ///
    /// # Errors
    ///
    /// `INVALID_ARGUMENT` when the archive is not open for reading;
    /// `NOT_FOUND` for a missing entry; `CORRUPT_DATA` / `IO_ERROR` when
    /// reading fails.
    pub fn extract_bytes(&mut self, entry_name: &str) -> Result<Vec<u8>, CompressError> {
        let entry = self.reader()?.by_name(entry_name)?;
        read_bounded(entry, MAX_DECOMPRESSED_BYTES)?
    }

    /// The text of `entry_name`, decoded as UTF-8.
    ///
    /// # Errors
    ///
    /// As [`Self::extract_bytes`]; `CORRUPT_DATA` when the entry is not UTF-8.
    pub fn extract_text(&mut self, entry_name: &str) -> Result<String, CompressError> {
        String::from_utf8(self.extract_bytes(entry_name)?)
            .map_err(|e| CompressError::corrupt("error.invalid_utf8.message", e.to_string()))
    }

    /// Streams the entry `entry_name` to `disk_path` through a staged host
    /// file, enforcing [`MAX_DECOMPRESSED_BYTES`].
    ///
    /// # Errors
    ///
    /// `POLICY_DENIED` when the policy does not allow writing `disk_path` or
    /// its missing parent directory; `LIMIT_EXCEEDED`, `NOT_FOUND`,
    /// `CORRUPT_DATA`, or `IO_ERROR`.
    pub fn extract_file<A>(
        &mut self,
        entry_name: &str,
        disk_path: impl AsRef<Path>,
        access: &A,
    ) -> Result<(), CompressError>
    where
        A: FileAccess<File = F>,
    {
        let path = disk_path.as_ref();
        let mut entry = self.reader()?.by_name(entry_name)?;
        let mut outfile = create_staged_file(access, path)?;
        match copy_bounded_streaming(&mut entry, &mut outfile, MAX_DECOMPRESSED_BYTES) {
            Ok(_) => performed(access, path, access.commit_file(outfile)),
            Err(error) => {
                let _ = access.discard_file(outfile);
                Err(error)
            }
        }
    }

    /// Extracts every entry into `destination_dir`. An entry whose name
    /// would leave the directory (Zip Slip) or is a symbolic link is
    /// `ZIP_SLIP`, and every directory and file written goes through `access`.
    ///
    /// # Errors
    ///
    /// `ZIP_SLIP`, `POLICY_DENIED`, `INVALID_ARGUMENT` when the archive is not
    /// open for reading, `LIMIT_EXCEEDED`, and the errors of reading and writing.
    pub fn extract_all<A>(
        &mut self,
        destination_dir: impl AsRef<Path>,
        access: &A,
    ) -> Result<(), CompressError>
    where
        A: FileAccess<File = F>,
    {
        self.extract_all_within(destination_dir.as_ref(), access, MAX_DECOMPRESSED_BYTES)
    }

    /// [`Self::extract_all`] with `limit` bytes for all entries together.
    /// Symbolic-link entries are refused as `ZIP_SLIP`; Unix permission bits
    /// recorded in the archive are never applied; entries are streamed into
    /// staged files and discarded if an entry exceeds `limit`.
    fn extract_all_within<A>(
        &mut self,
        dest: &Path,
        access: &A,
        limit: u64,
    ) -> Result<(), CompressError>
    where
        A: FileAccess<File = F>,
    {
        let mut budget = limit;
        let archive = self.reader()?;
        for index in 0..archive.len() {
            let mut file = archive.by_index(index)?;
            let name = file.name()?.into_owned();
            if file.is_symlink() {
                return Err(CompressError::zip_slip(&name));
            }
            let enclosed = file
                .enclosed_name()
                .ok_or_else(|| CompressError::zip_slip(&name))?;
            let outpath = dest.join(&enclosed);
            if !outpath.starts_with(dest) {
                return Err(CompressError::zip_slip(&name));
            }
            if file.is_dir() {
                performed(access, &outpath, access.create_dir_all(&outpath))?;
            } else {
                let mut outfile = create_staged_file(access, &outpath)?;
                match copy_bounded_streaming(&mut file, &mut outfile, budget) {
                    Ok(written) => {
                        performed(access, &outpath, access.commit_file(outfile))?;
                        budget -= written;
                    }
                    Err(error) => {
                        let _ = access.discard_file(outfile);
                        if error.code == CODE_LIMIT_EXCEEDED {
                            return Err(CompressError::limit_exceeded(limit));
                        }
                        return Err(error);
                    }
                }
            }
        }
        Ok(())
    }

    /// Finishes an archive being written (central directory) and commits the
    /// staged file, or closes a read handle; closing an already-closed handle
    /// succeeds.
    ///
    /// # Errors
    ///
    /// `IO_ERROR` or `POLICY_DENIED` when finishing or publishing fails.
    pub fn close_with<A>(&mut self, access: &A) -> Result<(), CompressError>
    where
        A: FileAccess<File = F>,
    {
        let mode = std::mem::replace(&mut self.mode, ZipMode::Closed);
        match mode {
            ZipMode::Writing(Some(writer)) => {
                let file = writer.finish()?;
                performed(access, &self.path, access.commit_file(file))
            }
            ZipMode::Reading(archive) => {
                let file = archive.into_inner();
                performed(access, &self.path, access.discard_file(file))
            }
            ZipMode::Writing(None) | ZipMode::Closed => Ok(()),
        }
    }

    /// Discards an archive being written (leaving the destination untouched)
    /// or closes a read handle.
    pub fn abort_with<A>(&mut self, access: &A)
    where
        A: FileAccess<File = F>,
    {
        let mode = std::mem::replace(&mut self.mode, ZipMode::Closed);
        match mode {
            ZipMode::Writing(Some(writer)) => {
                if let Ok(file) = writer.finish() {
                    let _ = access.discard_file(file);
                }
            }
            ZipMode::Reading(archive) => {
                let file = archive.into_inner();
                let _ = access.discard_file(file);
            }
            ZipMode::Writing(None) | ZipMode::Closed => {}
        }
    }
}

#[cfg(test)]
mod tests;
