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
use std::fs::File;
use std::io::{self, Read, Write};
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

/// The most bytes one decompression may produce: one call of `Inflate` or
/// `Gunzip`, one extracted entry, or all entries of one `ExtractAll`
/// (bncompress.md, "Limits").
pub const MAX_DECOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;

/// The file access of the calling backend under its execution policy. Both
/// backends implement it with `bn_rt::FsPolicy`, whose rooted operations
/// never follow a symlink.
pub trait FileAccess {
    /// `Ok` when `path` may be read (`write == false`) or written
    /// (`write == true`), otherwise the policy's reason, which becomes the
    /// `Cause` of the `Error`.
    ///
    /// # Errors
    ///
    /// The policy's reason when it denies `path`.
    fn check(&self, path: &Path, write: bool) -> Result<(), String>;
    /// Opens `path` for reading.
    ///
    /// # Errors
    ///
    /// The refusal of the policy or the system error.
    fn open_read(&self, path: &Path) -> io::Result<File>;
    /// Creates or truncates `path` for writing.
    ///
    /// # Errors
    ///
    /// The refusal of the policy or the system error.
    fn create(&self, path: &Path) -> io::Result<File>;
    /// Creates the directory `path` and its missing ancestors.
    ///
    /// # Errors
    ///
    /// The refusal of the policy or the system error.
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;
    /// Removes the regular file `path`.
    ///
    /// # Errors
    ///
    /// The refusal of the policy or the system error.
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    /// Whether `error` is a refusal of the policy (a symlink, a path outside
    /// the roots), reported as `POLICY_DENIED`, not an I/O error.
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

/// Applies the policy to `path`, turning a denial into `POLICY_DENIED`.
fn authorize(access: &dyn FileAccess, path: &Path, write: bool) -> Result<(), CompressError> {
    access
        .check(path, write)
        .map_err(|reason| CompressError::policy_denied(path, reason))
}

/// Creates the missing parent directories of `path` after the policy allows
/// writing the nearest one.
fn create_parent(access: &dyn FileAccess, path: &Path) -> Result<(), CompressError> {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() && !parent.exists() => {
            authorize(access, parent, true)?;
            performed(access, parent, access.create_dir_all(parent))
        }
        _ => Ok(()),
    }
}

/// The outcome of an operation of `access` on `path`: a refusal of the
/// policy (a symlink on the way, a path outside the roots) is
/// `POLICY_DENIED`; any other failure is the I/O error.
fn performed<T>(
    access: &dyn FileAccess,
    path: &Path,
    result: io::Result<T>,
) -> Result<T, CompressError> {
    result.map_err(|error| {
        if access.is_refusal(&error) {
            CompressError::policy_denied(path, error.to_string())
        } else {
            error.into()
        }
    })
}

/// Creates or truncates `path` for writing, with its missing parents.
fn create_file(access: &dyn FileAccess, path: &Path) -> Result<File, CompressError> {
    create_parent(access, path)?;
    authorize(access, path, true)?;
    performed(access, path, access.create(path))
}

