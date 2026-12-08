// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Pure `#[repr(C)]` ABI-0 layout types matching `bn_abi` without linking the
//! host-owned `#[no_mangle]` symbols (`bn_report_set`, `bn_abi_verify_layout`)
//! into `libbn_string.a` or `libbn_string.dylib`.
//!
//! Layout equivalence (size, alignment, and every field offset) against
//! `basicnext/crates/bn_abi` is verified in `ffi_tests.rs`.

use std::ffi::{c_char, c_void};

pub(crate) const ABI_VERSION: u32 = 0;
pub(crate) const BN_OK: i32 = 0;
pub(crate) const BN_STOP: i32 = 3;
pub(crate) const HOST_STRING_MAX_BYTES: usize = 16 * 1024 * 1024;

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

pub(crate) type BnAllows = extern "C" fn(*mut c_void, *const c_char) -> i32;
pub(crate) type BnConsoleWrite = extern "C" fn(*mut c_void, *const u8, i64) -> i32;
pub(crate) type BnConsoleFlush = extern "C" fn(*mut c_void) -> i32;
pub(crate) type BnFileOpenAppend = extern "C" fn(*mut c_void, *const c_char, *mut u64) -> i32;
pub(crate) type BnFileWrite = extern "C" fn(*mut c_void, u64, *const u8, i64) -> i32;
pub(crate) type BnFileClose = extern "C" fn(*mut c_void, u64) -> i32;
pub(crate) type BnTimestampMs = extern "C" fn(*mut c_void) -> i64;
pub(crate) type BnInvoke = extern "C" fn(*mut c_void, u64, *const u64, i64) -> i32;
pub(crate) type BnLibraryDestructor = extern "C" fn(*mut c_void);
pub(crate) type BnArcRegister =
    extern "C" fn(*mut c_void, *const c_char, *mut c_void, Option<BnLibraryDestructor>) -> u64;
pub(crate) type BnArcResolve = extern "C" fn(*mut c_void, u64, *const c_char) -> *mut c_void;
pub(crate) type BnArcRetain = extern "C" fn(*mut c_void, u64) -> i32;
pub(crate) type BnArcRelease = extern "C" fn(*mut c_void, u64) -> i32;
pub(crate) type BnStringBytes =
    extern "C" fn(*mut c_void, *const c_char, *mut *const u8, *mut u64) -> i32;
pub(crate) type BnStringNew = extern "C" fn(*mut c_void, *const u8, i64, *mut *mut c_char) -> i32;
pub(crate) type BnStringRelease = extern "C" fn(*mut c_void, *mut c_char) -> i32;
pub(crate) type BnFileOpen = extern "C" fn(*mut c_void, *const c_char, i32, *mut u64) -> i32;
pub(crate) type BnFileRead = extern "C" fn(*mut c_void, u64, *mut u8, i64, *mut i64) -> i32;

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
pub(crate) const fn host_table_has_slot(
    host_abi_version: u32,
    host_size: u32,
    slot_end: usize,
) -> bool {
    host_abi_version == ABI_VERSION && (host_size as usize) >= slot_end
}
