// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Unit tests for `bn_log` FFI guards: ABI layout parity with `bn_abi`,
//! truncated `bn_ctx`/`bn_host_v1`, misaligned pointers, oversized host
//! strings, thread-local `bn_report` error isolation, and null destructors.

use std::ffi::{CStr, c_char, c_void};
use std::mem::{align_of, offset_of, size_of};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use bn_abi::HOST_ERR_INVALID_INPUT;
use bn_core_log::codes;

use crate::abi_types::{
    ABI_VERSION, BN_OK, BnLibraryDestructor, HOST_ERR_ALREADY_EXISTS, HOST_ERR_BROKEN_PIPE,
    HOST_ERR_INTERRUPTED, HOST_ERR_IS_A_DIRECTORY, HOST_ERR_NOT_FOUND, HOST_ERR_PERMISSION_DENIED,
    HOST_ERR_TIMED_OUT, HOST_ERR_WRITE_ZERO, HOST_STRING_MAX_BYTES, HOST_TRANSFER_MAX_BYTES,
    bn_ctx, bn_host_v1, bn_library_info, bn_report,
};

use super::{
    bn_log_logger_close, bn_log_logger_destroy, bn_log_logger_flush, bn_log_logger_native_access,
    bn_log_logger_native_write, bn_log_logger_new, bn_log_logger_set_level,
};

