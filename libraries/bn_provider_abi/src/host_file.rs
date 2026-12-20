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

use std::ffi::CString;
use std::mem::{offset_of, size_of};

use crate::abi_types::{
    BN_OK, BnFileClose, BnFileCreatePrivate, BnFileDiscard, BnFileOpen, BnFileRead, BnFileWrite,
    BnPathAuthorize, HOST_ERR_INVALID_INPUT, HOST_TRANSFER_MAX_BYTES, bn_ctx, bn_host_v1,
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

/// A host status that is not `BN_OK`: a `HOST_ERR_*` code, or
/// `HOST_ERR_INVALID_INPUT` when the table lacks the slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostFileError(pub i32);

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
    /// The host refused the close; the file is then discarded.
    pub fn commit(mut self) -> Result<(), HostFileError> {
        let closed = close(self.ctx, self.handle);
        if closed.is_ok() {
            self.ended = true;
        }
        closed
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
