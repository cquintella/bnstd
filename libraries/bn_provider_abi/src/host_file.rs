// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Policy-governed files through the host table (`value-memory-abi.md`,
//! "Library host files" and "Library private files"), shared by every
//! provider so no library copies the host-slot plumbing.
//!
//! A [`ReadFile`] is closed when dropped. A [`PrivateFile`] is a new
//! owner-only file that is *discarded* (closed and removed) when dropped
//! unless [`PrivateFile::commit`] kept it, so an error path or a panic never
//! leaves a partial result behind.

use std::cell::Cell;
use std::ffi::CString;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::mem::{offset_of, size_of};

use crate::abi_types::{
    BN_OK, BN_SEEK_CURRENT, BN_SEEK_END, BN_SEEK_START, BnDirCreateAll, BnFileClose,
    BnFileCreatePrivate, BnFileCreateStaged, BnFileDiscard, BnFileOpen, BnFileRead, BnFileSeek,
    BnFileWrite, BnPathAuthorize, HOST_ERR_ALREADY_EXISTS, HOST_ERR_BROKEN_PIPE,
    HOST_ERR_INVALID_INPUT, HOST_ERR_NOT_FOUND, HOST_ERR_PERMISSION_DENIED,
    HOST_TRANSFER_MAX_BYTES, bn_ctx, bn_host_v1,
};
use crate::host::{HostView, host_view, read_host_slot};

/// `file_open_mode` reads (`BN_FILE_OPEN_READ` of the host ABI).
const OPEN_READ: i32 = 0;
/// The handle slot a failed open leaves; `0` is never a file handle.
const NO_FILE: u64 = 0;

const SLOT_FILE_OPEN: usize = offset_of!(bn_host_v1, file_open) + size_of::<BnFileOpen>();
const SLOT_FILE_READ: usize = offset_of!(bn_host_v1, file_read) + size_of::<BnFileRead>();
const SLOT_FILE_WRITE: usize = offset_of!(bn_host_v1, file_write) + size_of::<BnFileWrite>();
const SLOT_FILE_CLOSE: usize = offset_of!(bn_host_v1, file_close) + size_of::<BnFileClose>();
const SLOT_FILE_CREATE_PRIVATE: usize =
    offset_of!(bn_host_v1, file_create_private) + size_of::<BnFileCreatePrivate>();
const SLOT_FILE_DISCARD: usize = offset_of!(bn_host_v1, file_discard) + size_of::<BnFileDiscard>();
const SLOT_PATH_AUTHORIZE: usize =
    offset_of!(bn_host_v1, path_authorize) + size_of::<BnPathAuthorize>();
const SLOT_FILE_SEEK: usize = offset_of!(bn_host_v1, file_seek) + size_of::<BnFileSeek>();
const SLOT_DIR_CREATE_ALL: usize =
    offset_of!(bn_host_v1, dir_create_all) + size_of::<BnDirCreateAll>();
const SLOT_FILE_CREATE_STAGED: usize =
    offset_of!(bn_host_v1, file_create_staged) + size_of::<BnFileCreateStaged>();

/// A host status that is not `BN_OK`: a `HOST_ERR_*` code, or
/// `HOST_ERR_INVALID_INPUT` when the table lacks the slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostFileError(pub i32);

impl HostFileError {
    /// Converts a host file error status into a standard [`io::Error`].
    #[must_use]
    pub fn into_io_error(self) -> io::Error {
        let kind = match self.0 {
            HOST_ERR_NOT_FOUND => io::ErrorKind::NotFound,
            HOST_ERR_PERMISSION_DENIED => io::ErrorKind::PermissionDenied,
            HOST_ERR_ALREADY_EXISTS => io::ErrorKind::AlreadyExists,
            HOST_ERR_INVALID_INPUT => io::ErrorKind::InvalidInput,
            HOST_ERR_BROKEN_PIPE => io::ErrorKind::BrokenPipe,
            _ => io::ErrorKind::Other,
        };
        io::Error::from(kind)
    }
}

