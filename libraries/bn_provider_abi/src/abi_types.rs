// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Pure `#[repr(C)]` ABI-0 layout types matching `bn_abi` without linking
//! host-owned `#[no_mangle]` symbols (`bn_report_set`, `bn_abi_verify_layout`)
//! into `libbn_log.a` or `libbn_log.dylib`.
//!
//! Layout equivalence (size, alignment, constants, and every field offset)
//! against `basicnext/crates/bn_abi` is verified in `ffi_tests.rs`.

use std::ffi::{c_char, c_void};
use std::io;

pub const ABI_VERSION: u32 = 0;
pub const BN_OK: i32 = 0;
pub const BN_NULL_ARGUMENT: i32 = 1;
pub const BN_STOP: i32 = 3;
/// The status of a provider call whose body panicked: neither `BN_OK` nor
/// `BN_STOP`, so the host stops with `LIBRARY_CONTRACT_BROKEN`
/// (`value-memory-abi.md`, "Native member result statuses").
pub const BN_PANICKED: i32 = 2;
pub const HOST_STRING_MAX_BYTES: usize = 16 * 1024 * 1024;
pub const HOST_TRANSFER_MAX_BYTES: usize = 1024 * 1024;

pub const HOST_ERR_NOT_FOUND: i32 = -1;
pub const HOST_ERR_PERMISSION_DENIED: i32 = -2;
pub const HOST_ERR_INVALID_INPUT: i32 = -3;
pub const HOST_ERR_ALREADY_EXISTS: i32 = -4;
pub const HOST_ERR_IS_A_DIRECTORY: i32 = -5;
pub const HOST_ERR_BROKEN_PIPE: i32 = -6;
pub const HOST_ERR_TIMED_OUT: i32 = -7;
pub const HOST_ERR_INTERRUPTED: i32 = -8;
pub const HOST_ERR_WRITE_ZERO: i32 = -9;

/// Reconstructs an [`io::Error`] from a `bn_host_v1` callback status code,
/// matching `bn_abi::io_error_from_host_status`.
#[must_use]
pub fn io_error_from_host_status(status: i32, default_kind: io::ErrorKind) -> io::Error {
    let kind = match status {
        HOST_ERR_NOT_FOUND => io::ErrorKind::NotFound,
        HOST_ERR_PERMISSION_DENIED => io::ErrorKind::PermissionDenied,
        HOST_ERR_INVALID_INPUT => io::ErrorKind::InvalidInput,
        HOST_ERR_ALREADY_EXISTS => io::ErrorKind::AlreadyExists,
        HOST_ERR_IS_A_DIRECTORY => io::ErrorKind::IsADirectory,
        HOST_ERR_BROKEN_PIPE => io::ErrorKind::BrokenPipe,
        HOST_ERR_TIMED_OUT => io::ErrorKind::TimedOut,
        HOST_ERR_INTERRUPTED => io::ErrorKind::Interrupted,
        HOST_ERR_WRITE_ZERO => io::ErrorKind::WriteZero,
        _ => default_kind,
    };
    io::Error::from(kind)
}

#[allow(non_camel_case_types, reason = "C ABI struct name")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct bn_report {
    pub code: i32,
    pub operation: *mut c_char,
    pub message: *mut c_char,
    pub cause: *mut c_char,
    /// `Error.Domain` of a forwarded `Error`; null for a failure of the library
    /// itself, whose domain the host supplies.
    pub domain: *mut c_char,
}

#[allow(non_camel_case_types, reason = "C ABI struct name")]
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct bn_library_info {
    pub abi_version: u32,
    pub interface_hash: [u8; 32],
}

pub type BnAllows = extern "C" fn(*mut c_void, *const c_char) -> i32;
pub type BnConsoleWrite = extern "C" fn(*mut c_void, *const u8, i64) -> i32;
pub type BnConsoleFlush = extern "C" fn(*mut c_void) -> i32;
pub type BnFileOpenAppend = extern "C" fn(*mut c_void, *const c_char, *mut u64) -> i32;
pub type BnFileWrite = extern "C" fn(*mut c_void, u64, *const u8, i64) -> i32;
pub type BnFileClose = extern "C" fn(*mut c_void, u64) -> i32;
pub type BnTimestampMs = extern "C" fn(*mut c_void) -> i64;
pub type BnInvoke = extern "C" fn(*mut c_void, u64, *const u64, i64) -> i32;
pub type BnLibraryDestructor = extern "C" fn(*mut c_void);
pub type BnArcRegister =
    extern "C" fn(*mut c_void, *const c_char, *mut c_void, Option<BnLibraryDestructor>) -> u64;
