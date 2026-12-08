// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Unit tests for `bn_string` FFI guards: null context, truncated host table,
//! unsupported ABI version, null destructors, and `ALLOCATION_TOO_LARGE` stop
//! reporting without touching `bn_rt`.

use std::ffi::{CStr, c_char, c_void};
use std::mem::size_of;
use std::ptr;

use bn_abi::{
    ABI_VERSION, BN_OK, BN_STOP, BnLibraryDestructor, HOST_ERR_INVALID_INPUT, bn_ctx, bn_host_v1,
    bn_report,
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
    bn_host_v1::new(
        stub_allows,
        stub_console_write,
        stub_console_flush,
        stub_file_open_append,
        stub_file_write,
        stub_file_close,
        stub_timestamp_ms,
        stub_invoke,
        stub_arc_register,
        stub_arc_resolve,
        stub_arc_retain,
        stub_arc_release,
        stub_string_bytes,
        stub_string_new,
        stub_string_release,
        stub_file_open,
        stub_file_read,
    )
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
    let mut report = bn_report::empty();
    let ctx = bn_ctx::new(&raw const host, ptr::null_mut(), &raw mut report);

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
    let ctx_bad = bn_ctx::new(&raw const wrong_abi_host, ptr::null_mut(), &raw mut report);
    assert_eq!(
        bn_string_native_to_number_kind(&raw const ctx_bad, ptr::null()),
        0,
        "wrong host ABI returns NA"
    );
}

#[test]
fn failed_arc_registration_drops_payload_and_returns_zero() {
    let host = minimal_host_table();
    let mut report = bn_report::empty();
    let ctx = bn_ctx {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_ctx>()).unwrap_or(0),
        host: &raw const host,
        host_context: ptr::null_mut(),
        copy: ptr::null_mut(),
        report: &raw mut report,
    };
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