/// The function-pointer slot at `offset`, after checking that the table
/// covers `slot_end`; `None` for a short table or a NULL slot.
#[allow(unsafe_code, reason = "C ABI: reads one validated nullable host slot")]
fn slot<F: Copy>(ctx: &bn_ctx, slot_end: usize, offset: usize) -> Option<(HostView, F)> {
    let view = host_view(ctx, slot_end)?;
    // SAFETY: `host_view` verified the table is aligned and covers `slot_end`,
    // the end of the slot at `offset`.
    let function = unsafe { read_host_slot::<F>(view.host, offset) }?;
    Some((view, function))
}

fn missing() -> HostFileError {
    HostFileError(HOST_ERR_INVALID_INPUT)
}

fn checked(status: i32) -> Result<(), HostFileError> {
    if status == BN_OK {
        Ok(())
    } else {
        Err(HostFileError(status))
    }
}

fn c_path(path: &str) -> Result<CString, HostFileError> {
    CString::new(path).map_err(|_| missing())
}

/// Opens a handle with `open`, which writes it into the slot it is given.
fn open_with(open: impl FnOnce(*mut u64) -> i32) -> Result<u64, HostFileError> {
    let mut handle = NO_FILE;
    checked(open(&raw mut handle))?;
    if handle == NO_FILE {
        return Err(missing());
    }
    Ok(handle)
}

fn write_all(ctx: &bn_ctx, handle: u64, mut bytes: &[u8]) -> Result<(), HostFileError> {
    let (view, write): (_, BnFileWrite) =
        slot(ctx, SLOT_FILE_WRITE, offset_of!(bn_host_v1, file_write)).ok_or_else(missing)?;
    while !bytes.is_empty() {
        let (chunk, rest) = bytes.split_at(bytes.len().min(HOST_TRANSFER_MAX_BYTES));
        let length = i64::try_from(chunk.len()).map_err(|_| missing())?;
        checked(write(view.host_context, handle, chunk.as_ptr(), length))?;
        bytes = rest;
    }
    Ok(())
}

fn close_slot(ctx: &bn_ctx) -> Result<(HostView, BnFileClose), HostFileError> {
    slot(ctx, SLOT_FILE_CLOSE, offset_of!(bn_host_v1, file_close)).ok_or_else(missing)
}

fn close(ctx: &bn_ctx, handle: u64) -> Result<(), HostFileError> {
    let (view, close) = close_slot(ctx)?;
    checked(close(view.host_context, handle))
}

/// A file opened for reading; closed when dropped.
#[derive(Debug)]
pub struct ReadFile<'ctx> {
    ctx: &'ctx bn_ctx,
    handle: u64,
}

impl<'ctx> ReadFile<'ctx> {
    /// Opens `path` for reading under the host's file policy.
    ///
    /// # Errors
    ///
    /// The host's `HOST_ERR_*` status (policy refusal, missing file, …).
    pub fn open(ctx: &'ctx bn_ctx, path: &str) -> Result<Self, HostFileError> {
        let path = c_path(path)?;
        close_slot(ctx)?;
        let (view, open): (_, BnFileOpen) =
            slot(ctx, SLOT_FILE_OPEN, offset_of!(bn_host_v1, file_open)).ok_or_else(missing)?;
        let handle = open_with(|out| open(view.host_context, path.as_ptr(), OPEN_READ, out))?;
        Ok(Self { ctx, handle })
    }

    /// Fills the front of `buffer`; `Ok(0)` at end of file.
    ///
    /// # Errors
    ///
    /// The host's `HOST_ERR_*` status.
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize, HostFileError> {
        let (view, read): (_, BnFileRead) =
            slot(self.ctx, SLOT_FILE_READ, offset_of!(bn_host_v1, file_read))
                .ok_or_else(missing)?;
        let window = buffer.len().min(HOST_TRANSFER_MAX_BYTES);
        let length = i64::try_from(window).map_err(|_| missing())?;
        let mut count = 0_i64;
        checked(read(
            view.host_context,
            self.handle,
            buffer.as_mut_ptr(),
            length,
            &raw mut count,
        ))?;
        // The host never reports more than it was lent; a larger count is a
        // broken host, refused rather than trusted.
        usize::try_from(count)
            .ok()
            .filter(|count| *count <= window)
            .ok_or_else(missing)
    }
}