pub type BnArcResolve = extern "C" fn(*mut c_void, u64, *const c_char) -> *mut c_void;
pub type BnArcRetain = extern "C" fn(*mut c_void, u64) -> i32;
pub type BnArcRelease = extern "C" fn(*mut c_void, u64) -> i32;
pub type BnStringBytes = extern "C" fn(*mut c_void, *const c_char, *mut *const u8, *mut u64) -> i32;
pub type BnStringNew = extern "C" fn(*mut c_void, *const u8, i64, *mut *mut c_char) -> i32;
pub type BnStringRelease = extern "C" fn(*mut c_void, *mut c_char) -> i32;
pub type BnFileOpen = extern "C" fn(*mut c_void, *const c_char, i32, *mut u64) -> i32;
pub type BnFileRead = extern "C" fn(*mut c_void, u64, *mut u8, i64, *mut i64) -> i32;
/// `file_create_private`: stages a new owner-only file for publication on close.
pub type BnFileCreatePrivate = extern "C" fn(*mut c_void, *const c_char, *mut u64) -> i32;
/// `file_discard`: consumes the staging handle without touching the destination.
pub type BnFileDiscard = extern "C" fn(*mut c_void, u64) -> i32;
/// Seek origins for `file_seek`.
pub const BN_SEEK_START: i32 = 0;
pub const BN_SEEK_CURRENT: i32 = 1;
pub const BN_SEEK_END: i32 = 2;

/// `path_authorize`: whether the file policy allows a path, read or write.
pub type BnPathAuthorize = extern "C" fn(*mut c_void, *const c_char, i32) -> i32;
/// `file_seek`: repositions an open file handle and writes the new byte offset.
pub type BnFileSeek = extern "C" fn(*mut c_void, u64, i64, i32, *mut u64) -> i32;
/// `dir_create_all`: creates a directory tree under the live host write policy.
pub type BnDirCreateAll = extern "C" fn(*mut c_void, *const c_char) -> i32;
/// `file_create_staged`: stages an owner-only file, optionally replacing an existing regular file.
pub type BnFileCreateStaged = extern "C" fn(*mut c_void, *const c_char, i32, *mut u64) -> i32;
/// `ffi_path`: one search directory for C libraries, empty past the last one.
pub type BnFfiPath = extern "C" fn(*mut c_void, u32, *mut *mut c_char) -> i32;

/// An action for the end of a module copy, with the word given for it.
pub type BnCopyEndAction = extern "C" fn(u64);
/// `copy_at_end`: runs an action when the module copy of the call ends.
pub type BnCopyAtEnd = extern "C" fn(*mut c_void, Option<BnCopyEndAction>, u64) -> i32;
/// `program_directory`: the directory of the program, empty when it has no file.
pub type BnProgramDirectory = extern "C" fn(*mut c_void, *mut *mut c_char) -> i32;
/// `socket_reserve`: takes a place in the socket quota of the process. This
/// slot and the next may be kept and called with a null host, on any thread.
pub type BnSocketReserve = extern "C" fn(*mut c_void) -> i32;
/// `socket_release`: gives back a place `socket_reserve` took.
pub type BnSocketRelease = extern "C" fn(*mut c_void) -> i32;

/// ARC identity of a borrowed region at a binding parameter index, or zero.
pub type BnBorrowedRegionId = extern "C" fn(*mut c_void, u32) -> u64;

#[allow(non_camel_case_types, reason = "C ABI struct name")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct bn_host_v1 {
    pub abi_version: u32,
    pub size: u32,
    pub allows: BnAllows,
    pub console_write: BnConsoleWrite,
    pub console_flush: BnConsoleFlush,
    pub file_open_append: BnFileOpenAppend,
    pub file_write: BnFileWrite,
    pub file_close: BnFileClose,
    pub timestamp_ms: BnTimestampMs,
    pub invoke: BnInvoke,
    pub arc_register: BnArcRegister,
    pub arc_resolve: BnArcResolve,
    pub arc_retain: BnArcRetain,
    pub arc_release: BnArcRelease,
    pub string_bytes: BnStringBytes,
    pub string_new: BnStringNew,
    pub string_release: BnStringRelease,
    pub file_open: BnFileOpen,
    pub file_read: BnFileRead,
    pub file_create_private: BnFileCreatePrivate,
    pub file_discard: BnFileDiscard,
    pub path_authorize: BnPathAuthorize,
    pub file_seek: BnFileSeek,
    pub dir_create_all: BnDirCreateAll,
    pub file_create_staged: BnFileCreateStaged,
    pub ffi_path: BnFfiPath,
    pub copy_at_end: BnCopyAtEnd,
    pub program_directory: BnProgramDirectory,
    pub socket_reserve: BnSocketReserve,
    pub socket_release: BnSocketRelease,
    pub borrowed_region_id: BnBorrowedRegionId,
}

