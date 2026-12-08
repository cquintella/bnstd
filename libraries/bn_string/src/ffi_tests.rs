// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Unit tests for `bn_string` FFI guards: null context, truncated host table,
//! unsupported ABI version, null destructors, and `ALLOCATION_TOO_LARGE` stop
//! reporting without touching `bn_rt`.

use std::ffi::{CStr, c_char, c_void};
use std::mem::{align_of, offset_of, size_of};
use std::ptr;

use bn_abi::HOST_ERR_INVALID_INPUT;

use crate::abi_types::{
    ABI_VERSION, BN_OK, BN_STOP, BnLibraryDestructor, HOST_STRING_MAX_BYTES, bn_ctx, bn_host_v1,
    bn_library_info, bn_report,
};

use super::{
    bn_string_native_to_number_kind, bn_string_string_concat, bn_string_string_destroy,
    bn_string_string_len, bn_string_string_new, bn_string_tokenizer_destroy,
};

extern "C" fn stub_allows(_: *mut c_void, _: *const c_char) -> i32 {
    0
}
extern "C" fn stub_console_write(_: *mut c_void, _: *const u8, _: i64) -> i32 {
    0
}
extern "C" fn stub_console_flush(_: *mut c_void) -> i32 {
    0
}
extern "C" fn stub_file_open_append(_: *mut c_void, _: *const c_char, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn stub_file_write(_: *mut c_void, _: u64, _: *const u8, _: i64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn stub_file_close(_: *mut c_void, _: u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn stub_timestamp_ms(_: *mut c_void) -> i64 {
    0
}
extern "C" fn stub_invoke(_: *mut c_void, _: u64, _: *const u64, _: i64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn stub_arc_register(
    _: *mut c_void,
    _: *const c_char,
    _: *mut c_void,
    _: Option<BnLibraryDestructor>,
) -> u64 {
    0
}
extern "C" fn stub_arc_resolve(_: *mut c_void, _: u64, _: *const c_char) -> *mut c_void {
    ptr::null_mut()
}
extern "C" fn stub_arc_retain(_: *mut c_void, _: u64) -> i32 {
    -1
}
extern "C" fn stub_arc_release(_: *mut c_void, _: u64) -> i32 {
    -1
}
extern "C" fn stub_string_bytes(
    _: *mut c_void,
    _: *const c_char,
    out_bytes: *mut *const u8,
    out_len: *mut u64,
) -> i32 {
    #[allow(unsafe_code, reason = "test stub writes non-null out pointers")]
    if !out_bytes.is_null() {
        // SAFETY: test caller passed a valid out pointer.
        unsafe {
            *out_bytes = b"hello".as_ptr();
        }
    }
    #[allow(unsafe_code, reason = "test stub writes non-null out pointers")]
    if !out_len.is_null() {
        // SAFETY: test caller passed a valid out pointer.
        unsafe {
            *out_len = 5;
        }
    }
    BN_OK
}
extern "C" fn stub_string_new(_: *mut c_void, _: *const u8, _: i64, out: *mut *mut c_char) -> i32 {
    #[allow(unsafe_code, reason = "test stub clears out pointer")]
    if !out.is_null() {
        // SAFETY: test caller passed a valid out pointer.
        unsafe {
            *out = ptr::null_mut();
        }
    }
    HOST_ERR_INVALID_INPUT
}
extern "C" fn stub_string_release(_: *mut c_void, _: *mut c_char) -> i32 {
    BN_OK
}
extern "C" fn stub_file_open(_: *mut c_void, _: *const c_char, _: i32, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn stub_file_read(_: *mut c_void, _: u64, _: *mut u8, _: i64, _: *mut i64) -> i32 {
    HOST_ERR_INVALID_INPUT
}

fn minimal_host_table() -> bn_host_v1 {
    bn_host_v1 {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_host_v1>()).unwrap_or(0),
        allows: stub_allows,
        console_write: stub_console_write,
        console_flush: stub_console_flush,
        file_open_append: stub_file_open_append,
        file_write: stub_file_write,
        file_close: stub_file_close,
        timestamp_ms: stub_timestamp_ms,
        invoke: stub_invoke,
        arc_register: stub_arc_register,
        arc_resolve: stub_arc_resolve,
        arc_retain: stub_arc_retain,
        arc_release: stub_arc_release,
        string_bytes: stub_string_bytes,
        string_new: stub_string_new,
        string_release: stub_string_release,
        file_open: stub_file_open,
        file_read: stub_file_read,
    }
}

fn empty_report() -> bn_report {
    bn_report {
        code: BN_OK,
        operation: ptr::null_mut(),
        message: ptr::null_mut(),
        cause: ptr::null_mut(),
    }
}

fn make_ctx(host: *const bn_host_v1, report: *mut bn_report) -> bn_ctx {
    bn_ctx {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_ctx>()).unwrap_or(0),
        host,
        host_context: ptr::null_mut(),
        copy: ptr::null_mut(),
        report,
    }
}

#[test]
fn null_context_and_null_destructors_never_panic() {
    bn_string_string_destroy(ptr::null_mut());
    bn_string_tokenizer_destroy(ptr::null_mut());
    assert_eq!(
        bn_string_string_len(ptr::null(), 1),
        0,
        "null ctx returns 0 length"
    );
    assert_eq!(
        bn_string_native_to_number_kind(ptr::null(), ptr::null()),
        0,
        "null ctx returns NA kind"
    );
    assert_eq!(
        bn_string_string_new(ptr::null(), ptr::null()),
        0,
        "null ctx returns handle 0"
    );
    let mut handle: u64 = 99;
    let status = bn_string_string_concat(ptr::null(), 1, ptr::null(), &raw mut handle);
    assert_eq!(status, BN_STOP, "null ctx concat fails closed with BN_STOP");
    assert_eq!(handle, 0, "handle cleared on refusal");
}

#[test]
fn truncated_host_table_and_wrong_abi_are_refused() {
    let mut host = minimal_host_table();
    host.size = 16; // far smaller than string_bytes slot
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);

    let mut handle: u64 = 7;
    let status = bn_string_string_concat(&raw const ctx, 1, ptr::null(), &raw mut handle);
    assert_eq!(status, BN_STOP, "truncated host table is refused");
    assert_eq!(handle, 0, "handle cleared on truncated table");
    assert_eq!(report.code, BN_STOP, "report code set to BN_STOP");
    assert!(!report.message.is_null(), "report message populated");
    #[allow(unsafe_code, reason = "verifies static C string written into report")]
    // SAFETY: `record_stop` wrote a static NUL-terminated string into `report.message`.
    let message = unsafe { CStr::from_ptr(report.message) }
        .to_str()
        .unwrap_or_default();
    assert_eq!(
        message, "ALLOCATION_TOO_LARGE",
        "stop diagnostic names ALLOCATION_TOO_LARGE"
    );

    // Unsupported ABI version
    let mut wrong_abi_host = minimal_host_table();
    wrong_abi_host.abi_version = ABI_VERSION + 1;
    let ctx_bad = make_ctx(&raw const wrong_abi_host, &raw mut report);
    assert_eq!(
        bn_string_native_to_number_kind(&raw const ctx_bad, ptr::null()),
        0,
        "wrong host ABI returns NA"
    );
}

#[test]
fn failed_arc_registration_drops_payload_and_returns_zero() {
    let host = minimal_host_table();
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    let handle = bn_string_string_new(&raw const ctx, ptr::null());
    assert_eq!(
        handle, 0,
        "arc_register returning 0 yields handle 0 cleanly"
    );
}

#[test]
fn library_info_exports_abi_zero_and_non_zero_interface_hash() {
    let info = crate::bn_string_library_info;
    assert_eq!(info.abi_version, ABI_VERSION, "library info serves ABI 0");
    assert_ne!(
        info.interface_hash, [0u8; 32],
        "interface hash computed from BNString.bn + BNString.binding is non-zero"
    );
}

#[test]
fn abi_types_layout_matches_bn_abi_exactly() {
    assert_eq!(ABI_VERSION, bn_abi::ABI_VERSION, "ABI_VERSION matches");
    assert_eq!(BN_OK, bn_abi::BN_OK, "BN_OK matches");
    assert_eq!(BN_STOP, bn_abi::BN_STOP, "BN_STOP matches");
    assert_eq!(
        HOST_STRING_MAX_BYTES,
        bn_abi::HOST_STRING_MAX_BYTES,
        "HOST_STRING_MAX_BYTES matches"
    );
    assert_eq!(
        size_of::<bn_ctx>(),
        size_of::<bn_abi::bn_ctx>(),
        "bn_ctx size"
    );
    assert_eq!(
        align_of::<bn_ctx>(),
        align_of::<bn_abi::bn_ctx>(),
        "bn_ctx align"
    );
    assert_eq!(
        size_of::<bn_report>(),
        size_of::<bn_abi::bn_report>(),
        "bn_report size"
    );
    assert_eq!(
        align_of::<bn_report>(),
        align_of::<bn_abi::bn_report>(),
        "bn_report align"
    );
    assert_eq!(
        size_of::<bn_host_v1>(),
        size_of::<bn_abi::bn_host_v1>(),
        "bn_host_v1 size"
    );
    assert_eq!(
        align_of::<bn_host_v1>(),
        align_of::<bn_abi::bn_host_v1>(),
        "bn_host_v1 align"
    );
    assert_eq!(
        size_of::<bn_library_info>(),
        size_of::<bn_abi::bn_library_info>(),
        "bn_library_info size"
    );
    assert_eq!(
        offset_of!(bn_ctx, host),
        offset_of!(bn_abi::bn_ctx, host),
        "bn_ctx.host offset"
    );
    assert_eq!(
        offset_of!(bn_ctx, host_context),
        offset_of!(bn_abi::bn_ctx, host_context),
        "bn_ctx.host_context offset"
    );
    assert_eq!(
        offset_of!(bn_ctx, report),
        offset_of!(bn_abi::bn_ctx, report),
        "bn_ctx.report offset"
    );
    assert_eq!(
        offset_of!(bn_host_v1, arc_register),
        offset_of!(bn_abi::bn_host_v1, arc_register),
        "bn_host_v1.arc_register offset"
    );
    assert_eq!(
        offset_of!(bn_host_v1, arc_resolve),
        offset_of!(bn_abi::bn_host_v1, arc_resolve),
        "bn_host_v1.arc_resolve offset"
    );
    assert_eq!(
        offset_of!(bn_host_v1, string_bytes),
        offset_of!(bn_abi::bn_host_v1, string_bytes),
        "bn_host_v1.string_bytes offset"
    );
    assert_eq!(
        offset_of!(bn_host_v1, string_new),
        offset_of!(bn_abi::bn_host_v1, string_new),
        "bn_host_v1.string_new offset"
    );
    assert_eq!(
        offset_of!(bn_host_v1, string_release),
        offset_of!(bn_abi::bn_host_v1, string_release),
        "bn_host_v1.string_release offset"
    );
}