impl Drop for ReadFile<'_> {
    fn drop(&mut self) {
        // Nothing is left to report a failed close to while dropping.
        close(self.ctx, self.handle).ok();
    }
}

/// A new owner-only file. Dropped without [`PrivateFile::commit`], it is
/// discarded: closed and removed.
#[derive(Debug)]
pub struct PrivateFile<'ctx> {
    ctx: &'ctx bn_ctx,
    handle: u64,
    /// `true` once `commit` or `discard` ended the handle.
    ended: bool,
}

impl<'ctx> PrivateFile<'ctx> {
    /// Creates `path` as a new owner-only file under the host's write policy.
    ///
    /// # Errors
    ///
    /// `HOST_ERR_ALREADY_EXISTS` when anything is at `path`, a policy
    /// refusal, or another `HOST_ERR_*` status; `HOST_ERR_INVALID_INPUT` when
    /// the host table has no `file_create_private` slot.
    pub fn create(ctx: &'ctx bn_ctx, path: &str) -> Result<Self, HostFileError> {
        let path = c_path(path)?;
        close_slot(ctx)?;
        let (view, create): (_, BnFileCreatePrivate) = slot(
            ctx,
            SLOT_FILE_CREATE_PRIVATE,
            offset_of!(bn_host_v1, file_create_private),
        )
        .ok_or_else(missing)?;
        // The discard slot is checked now, so a file is never created that
        // could not be taken back.
        let _: (_, BnFileDiscard) =
            slot(ctx, SLOT_FILE_DISCARD, offset_of!(bn_host_v1, file_discard))
                .ok_or_else(missing)?;
        let handle = open_with(|out| create(view.host_context, path.as_ptr(), out))?;
        Ok(Self {
            ctx,
            handle,
            ended: false,
        })
    }

    /// Writes all of `bytes`.
    ///
    /// # Errors
    ///
    /// The host's `HOST_ERR_*` status.
    pub fn write_all(&mut self, bytes: &[u8]) -> Result<(), HostFileError> {
        write_all(self.ctx, self.handle, bytes)
    }

    /// Keeps the file: closes it.
    ///
    /// # Errors
    ///
    /// The host refused publication. The handle is consumed either way.
    pub fn commit(mut self) -> Result<(), HostFileError> {
        self.ended = true;
        close(self.ctx, self.handle)
    }

    /// Takes the file back: closes and removes it.
    ///
    /// # Errors
    ///
    /// The host's status when the removal failed.
    pub fn discard(mut self) -> Result<(), HostFileError> {
        self.ended = true;
        discard(self.ctx, self.handle)
    }
}

fn discard(ctx: &bn_ctx, handle: u64) -> Result<(), HostFileError> {
    let (view, discard): (_, BnFileDiscard) =
        slot(ctx, SLOT_FILE_DISCARD, offset_of!(bn_host_v1, file_discard)).ok_or_else(missing)?;
    checked(discard(view.host_context, handle))
}

impl Drop for PrivateFile<'_> {
    fn drop(&mut self) {
        if !self.ended {
            // Nothing is left to report a failed discard to while dropping.
            discard(self.ctx, self.handle).ok();
        }
    }
}

/// Asks the host whether its file policy lets this library read `path`, or
/// write it when `write`, for a library whose own engine opens the file (an
/// embedded database and its journal). Nothing is opened. The answer holds
/// for the moment of the call: open the same path afterwards without
/// following a final symbolic link.
///
/// # Errors
///
/// `HOST_ERR_PERMISSION_DENIED` when the policy refuses the path; the host's
/// other `HOST_ERR_*` status; `HOST_ERR_INVALID_INPUT` for a path with a NUL
/// byte or a host table without the slot (an older host).
pub fn authorize_path(ctx: &bn_ctx, path: &str, write: bool) -> Result<(), HostFileError> {
    let (view, authorize): (_, BnPathAuthorize) = slot(
        ctx,
        SLOT_PATH_AUTHORIZE,
        offset_of!(bn_host_v1, path_authorize),
    )
    .ok_or_else(missing)?;
    let path = c_path(path)?;
    checked(authorize(
        view.host_context,
        path.as_ptr(),
        i32::from(write),
    ))
}