#[allow(non_camel_case_types, reason = "C ABI struct name")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct bn_ctx {
    pub abi_version: u32,
    pub size: u32,
    pub host: *const bn_host_v1,
    pub host_context: *mut c_void,
    pub copy: *mut c_void,
    pub report: *mut bn_report,
}

#[must_use]
pub const fn host_table_has_slot(host_abi_version: u32, host_size: u32, slot_end: usize) -> bool {
    host_abi_version == ABI_VERSION && (host_size as usize) >= slot_end
}

/// Tag of a [`BnCallbackValue`] (mirrors `bn_abi::callback::BnCallbackValueKind`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BnCallbackValueKind {
    Null = 0,
    Boolean = 1,
    Integer = 2,
    Float = 3,
    String = 4,
    Bytes = 5,
    Handle = 6,
    NotAvailable = 7,
    EndOfFile = 8,
}

/// Borrowed byte slice in a [`BnCallbackPayload`].
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BnCallbackBytes {
    pub data: *const u8,
    pub length: u32,
}

/// Payload union of a [`BnCallbackValue`].
#[repr(C)]
#[derive(Clone, Copy)]
pub union BnCallbackPayload {
    pub integer: i64,
    pub floating: f64,
    pub boolean: u8,
    pub bytes: BnCallbackBytes,
    pub handle: u64,
}

impl std::fmt::Debug for BnCallbackPayload {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BnCallbackPayload")
            .finish_non_exhaustive()
    }
}

/// One argument or return value crossing an asynchronous task or handler callback boundary.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BnCallbackValue {
    pub kind: BnCallbackValueKind,
    pub flags: u32,
    pub payload: BnCallbackPayload,
}

impl std::fmt::Debug for BnCallbackValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BnCallbackValue")
            .field("kind", &self.kind)
            .field("flags", &self.flags)
            .finish_non_exhaustive()
    }
}

impl BnCallbackValue {
    #[must_use]
    pub const fn null() -> Self {
        Self {
            kind: BnCallbackValueKind::Null,
            flags: 0,
            payload: BnCallbackPayload { integer: 0 },
        }
    }
}

/// Failure payload written by a [`BnCallbackFn`]. Each text is null or a host
/// `STRING` of which the receiver owns one reference.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BnCallbackError {
    pub code: u32,
    pub message: *mut c_char,
    pub message_length: u32,
    /// `Error.Domain` of the `Error` the callback returned; null when it failed
    /// without returning one.
    pub domain: *mut c_char,
    pub operation: *mut c_char,
    pub cause: *mut c_char,
}

impl BnCallbackError {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            code: 0,
            message: std::ptr::null_mut(),
            message_length: 0,
            domain: std::ptr::null_mut(),
            operation: std::ptr::null_mut(),
            cause: std::ptr::null_mut(),
        }
    }

    /// The texts, for a receiver that releases them all.
    #[must_use]
    pub const fn texts(&self) -> [*mut c_char; 4] {
        [self.message, self.domain, self.operation, self.cause]
    }
}

/// C entry point of an asynchronous task or handler callback.
pub type BnCallbackFn = extern "C" fn(
    *mut c_void,
    *const BnCallbackValue,
    u32,
    *mut BnCallbackValue,
    *mut BnCallbackError,
) -> u32;

/// Optional destructor for the host-supplied callback `context` pointer.
pub type BnCallbackDropFn = Option<extern "C" fn(*mut c_void)>;

#[cfg(target_pointer_width = "64")]
const _: () = {
    use std::mem::{align_of, offset_of, size_of};
    let _: [(); 24] = [(); size_of::<BnCallbackValue>()];
    let _: [(); 8] = [(); align_of::<BnCallbackValue>()];
    let _: [(); 0] = [(); offset_of!(BnCallbackValue, kind)];
    let _: [(); 4] = [(); offset_of!(BnCallbackValue, flags)];
    let _: [(); 8] = [(); offset_of!(BnCallbackValue, payload)];
    let _: [(); 48] = [(); size_of::<BnCallbackError>()];
    let _: [(); 8] = [(); align_of::<BnCallbackError>()];
    let _: [(); 0] = [(); offset_of!(BnCallbackError, code)];
    let _: [(); 8] = [(); offset_of!(BnCallbackError, message)];
    let _: [(); 16] = [(); offset_of!(BnCallbackError, message_length)];
    let _: [(); 24] = [(); offset_of!(BnCallbackError, domain)];
    let _: [(); 32] = [(); offset_of!(BnCallbackError, operation)];
    let _: [(); 40] = [(); offset_of!(BnCallbackError, cause)];
};
