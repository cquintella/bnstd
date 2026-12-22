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