/// Creates `path` and any missing parent directories under the host's write
/// policy without following symbolic links.
///
/// # Errors
///
/// `HOST_ERR_PERMISSION_DENIED`, `HOST_ERR_INVALID_INPUT`, or another
/// `HOST_ERR_*` status.
pub fn dir_create_all(ctx: &bn_ctx, path: &str) -> Result<(), HostFileError> {
    let (view, create): (_, BnDirCreateAll) = slot(
        ctx,
        SLOT_DIR_CREATE_ALL,
        offset_of!(bn_host_v1, dir_create_all),
    )
    .ok_or_else(missing)?;
    let path = c_path(path)?;
    checked(create(view.host_context, path.as_ptr()))
}

fn read_into(ctx: &bn_ctx, handle: u64, buffer: &mut [u8]) -> Result<usize, HostFileError> {
    let (view, read): (_, BnFileRead) =
        slot(ctx, SLOT_FILE_READ, offset_of!(bn_host_v1, file_read)).ok_or_else(missing)?;
    let window = buffer.len().min(HOST_TRANSFER_MAX_BYTES);
    let length = i64::try_from(window).map_err(|_| missing())?;
    let mut count = 0_i64;
    checked(read(
        view.host_context,
        handle,
        buffer.as_mut_ptr(),
        length,
        &raw mut count,
    ))?;
    usize::try_from(count)
        .ok()
        .filter(|count| *count <= window)
        .ok_or_else(missing)
}

fn seek_handle(ctx: &bn_ctx, handle: u64, pos: SeekFrom) -> Result<u64, HostFileError> {
    let (view, seek): (_, BnFileSeek) =
        slot(ctx, SLOT_FILE_SEEK, offset_of!(bn_host_v1, file_seek)).ok_or_else(missing)?;
    let (offset, whence) = match pos {
        SeekFrom::Start(offset) => (i64::try_from(offset).map_err(|_| missing())?, BN_SEEK_START),
        SeekFrom::Current(offset) => (offset, BN_SEEK_CURRENT),
        SeekFrom::End(offset) => (offset, BN_SEEK_END),
    };
    let mut out_pos = 0_u64;
    checked(seek(
        view.host_context,
        handle,
        offset,
        whence,
        &raw mut out_pos,
    ))?;
    Ok(out_pos)
}

thread_local! {
    /// Call-scoped host context active on the current thread during
    /// [`with_host_io`]. Always reset to null on scope exit (including panic).
    static ACTIVE_HOST_CTX: Cell<*const bn_ctx> = const { Cell::new(std::ptr::null()) };
}

struct ActiveCtxGuard(*const bn_ctx);

impl Drop for ActiveCtxGuard {
    fn drop(&mut self) {
        ACTIVE_HOST_CTX.with(|cell| cell.set(self.0));
    }
}

/// Binds `ctx` for the duration of `body` so a `'static` [`HostHandle`]
/// (stored inside an ARC payload such as a streaming ZIP archive) can perform
/// `Read`, `Write`, and `Seek` through the host table without ever retaining a
/// `bn_ctx` pointer across calls.
pub fn with_host_io<R>(ctx: &bn_ctx, body: impl FnOnce() -> R) -> R {
    let previous = ACTIVE_HOST_CTX.with(|cell| cell.replace(std::ptr::from_ref(ctx)));
    let _guard = ActiveCtxGuard(previous);
    body()
}

#[allow(
    unsafe_code,
    reason = "ACTIVE_HOST_CTX is bound exclusively to a live &bn_ctx on the current call stack by with_host_io"
)]
fn with_active_ctx<R>(body: impl FnOnce(&bn_ctx) -> Result<R, HostFileError>) -> io::Result<R> {
    let ptr = ACTIVE_HOST_CTX.with(Cell::get);
    if ptr.is_null() {
        return Err(io::Error::from(io::ErrorKind::BrokenPipe));
    }
    // SAFETY: `with_host_io` guarantees `ptr` points to a live `&bn_ctx` for
    // the dynamic extent of its closure on this thread and clears it on exit.
    let ctx = unsafe { &*ptr };
    body(ctx).map_err(HostFileError::into_io_error)
}