/// Reads all of `path`.
fn read_file(access: &dyn FileAccess, path: &Path) -> Result<Vec<u8>, CompressError> {
    authorize(access, path, false)?;
    let mut content = Vec::new();
    performed(access, path, access.open_read(path))?.read_to_end(&mut content)?;
    Ok(content)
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
pub enum ZipMode {
    Reading(Box<zip::ZipArchive<File>>),
    Writing(Option<Box<zip::ZipWriter<File>>>),
    Closed,
}

/// An open ZIP archive, read or written through the caller's policy.
pub struct ZipArchiveHandle {
    mode: ZipMode,
    path: PathBuf,
}

impl std::fmt::Debug for ZipArchiveHandle {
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

impl ZipArchiveHandle {
    /// A handle that holds no file: the state of an object made by `NEW`
    /// before `Create` or `Open`, and of every handle after `Close`.
    #[must_use]
    pub const fn closed() -> Self {
        Self {
            mode: ZipMode::Closed,
            path: PathBuf::new(),
        }
    }

    /// Creates (or truncates) the archive at `path` for writing.
    ///
    /// # Errors
    ///
    /// `POLICY_DENIED` when the policy does not allow writing `path` or its
    /// missing parent directory; `IO_ERROR` / `NOT_FOUND` from the system.
    pub fn create(path: impl AsRef<Path>, access: &dyn FileAccess) -> Result<Self, CompressError> {
        let path = path.as_ref().to_path_buf();
        let file = create_file(access, &path)?;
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
    pub fn open(path: impl AsRef<Path>, access: &dyn FileAccess) -> Result<Self, CompressError> {
        let path = path.as_ref().to_path_buf();
        authorize(access, &path, false)?;
        let file = performed(access, &path, access.open_read(&path))?;
        let archive = zip::ZipArchive::new(file)?;
        Ok(Self {
            mode: ZipMode::Reading(Box::new(archive)),
            path,
        })
    }

    fn writer(&mut self) -> Result<&mut zip::ZipWriter<File>, CompressError> {
        match &mut self.mode {
            ZipMode::Writing(Some(writer)) => Ok(writer.as_mut()),
            ZipMode::Writing(None) | ZipMode::Closed => {
                Err(CompressError::state("error.archive_closed.message"))
            }
            ZipMode::Reading(_) => Err(CompressError::state("error.archive_reading.message")),
        }
    }

    fn reader(&mut self) -> Result<&mut zip::ZipArchive<File>, CompressError> {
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

    /// Adds the file at `disk_path` as `entry_name` (DEFLATE).
    ///
    /// # Errors
    ///
    /// `POLICY_DENIED` when the policy does not allow reading `disk_path`;
    /// otherwise as [`Self::add_bytes`] and the read.
    pub fn add_file(
        &mut self,
        entry_name: &str,
        disk_path: impl AsRef<Path>,
        access: &dyn FileAccess,
    ) -> Result<(), CompressError> {
        let disk_path = disk_path.as_ref();
        self.writer()?;
        let content = read_file(access, disk_path)?;
        self.add_bytes(entry_name, &content, false)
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

    /// Writes the entry `entry_name` to `disk_path`.
    ///
    /// # Errors
    ///
    /// `POLICY_DENIED` when the policy does not allow writing `disk_path` or
    /// its missing parent directory; otherwise as [`Self::extract_bytes`] and
    /// the write.
    pub fn extract_file(
        &mut self,
        entry_name: &str,
        disk_path: impl AsRef<Path>,
        access: &dyn FileAccess,
    ) -> Result<(), CompressError> {
        let path = disk_path.as_ref();
        let bytes = self.extract_bytes(entry_name)?;
        create_file(access, path)?.write_all(&bytes)?;
        Ok(())
    }

    /// Extracts every entry into `destination_dir`. An entry whose name
    /// would leave the directory (Zip Slip) is `ZIP_SLIP`, and every
    /// directory and file written goes through `access`.
    ///
    /// # Errors
    ///
    /// `ZIP_SLIP`, `POLICY_DENIED`, `INVALID_ARGUMENT` when the archive is not
    /// open for reading, and the errors of reading and writing.
    pub fn extract_all(
        &mut self,
        destination_dir: impl AsRef<Path>,
        access: &dyn FileAccess,
    ) -> Result<(), CompressError> {
        self.extract_all_within(destination_dir.as_ref(), access, MAX_DECOMPRESSED_BYTES)
    }

    /// [`Self::extract_all`] with `limit` bytes for all entries together. The
    /// Unix mode an entry records is never applied: a created file or
    /// directory has the mode the process umask leaves, so an archive cannot
    /// install a setuid program. Entries already
    /// written stay when a later one fails; the file that passes `limit` is
    /// removed.
    fn extract_all_within(
        &mut self,
        requested: &Path,
        access: &dyn FileAccess,
        limit: u64,
    ) -> Result<(), CompressError> {
        let dest = requested
            .canonicalize()
            .unwrap_or_else(|_| requested.to_path_buf());
        let mut budget = limit;
        let archive = self.reader()?;
        for index in 0..archive.len() {
            let mut file = archive.by_index(index)?;
            let name = file.name()?.into_owned();
            let enclosed = file
                .enclosed_name()
                .ok_or_else(|| CompressError::zip_slip(&name))?;
            let outpath = dest.join(enclosed);
            if !outpath.starts_with(&dest) {
                return Err(CompressError::zip_slip(&name));
            }
            if file.is_dir() {
                if !outpath.exists() {
                    authorize(access, &outpath, true)?;
                    performed(access, &outpath, access.create_dir_all(&outpath))?;
                }
            } else {
                let mut outfile = create_file(access, &outpath)?;
                let written = io::copy(
                    &mut (&mut file).take(budget.saturating_add(1)),
                    &mut outfile,
                )?;
                if written > budget {
                    drop(outfile);
                    let _ = access.remove_file(&outpath);
                    return Err(CompressError::limit_exceeded(limit));
                }
                budget -= written;
            }
        }
        Ok(())
    }

    /// Finishes an archive being written (central directory) and closes the
    /// handle; closing a handle open for reading or already closed succeeds.
    ///
    /// # Errors
    ///
    /// `IO_ERROR` when the central directory cannot be written.
    pub fn close(&mut self) -> Result<(), CompressError> {
        let mode = std::mem::replace(&mut self.mode, ZipMode::Closed);
        if let ZipMode::Writing(Some(writer)) = mode {
            writer.finish()?;
        }
        Ok(())
    }
}

impl Drop for ZipArchiveHandle {
    fn drop(&mut self) {
        // A release without `Close()` still finishes the archive; its error
        // has no caller left to receive it.
        let _ = self.close();
    }
}

#[cfg(test)]
mod tests;