extern "C" fn stub_allows(_: *mut c_void, _: *const c_char) -> i32 {
    BN_OK
}
extern "C" fn stub_console_write(_: *mut c_void, _: *const u8, _: i64) -> i32 {
    BN_OK
}
extern "C" fn stub_console_flush(_: *mut c_void) -> i32 {
    BN_OK
}
extern "C" fn stub_file_open_append(_: *mut c_void, _: *const c_char, _: *mut u64) -> i32 {
    HOST_ERR_PERMISSION_DENIED
}
extern "C" fn stub_file_write(_: *mut c_void, _: u64, _: *const u8, _: i64) -> i32 {
    HOST_ERR_INVALID_INPUT
}
extern "C" fn stub_file_close(_: *mut c_void, _: u64) -> i32 {
    BN_OK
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
    text: *const c_char,
    out_bytes: *mut *const u8,
    out_len: *mut u64,
) -> i32 {
    if text.is_null() {
        write_bytes_len(out_bytes, out_len, ptr::null(), 0);
        return BN_OK;
    }
    #[allow(unsafe_code, reason = "test stub reads NUL-terminated static CStr")]
    // SAFETY: unit tests pass valid static C string pointers.
    let bytes = unsafe { CStr::from_ptr(text) }.to_bytes();
    write_bytes_len(
        out_bytes,
        out_len,
        bytes.as_ptr(),
        u64::try_from(bytes.len()).unwrap_or(0),
    );
    BN_OK
}
extern "C" fn stub_string_new(_: *mut c_void, _: *const u8, _: i64, out: *mut *mut c_char) -> i32 {
    #[allow(unsafe_code, reason = "test stub clears out pointer")]
    if !out.is_null() {
        // SAFETY: out was checked non-null.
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

#[allow(unsafe_code, reason = "test helper writes valid out pointers")]
fn write_bytes_len(out_bytes: *mut *const u8, out_len: *mut u64, ptr_val: *const u8, len_val: u64) {
    if !out_bytes.is_null() {
        // SAFETY: test caller passed valid out_bytes slot.
        unsafe {
            *out_bytes = ptr_val;
        }
    }
    if !out_len.is_null() {
        // SAFETY: test caller passed valid out_len slot.
        unsafe {
            *out_len = len_val;
        }
    }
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

#[allow(unsafe_code, reason = "reads NUL-terminated report text in unit tests")]
fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: `record_error` wrote a valid NUL-terminated CString pointer.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

#[test]
fn abi_types_layout_and_constants_match_bn_abi_exactly() {
    assert_eq!(ABI_VERSION, bn_abi::ABI_VERSION);
    assert_eq!(BN_OK, bn_abi::BN_OK);
    assert_eq!(HOST_STRING_MAX_BYTES, bn_abi::HOST_STRING_MAX_BYTES);
    assert_eq!(HOST_TRANSFER_MAX_BYTES, bn_abi::HOST_TRANSFER_MAX_BYTES);
    assert_eq!(HOST_ERR_NOT_FOUND, bn_abi::HOST_ERR_NOT_FOUND);
    assert_eq!(
        HOST_ERR_PERMISSION_DENIED,
        bn_abi::HOST_ERR_PERMISSION_DENIED
    );
    assert_eq!(HOST_ERR_ALREADY_EXISTS, bn_abi::HOST_ERR_ALREADY_EXISTS);
    assert_eq!(HOST_ERR_IS_A_DIRECTORY, bn_abi::HOST_ERR_IS_A_DIRECTORY);
    assert_eq!(HOST_ERR_BROKEN_PIPE, bn_abi::HOST_ERR_BROKEN_PIPE);
    assert_eq!(HOST_ERR_TIMED_OUT, bn_abi::HOST_ERR_TIMED_OUT);
    assert_eq!(HOST_ERR_INTERRUPTED, bn_abi::HOST_ERR_INTERRUPTED);
    assert_eq!(HOST_ERR_WRITE_ZERO, bn_abi::HOST_ERR_WRITE_ZERO);

    assert_eq!(size_of::<bn_ctx>(), size_of::<bn_abi::bn_ctx>());
    assert_eq!(align_of::<bn_ctx>(), align_of::<bn_abi::bn_ctx>());
    assert_eq!(size_of::<bn_report>(), size_of::<bn_abi::bn_report>());
    assert_eq!(align_of::<bn_report>(), align_of::<bn_abi::bn_report>());
    assert_eq!(size_of::<bn_host_v1>(), size_of::<bn_abi::bn_host_v1>());
    assert_eq!(align_of::<bn_host_v1>(), align_of::<bn_abi::bn_host_v1>());
    assert_eq!(
        size_of::<bn_library_info>(),
        size_of::<bn_abi::bn_library_info>()
    );
    assert_eq!(
        offset_of!(bn_host_v1, allows),
        offset_of!(bn_abi::bn_host_v1, allows)
    );
    assert_eq!(
        offset_of!(bn_host_v1, console_write),
        offset_of!(bn_abi::bn_host_v1, console_write)
    );
    assert_eq!(
        offset_of!(bn_host_v1, file_open_append),
        offset_of!(bn_abi::bn_host_v1, file_open_append)
    );
    assert_eq!(
        offset_of!(bn_host_v1, timestamp_ms),
        offset_of!(bn_abi::bn_host_v1, timestamp_ms)
    );
    assert_eq!(
        offset_of!(bn_host_v1, arc_register),
        offset_of!(bn_abi::bn_host_v1, arc_register)
    );
    assert_eq!(
        offset_of!(bn_host_v1, arc_resolve),
        offset_of!(bn_abi::bn_host_v1, arc_resolve)
    );
    assert_eq!(
        offset_of!(bn_host_v1, string_bytes),
        offset_of!(bn_abi::bn_host_v1, string_bytes)
    );
}

#[test]
fn library_info_exports_abi_zero_and_non_zero_interface_hash() {
    let info = crate::bn_log_library_info;
    assert_eq!(info.abi_version, ABI_VERSION);
    assert_ne!(info.interface_hash, [0u8; 32]);
}

#[repr(C, align(8))]
struct ShortCtx {
    abi_version: u32,
    size: u32,
}

extern "C" fn count_register(
    ctx: *mut c_void,
    _: *const c_char,
    _payload: *mut c_void,
    _destructor: Option<BnLibraryDestructor>,
) -> u64 {
    #[allow(unsafe_code, reason = "test counter pointer")]
    // SAFETY: test passes a valid AtomicUsize pointer in host_context.
    let counter = unsafe { &*ctx.cast::<AtomicUsize>() };
    counter.fetch_add(1, Ordering::SeqCst);
    0
}

#[test]
fn null_truncated_and_misaligned_inputs_fail_closed_without_panicking() {
    bn_log_logger_destroy(ptr::null_mut());

    let mut handle: u64 = 77;
    assert_eq!(
        bn_log_logger_new(
            ptr::null(),
            c"app".as_ptr(),
            c"JSON".as_ptr(),
            c"NULL".as_ptr(),
            &raw mut handle
        ),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(handle, 0);

    // 8-byte truncated ctx must not read ctx.report OOB.
    let short = ShortCtx {
        abi_version: ABI_VERSION,
        size: 8,
    };
    let short_ptr = (&raw const short).cast::<bn_ctx>();
    let mut handle2: u64 = 99;
    assert_eq!(
        bn_log_logger_new(
            short_ptr,
            c"app".as_ptr(),
            c"JSON".as_ptr(),
            c"NULL".as_ptr(),
            &raw mut handle2
        ),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(handle2, 0);

    // Misaligned out pointer must be refused before registering any ARC handle.
    let mut reg_calls = AtomicUsize::new(0);
    let mut host = minimal_host_table();
    host.arc_register = count_register;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut reg_calls).cast::<c_void>();

    let misaligned_out = ptr::without_provenance_mut::<u64>(1);
    assert_eq!(
        bn_log_logger_new(
            &raw const ctx,
            c"app".as_ptr(),
            c"JSON".as_ptr(),
            c"NULL".as_ptr(),
            misaligned_out
        ),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(
        bn_log_logger_new(
            &raw const ctx,
            c"app".as_ptr(),
            c"JSON".as_ptr(),
            c"NULL".as_ptr(),
            ptr::null_mut()
        ),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(
        reg_calls.load(Ordering::SeqCst),
        0,
        "no ARC registration when out pointer is null or misaligned"
    );

    assert_eq!(
        bn_log_logger_set_level(ptr::null(), 1, 2),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(
        bn_log_logger_flush(ptr::null(), 1, 100),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(
        bn_log_logger_close(ptr::null(), 1, 100),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(
        bn_log_logger_native_access(ptr::null(), 1, ptr::null()),
        codes::INVALID_ARGUMENT
    );
}

#[test]
fn invalid_format_populates_report_operation_message_and_cause() {
    let host = minimal_host_table();
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    let mut handle: u64 = 5;
    let status = bn_log_logger_new(
        &raw const ctx,
        c"app".as_ptr(),
        c"XML".as_ptr(),
        c"NULL".as_ptr(),
        &raw mut handle,
    );
    assert_eq!(status, codes::INVALID_ARGUMENT);
    assert_eq!(handle, 0);
    assert_eq!(report.code, codes::INVALID_ARGUMENT);
    assert_eq!(read_cstr(report.operation), "BNLog.Logger.New");
    assert!(
        read_cstr(report.message).contains("XML"),
        "message names bad format: {}",
        read_cstr(report.message)
    );
    assert!(read_cstr(report.cause).contains("JSON"));

    // Out-of-range level sets operation and error code cleanly.
    let bad_level = bn_log_logger_native_write(&raw const ctx, 1, 99, ptr::null(), ptr::null());
    assert_eq!(bad_level, codes::INVALID_ARGUMENT);
    assert_eq!(report.code, codes::INVALID_ARGUMENT);
}

#[test]
fn oversized_host_string_length_is_rejected_before_slicing() {
    extern "C" fn huge_len_bytes(
        _: *mut c_void,
        _: *const c_char,
        out_bytes: *mut *const u8,
        out_len: *mut u64,
    ) -> i32 {
        write_bytes_len(
            out_bytes,
            out_len,
            b"x".as_ptr(),
            (isize::MAX as u64).saturating_add(1),
        );
        BN_OK
    }
    let mut host = minimal_host_table();
    host.string_bytes = huge_len_bytes;
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    let mut handle: u64 = 1;
    assert_eq!(
        bn_log_logger_new(
            &raw const ctx,
            c"app".as_ptr(),
            c"JSON".as_ptr(),
            c"NULL".as_ptr(),
            &raw mut handle
        ),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(handle, 0);
}

#[test]
fn zeroed_host_fn_slots_misaligned_arc_and_oversized_report_fail_safely() {
    extern "C" fn misaligned_resolve(_: *mut c_void, _: u64, _: *const c_char) -> *mut c_void {
        ptr::without_provenance_mut::<c_void>(1)
    }

    #[repr(C, align(8))]
    struct ZeroedHost {
        abi_version: u32,
        size: u32,
        slots: [usize; 32],
    }

    // 1. Misaligned payload to destroy must be a safe no-op.
    bn_log_logger_destroy(ptr::without_provenance_mut::<c_void>(1));

    // 2. Misaligned payload returned by arc_resolve must fail closed.
    let mut host = minimal_host_table();
    host.arc_resolve = misaligned_resolve;
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    assert_eq!(
        bn_log_logger_set_level(&raw const ctx, 1, 2),
        codes::INVALID_ARGUMENT
    );

    // 3. Zero-initialized bn_host_v1 with valid header must not dereference NULL fn slots.
    let zeroed = ZeroedHost {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_host_v1>()).unwrap_or(0),
        slots: [0; 32],
    };
    let mut report2 = empty_report();
    let ctx2 = make_ctx((&raw const zeroed).cast::<bn_host_v1>(), &raw mut report2);
    let mut handle: u64 = 9;
    assert_eq!(
        bn_log_logger_new(
            &raw const ctx2,
            c"app".as_ptr(),
            c"JSON".as_ptr(),
            c"NULL".as_ptr(),
            &raw mut handle
        ),
        codes::INVALID_ARGUMENT
    );
    assert_eq!(handle, 0);

    // 4. Oversized format (> 4096 B) must produce a truncated non-empty report
    //    readable by bn_abi::bounded_text (<= 4095 payload bytes).
    let long_fmt = std::ffi::CString::new("X".repeat(5000)).unwrap_or_default();
    let host3 = minimal_host_table();
    let mut report3 = empty_report();
    let ctx3 = make_ctx(&raw const host3, &raw mut report3);
    let mut handle3: u64 = 9;
    assert_eq!(
        bn_log_logger_new(
            &raw const ctx3,
            c"app".as_ptr(),
            long_fmt.as_ptr(),
            c"NULL".as_ptr(),
            &raw mut handle3
        ),
        codes::INVALID_ARGUMENT
    );
    let msg = read_cstr(report3.message);
    assert!(
        !msg.is_empty() && msg.len() <= 4095,
        "truncated report message must fit bn_abi::bounded_text: len={}",
        msg.len()
    );
    #[allow(
        unsafe_code,
        reason = "test verifies bn_abi::bounded_text reads the report"
    )]
    // SAFETY: `report3.message` is a valid NUL-terminated CString written by bn_log.
    let bounded = unsafe { bn_abi::bounded_text(report3.message) };
    assert_eq!(bounded.as_deref(), Some(msg.as_str()));
}