/// A `'static`, `Send` host file handle that lives across library calls (inside
/// an ARC payload) and implements [`Read`], [`Write`], and [`Seek`] whenever
/// invoked inside [`with_host_io`].
#[derive(Debug)]
pub struct HostHandle {
    handle: u64,
    staged: bool,
    ended: bool,
}

impl HostHandle {
    /// Opens `path` for reading + seeking under the host's file policy.
    ///
    /// # Errors
    ///
    /// The host's `HOST_ERR_*` status.
    pub fn open_read(ctx: &bn_ctx, path: &str) -> Result<Self, HostFileError> {
        let path = c_path(path)?;
        close_slot(ctx)?;
        let _: (_, BnFileSeek) =
            slot(ctx, SLOT_FILE_SEEK, offset_of!(bn_host_v1, file_seek)).ok_or_else(missing)?;
        let (view, open): (_, BnFileOpen) =
            slot(ctx, SLOT_FILE_OPEN, offset_of!(bn_host_v1, file_open)).ok_or_else(missing)?;
        let handle = open_with(|out| open(view.host_context, path.as_ptr(), OPEN_READ, out))?;
        Ok(Self {
            handle,
            staged: false,
            ended: false,
        })
    }

    /// Stages `path` under the host's write policy (`replace = true` atomically
    /// replaces an existing regular file on [`Self::commit`]).
    ///
    /// # Errors
    ///
    /// The host's `HOST_ERR_*` status.
    pub fn create_staged(ctx: &bn_ctx, path: &str, replace: bool) -> Result<Self, HostFileError> {
        let path = c_path(path)?;
        close_slot(ctx)?;
        let _: (_, BnFileDiscard) =
            slot(ctx, SLOT_FILE_DISCARD, offset_of!(bn_host_v1, file_discard))
                .ok_or_else(missing)?;
        let _: (_, BnFileSeek) =
            slot(ctx, SLOT_FILE_SEEK, offset_of!(bn_host_v1, file_seek)).ok_or_else(missing)?;
        let (view, create): (_, BnFileCreateStaged) = slot(
            ctx,
            SLOT_FILE_CREATE_STAGED,
            offset_of!(bn_host_v1, file_create_staged),
        )
        .ok_or_else(missing)?;
        let handle =
            open_with(|out| create(view.host_context, path.as_ptr(), i32::from(replace), out))?;
        Ok(Self {
            handle,
            staged: true,
            ended: false,
        })
    }

    /// Closes the handle (atomically publishing a staged file).
    ///
    /// # Errors
    ///
    /// The host's `HOST_ERR_*` status.
    pub fn commit(mut self, ctx: &bn_ctx) -> Result<(), HostFileError> {
        if self.ended {
            return Ok(());
        }
        self.ended = true;
        close(ctx, self.handle)
    }

    /// Discards a staged handle without touching the destination, or closes a
    /// read handle.
    ///
    /// # Errors
    ///
    /// The host's `HOST_ERR_*` status.
    pub fn discard(mut self, ctx: &bn_ctx) -> Result<(), HostFileError> {
        if self.ended {
            return Ok(());
        }
        self.ended = true;
        if self.staged {
            discard(ctx, self.handle)
        } else {
            close(ctx, self.handle)
        }
    }
}

impl Read for HostHandle {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.ended {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        let handle = self.handle;
        with_active_ctx(|ctx| read_into(ctx, handle, buf))
    }
}

impl Write for HostHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.ended {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        let handle = self.handle;
        with_active_ctx(|ctx| write_all(ctx, handle, buf))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for HostHandle {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if self.ended {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        let handle = self.handle;
        with_active_ctx(|ctx| seek_handle(ctx, handle, pos))
    }
}

impl Drop for HostHandle {
    fn drop(&mut self) {
        if !self.ended {
            let handle = self.handle;
            let staged = self.staged;
            self.ended = true;
            with_active_ctx(|ctx| {
                if staged {
                    discard(ctx, handle)
                } else {
                    close(ctx, handle)
                }
            })
            .ok();
        }
    }
}
