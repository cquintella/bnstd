// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Unit tests for `bn_string` FFI guards: null context, truncated host table,
//! unsupported ABI version, null destructors, and `ALLOCATION_TOO_LARGE` stop
//! reporting without touching `bn_rt`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{CStr, c_char, c_void};
use std::mem::{align_of, offset_of, size_of};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use bn_abi::HOST_ERR_INVALID_INPUT;
use bn_core_string::{StringValue, TokenizerState};

use crate::abi_types::{
    ABI_VERSION, BN_OK, BN_STOP, BnLibraryDestructor, BnStringBytes, HOST_STRING_MAX_BYTES, bn_ctx,
    bn_host_v1, bn_library_info, bn_report,
};

use super::{
    bn_string_native_to_float, bn_string_native_to_int32, bn_string_native_to_int64,
    bn_string_native_to_number_kind, bn_string_string_concat, bn_string_string_contains,
    bn_string_string_destroy, bn_string_string_is_empty, bn_string_string_len,
    bn_string_string_length, bn_string_string_native_char_at, bn_string_string_native_index_of,
    bn_string_string_native_number_float, bn_string_string_native_number_int32,
    bn_string_string_native_number_int64, bn_string_string_native_number_kind,
    bn_string_string_native_tokenizer, bn_string_string_new, bn_string_string_to_lower,
    bn_string_string_to_string, bn_string_string_to_upper, bn_string_string_trim,
    bn_string_to_lower, bn_string_to_upper, bn_string_tokenizer_destroy,
    bn_string_tokenizer_native_next, bn_string_tokenizer_new, bn_string_tokenizer_reset,
};

struct AllocationProbe;

thread_local! {
    static TRACK_ALLOCATION: Cell<bool> = const { Cell::new(false) };
    static LARGEST_ALLOCATION: Cell<usize> = const { Cell::new(0) };
}

fn observe_allocation(bytes: usize) {
    let _tracking_result = TRACK_ALLOCATION.try_with(|tracking| {
        if tracking.get() {
            let _largest_result = LARGEST_ALLOCATION.try_with(|largest| {
                largest.set(largest.get().max(bytes));
            });
        }
    });
}

#[allow(
    unsafe_code,
    reason = "test-only allocator measures real allocation requests"
)]
// SAFETY: every allocation operation delegates unchanged to the thread-safe
// system allocator; the probe only records a thread-local requested size.
unsafe impl GlobalAlloc for AllocationProbe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        observe_allocation(layout.size());
        // SAFETY: forwards the exact layout supplied by the allocator caller.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: forwards the original pointer and layout to System.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        observe_allocation(new_size);
        // SAFETY: forwards the original allocation and requested size to System.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATION_PROBE: AllocationProbe = AllocationProbe;

#[test]
fn str_case_1_uppercase_never_requests_an_oversized_allocation() {
    let input = "\u{0390}".repeat(5 * 1024 * 1024 / 2);
    let value = StringValue::new(&input).unwrap_or_else(|_| unreachable!());
    LARGEST_ALLOCATION.with(|largest| largest.set(0));
    TRACK_ALLOCATION.with(|tracking| tracking.set(true));
    let upper = value.map_case(bn_core_string::CaseMapping::Upper);
    TRACK_ALLOCATION.with(|tracking| tracking.set(false));
    assert!(upper.is_ok(), "the expanded string fits within 16 MiB");
    let largest = LARGEST_ALLOCATION.try_with(Cell::get).unwrap_or(usize::MAX);
    assert!(
        largest <= HOST_STRING_MAX_BYTES,
        "largest single allocation was {largest} bytes"
    );
}

#[test]
fn str_case_3_lowercase_never_requests_an_oversized_allocation() {
    // İ is two bytes and lowercases to three: 10 MiB of input maps to 15 MiB.
    let input = "\u{0130}".repeat(5 * 1024 * 1024);
    let value = StringValue::new(&input).unwrap_or_else(|_| unreachable!());
    LARGEST_ALLOCATION.with(|largest| largest.set(0));
    TRACK_ALLOCATION.with(|tracking| tracking.set(true));
    let lower = value.map_case(bn_core_string::CaseMapping::Lower);
    TRACK_ALLOCATION.with(|tracking| tracking.set(false));
    assert!(lower.is_ok(), "the expanded string fits within 16 MiB");
    let largest = LARGEST_ALLOCATION.try_with(Cell::get).unwrap_or(usize::MAX);
    assert!(
        largest <= HOST_STRING_MAX_BYTES,
        "largest single allocation was {largest} bytes"
    );
}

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

extern "C" fn stub_file_create_private(_: *mut c_void, _: *const c_char, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_file_discard(_: *mut c_void, _: u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_path_authorize(_: *mut c_void, _: *const c_char, _: i32) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_file_seek(_: *mut c_void, _: u64, _: i64, _: i32, _: *mut u64) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_dir_create_all(_: *mut c_void, _: *const c_char) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_file_create_staged(
    _: *mut c_void,
    _: *const c_char,
    _: i32,
    _: *mut u64,
) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_ffi_path(_: *mut c_void, _: u32, _: *mut *mut c_char) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_copy_at_end(
    _: *mut c_void,
    _: Option<bn_provider_abi::abi_types::BnCopyEndAction>,
    _: u64,
) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_program_directory(_: *mut c_void, _: *mut *mut c_char) -> i32 {
    HOST_ERR_INVALID_INPUT
}

extern "C" fn stub_socket_place(_: *mut c_void) -> i32 {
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
        file_create_private: stub_file_create_private,
        file_discard: stub_file_discard,
        path_authorize: stub_path_authorize,
        file_seek: stub_file_seek,
        dir_create_all: stub_dir_create_all,
        file_create_staged: stub_file_create_staged,
        ffi_path: stub_ffi_path,
        copy_at_end: stub_copy_at_end,
        program_directory: stub_program_directory,
        socket_reserve: stub_socket_place,
        socket_release: stub_socket_place,
    }
}

fn empty_report() -> bn_report {
    bn_report {
        code: BN_OK,
        operation: ptr::null_mut(),
        message: ptr::null_mut(),
        cause: ptr::null_mut(),
        domain: ptr::null_mut(),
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
#[allow(
    unsafe_code,
    reason = "reads a provider-owned static diagnostic in the FFI regression"
)]
fn str_err_1_invalid_handle_stops_instead_of_reporting_absence_or_allocation() {
    let host = minimal_host_table();
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    let mut handle = 7_u64;
    assert_eq!(
        bn_string_string_to_lower(&raw const ctx, 99, &raw mut handle),
        BN_STOP
    );
    assert_eq!(handle, 0);
    // SAFETY: the provider report points to a static NUL-terminated diagnostic.
    let message = unsafe { CStr::from_ptr(report.message) }
        .to_str()
        .unwrap_or_default();
    assert_eq!(message, "LIBRARY_CONTRACT_BROKEN");

    let mut out = ptr::null_mut();
    let mut is_na = 0_u8;
    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 99, 0, &raw mut out, &raw mut is_na),
        BN_STOP
    );
    assert!(out.is_null());
    assert_eq!(is_na, 1);
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 99, &raw mut out, &raw mut is_na),
        BN_STOP
    );
    assert!(out.is_null());
    assert_eq!(is_na, 1);
}

#[test]
fn str_abi_1_successful_call_clears_previous_report() {
    let mut report = bn_report {
        code: BN_STOP,
        operation: c"old operation".as_ptr().cast_mut(),
        message: c"old message".as_ptr().cast_mut(),
        cause: c"old cause".as_ptr().cast_mut(),
        domain: c"old domain".as_ptr().cast_mut(),
    };
    let host = minimal_host_table();
    let ctx = make_ctx(&raw const host, &raw mut report);
    let _ = bn_string_native_to_number_kind(&raw const ctx, ptr::null());
    assert_eq!(
        report.code, BN_OK,
        "old report code must not survive a new call"
    );
    assert!(
        report.operation.is_null() && report.message.is_null() && report.cause.is_null(),
        "old report text must not survive a new call"
    );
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
    let mut handle: u64 = 99;
    assert_eq!(
        bn_string_string_new(ptr::null(), ptr::null(), &raw mut handle),
        BN_STOP
    );
    assert_eq!(handle, 0, "null ctx clears the constructor output");
    handle = 99;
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
        message, "LIBRARY_CONTRACT_BROKEN",
        "truncated ABI table is a contract failure"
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
fn str_construct_2_failed_arc_registration_stops_without_publishing_a_handle() {
    let host = minimal_host_table();
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    let mut handle = 99_u64;
    assert_eq!(
        bn_string_string_new(&raw const ctx, ptr::null(), &raw mut handle),
        BN_STOP
    );
    assert_eq!(handle, 0, "registration failure clears the output handle");
    assert_eq!(report.code, BN_STOP, "registration failure is reported");

    handle = 99;
    assert_eq!(
        bn_string_tokenizer_new(&raw const ctx, ptr::null(), ptr::null(), &raw mut handle),
        BN_STOP
    );
    assert_eq!(
        handle, 0,
        "tokenizer registration failure clears the handle"
    );

    handle = 99;
    assert_eq!(
        bn_string_string_trim(&raw const ctx, 1, &raw mut handle),
        BN_STOP
    );
    assert_eq!(handle, 0, "invalid receiver does not publish Trim output");

    handle = 99;
    assert_eq!(
        bn_string_string_native_tokenizer(&raw const ctx, 1, ptr::null(), &raw mut handle),
        BN_STOP
    );
    assert_eq!(
        handle, 0,
        "invalid receiver does not publish Tokenizer output"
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
    macro_rules! assert_layout {
        ($ty:ident { $($field:ident),+ $(,)? }) => {
            assert_eq!(size_of::<$ty>(), size_of::<bn_abi::$ty>(), concat!(stringify!($ty), " size"));
            assert_eq!(align_of::<$ty>(), align_of::<bn_abi::$ty>(), concat!(stringify!($ty), " alignment"));
            $(assert_eq!(
                offset_of!($ty, $field),
                offset_of!(bn_abi::$ty, $field),
                concat!(stringify!($ty), ".", stringify!($field), " offset")
            );)+
        };
    }

    assert_layout!(bn_ctx {
        abi_version,
        size,
        host,
        host_context,
        copy,
        report
    });
    assert_layout!(bn_report {
        code,
        operation,
        message,
        cause,
        domain
    });
    assert_layout!(bn_library_info {
        abi_version,
        interface_hash
    });
    assert_layout!(bn_host_v1 {
        abi_version,
        size,
        allows,
        console_write,
        console_flush,
        file_open_append,
        file_write,
        file_close,
        timestamp_ms,
        invoke,
        arc_register,
        arc_resolve,
        arc_retain,
        arc_release,
        string_bytes,
        string_new,
        string_release,
        file_open,
        file_read,
        file_create_private,
        file_discard,
        path_authorize,
    });
}

#[test]
fn truncated_ctx_and_misaligned_pointers_fail_closed() {
    // 8-byte header-only ctx (abi_version = 0, size = 8): record_stop must not read ctx.report OOB.
    #[repr(C, align(8))]
    struct ShortCtx {
        abi_version: u32,
        size: u32,
    }
    let short = ShortCtx {
        abi_version: ABI_VERSION,
        size: 8,
    };
    let short_ptr = (&raw const short).cast::<bn_ctx>();
    let mut handle: u64 = 42;
    assert_eq!(
        bn_string_string_to_lower(short_ptr, 1, &raw mut handle),
        BN_STOP,
        "truncated bn_ctx rejected safely without reading report OOB"
    );
    assert_eq!(handle, 0, "handle cleared");

    // Misaligned ctx and out pointers fail closed without dereferencing.
    let misaligned_ctx = ptr::without_provenance::<bn_ctx>(1);
    assert_eq!(
        bn_string_string_len(misaligned_ctx, 1),
        0,
        "misaligned ctx returns 0"
    );
    let misaligned_u64 = ptr::without_provenance_mut::<u64>(1);
    assert_eq!(
        bn_string_string_to_upper(short_ptr, 1, misaligned_u64),
        BN_STOP,
        "misaligned out handle pointer rejected"
    );
    let misaligned_str = ptr::without_provenance_mut::<*mut c_char>(1);
    assert_eq!(
        bn_string_string_to_string(short_ptr, 1, misaligned_str),
        BN_STOP,
        "misaligned out string pointer rejected"
    );
}

#[allow(unsafe_code, reason = "test helper writes valid out pointers")]
fn write_bytes_len(out_bytes: *mut *const u8, out_len: *mut u64, ptr_val: *const u8, len_val: u64) {
    // SAFETY: test caller passed a valid out_bytes slot.
    unsafe {
        *out_bytes = ptr_val;
    }
    // SAFETY: test caller passed a valid out_len slot.
    unsafe {
        *out_len = len_val;
    }
}

extern "C" fn invalid_utf8_bytes(
    _: *mut c_void,
    _: *const c_char,
    out_bytes: *mut *const u8,
    out_len: *mut u64,
) -> i32 {
    write_bytes_len(out_bytes, out_len, b"\xff".as_ptr(), 1);
    BN_OK
}

extern "C" fn over_limit_string_bytes(
    _: *mut c_void,
    _: *const c_char,
    out_bytes: *mut *const u8,
    out_len: *mut u64,
) -> i32 {
    write_bytes_len(
        out_bytes,
        out_len,
        b"x".as_ptr(),
        u64::try_from(HOST_STRING_MAX_BYTES + 1).unwrap_or(u64::MAX),
    );
    BN_OK
}

struct CountingHost {
    arc_registrations: AtomicUsize,
    string_allocs: AtomicUsize,
    string_payload: StringValue,
    empty_string_payload: StringValue,
    tokenizer_payload: std::sync::Mutex<TokenizerState>,
}

#[test]
#[allow(
    unsafe_code,
    reason = "reads static diagnostics from the provider report"
)]
fn str_err_1_invalid_utf8_and_allocation_limit_have_different_diagnostics() {
    let mut state = CountingHost {
        arc_registrations: AtomicUsize::new(0),
        string_allocs: AtomicUsize::new(0),
        string_payload: StringValue::new("hello").unwrap_or_else(|_| unreachable!()),
        empty_string_payload: StringValue::new("").unwrap_or_else(|_| unreachable!()),
        tokenizer_payload: std::sync::Mutex::new(
            TokenizerState::new("a,b", ",").unwrap_or_else(|_| unreachable!()),
        ),
    };
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_counting_payload;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();
    let mut out = 7_u64;

    host.string_bytes = invalid_utf8_bytes;
    ctx.host = &raw const host;
    assert_eq!(
        bn_string_string_concat(&raw const ctx, 1, ptr::null(), &raw mut out),
        BN_STOP
    );
    assert_eq!(out, 0);
    // SAFETY: `record_stop` publishes a static NUL-terminated diagnostic.
    let invalid = unsafe { CStr::from_ptr(report.message) }
        .to_str()
        .unwrap_or_default();
    assert_eq!(invalid, "LIBRARY_CONTRACT_BROKEN");

    host.string_bytes = over_limit_string_bytes;
    ctx.host = &raw const host;
    assert_eq!(
        bn_string_string_concat(&raw const ctx, 1, ptr::null(), &raw mut out),
        BN_STOP
    );
    // SAFETY: `record_stop` publishes a static NUL-terminated diagnostic.
    let oversized = unsafe { CStr::from_ptr(report.message) }
        .to_str()
        .unwrap_or_default();
    assert_eq!(oversized, "ALLOCATION_TOO_LARGE");
}

extern "C" fn count_register(
    ctx: *mut c_void,
    _: *const c_char,
    _payload: *mut c_void,
    _destructor: Option<BnLibraryDestructor>,
) -> u64 {
    #[allow(unsafe_code, reason = "test host context dereference")]
    // SAFETY: test passes a live CountingHost pointer in host_context.
    let state = unsafe { &*ctx.cast::<CountingHost>() };
    state.arc_registrations.fetch_add(1, Ordering::SeqCst);
    0
}

extern "C" fn resolve_counting_payload(
    ctx: *mut c_void,
    handle: u64,
    _: *const c_char,
) -> *mut c_void {
    #[allow(unsafe_code, reason = "test host context dereference")]
    // SAFETY: test passes a live CountingHost pointer in host_context.
    let state = unsafe { &mut *ctx.cast::<CountingHost>() };
    match handle {
        1 => (&raw mut state.string_payload).cast::<c_void>(),
        2 => (&raw mut state.tokenizer_payload).cast::<c_void>(),
        3 => (&raw mut state.empty_string_payload).cast::<c_void>(),
        _ => ptr::null_mut(),
    }
}

extern "C" fn count_string_new(
    ctx: *mut c_void,
    _: *const u8,
    _: i64,
    out: *mut *mut c_char,
) -> i32 {
    #[allow(unsafe_code, reason = "test host context dereference")]
    // SAFETY: test passes a live CountingHost pointer in host_context.
    let state = unsafe { &*ctx.cast::<CountingHost>() };
    state.string_allocs.fetch_add(1, Ordering::SeqCst);
    #[allow(unsafe_code, reason = "test stub clears out pointer")]
    if !out.is_null() {
        // SAFETY: out pointer was checked non-null.
        unsafe {
            *out = ptr::null_mut();
        }
    }
    HOST_ERR_INVALID_INPUT
}

#[test]
fn truncated_host_table_covering_string_bytes_reads_slot_without_full_ref() {
    extern "C" fn numeric_string_bytes(
        _: *mut c_void,
        _: *const c_char,
        out_bytes: *mut *const u8,
        out_len: *mut u64,
    ) -> i32 {
        write_bytes_len(out_bytes, out_len, b"42".as_ptr(), 2);
        BN_OK
    }

    let mut host = minimal_host_table();
    host.string_bytes = numeric_string_bytes;
    // Truncate declared host.size to end right after string_bytes (< size_of::<bn_host_v1>()).
    let slot_end = offset_of!(bn_host_v1, string_bytes) + size_of::<BnStringBytes>();
    assert!(slot_end < size_of::<bn_host_v1>());
    host.size = u32::try_from(slot_end).unwrap_or(0);

    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    assert_eq!(
        bn_string_native_to_number_kind(&raw const ctx, ptr::null()),
        1,
        "truncated ABI-0 host table covering string_bytes still parses INT32 cleanly"
    );
}

#[test]
fn oversized_string_bytes_lengths_are_rejected_before_slicing() {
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
    extern "C" fn over_limit_bytes(
        _: *mut c_void,
        _: *const c_char,
        out_bytes: *mut *const u8,
        out_len: *mut u64,
    ) -> i32 {
        write_bytes_len(
            out_bytes,
            out_len,
            b"x".as_ptr(),
            u64::try_from(HOST_STRING_MAX_BYTES + 1).unwrap_or(u64::MAX),
        );
        BN_OK
    }

    let mut report = empty_report();

    let mut host_huge = minimal_host_table();
    host_huge.string_bytes = huge_len_bytes;
    let ctx_huge = make_ctx(&raw const host_huge, &raw mut report);
    assert_eq!(
        bn_string_native_to_number_kind(&raw const ctx_huge, ptr::null()),
        0,
        "byte_len > isize::MAX rejected safely"
    );

    let mut host_over = minimal_host_table();
    host_over.string_bytes = over_limit_bytes;
    let ctx_over = make_ctx(&raw const host_over, &raw mut report);
    let mut handle = 99_u64;
    assert_eq!(
        bn_string_string_new(&raw const ctx_over, ptr::null(), &raw mut handle),
        BN_STOP
    );
    assert_eq!(handle, 0, "oversized constructor clears handle");
}

#[test]
fn null_out_pointers_never_allocate_register_or_advance_tokenizer() {
    let mut counting = CountingHost {
        arc_registrations: AtomicUsize::new(0),
        string_allocs: AtomicUsize::new(0),
        string_payload: StringValue::new("Hello").unwrap_or_else(|_| unreachable!()),
        empty_string_payload: StringValue::new("").unwrap_or_else(|_| unreachable!()),
        tokenizer_payload: std::sync::Mutex::new(
            TokenizerState::new("a,b", ",").unwrap_or_else(|_| unreachable!()),
        ),
    };

    let mut host = minimal_host_table();
    host.arc_register = count_register;
    host.arc_resolve = resolve_counting_payload;
    host.string_new = count_string_new;

    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut counting).cast::<c_void>();

    assert_eq!(
        bn_string_string_to_lower(&raw const ctx, 1, ptr::null_mut()),
        BN_STOP
    );
    assert_eq!(
        bn_string_string_to_upper(&raw const ctx, 1, ptr::null_mut()),
        BN_STOP
    );
    assert_eq!(
        bn_string_string_concat(&raw const ctx, 1, ptr::null(), ptr::null_mut()),
        BN_STOP
    );
    assert_eq!(
        bn_string_string_to_string(&raw const ctx, 1, ptr::null_mut()),
        BN_STOP
    );

    let mut out_str: *mut c_char = ptr::null_mut();
    let mut is_na: u8 = 0;
    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 1, 0, &raw mut out_str, ptr::null_mut()),
        BN_STOP
    );
    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 1, 0, ptr::null_mut(), &raw mut is_na),
        BN_STOP
    );
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out_str, ptr::null_mut()),
        BN_STOP
    );
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, ptr::null_mut(), &raw mut is_na),
        BN_STOP
    );

    assert_eq!(
        counting.arc_registrations.load(Ordering::SeqCst),
        0,
        "no ARC handle registered when out pointer is null"
    );
    assert_eq!(
        counting.string_allocs.load(Ordering::SeqCst),
        0,
        "no host STRING allocated when out or is_na pointer is null"
    );
    assert_eq!(
        counting
            .tokenizer_payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_token(),
        Some("a"),
        "tokenizer cursor was not advanced when out or is_na pointer was null"
    );

    assert_eq!(
        bn_string_string_is_empty(&raw const ctx, 1),
        0,
        "non-empty string returns FALSE (0)"
    );
    assert_eq!(
        bn_string_string_is_empty(&raw const ctx, 3),
        1,
        "empty string returns TRUE (1)"
    );
    assert_eq!(
        bn_string_string_is_empty(&raw const ctx, 99),
        0,
        "unknown handle fails closed to 0"
    );
}

#[test]
fn str_token_1_failed_host_allocation_preserves_next_token() {
    let mut state = CountingHost {
        arc_registrations: AtomicUsize::new(0),
        string_allocs: AtomicUsize::new(0),
        string_payload: StringValue::new("hello").unwrap_or_else(|_| unreachable!()),
        empty_string_payload: StringValue::new("").unwrap_or_else(|_| unreachable!()),
        tokenizer_payload: std::sync::Mutex::new(
            TokenizerState::new("a,b", ",").unwrap_or_else(|_| unreachable!()),
        ),
    };
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_counting_payload;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();
    let mut out = ptr::null_mut();
    let mut is_na = 0_u8;
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out, &raw mut is_na),
        BN_STOP,
        "failed string_new must stop"
    );
    assert!(out.is_null());
    assert_eq!(is_na, 1);
    assert_eq!(
        state
            .tokenizer_payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_token(),
        Some("a"),
        "failed allocation must leave the token available"
    );
}

struct LockProbeHost {
    tokenizer: std::sync::Mutex<TokenizerState>,
    callback_unlocked: AtomicBool,
}

#[allow(unsafe_code, reason = "FFI regression reads its live host context")]
extern "C" fn resolve_lock_probe(context: *mut c_void, _: u64, _: *const c_char) -> *mut c_void {
    // SAFETY: the test keeps LockProbeHost alive for the entire native call.
    let host = unsafe { &*context.cast::<LockProbeHost>() };
    (&raw const host.tokenizer).cast_mut().cast::<c_void>()
}

#[allow(unsafe_code, reason = "FFI regression inspects its live host context")]
extern "C" fn probe_string_new(
    context: *mut c_void,
    _: *const u8,
    _: i64,
    _: *mut *mut c_char,
) -> i32 {
    // SAFETY: the test keeps LockProbeHost alive for the entire native call.
    let host = unsafe { &*context.cast::<LockProbeHost>() };
    host.callback_unlocked
        .store(host.tokenizer.try_lock().is_ok(), Ordering::SeqCst);
    HOST_ERR_INVALID_INPUT
}

#[test]
fn str_token_1_host_callback_runs_without_tokenizer_lock() {
    let mut state = LockProbeHost {
        tokenizer: std::sync::Mutex::new(
            TokenizerState::new("a,b", ",").unwrap_or_else(|_| unreachable!()),
        ),
        callback_unlocked: AtomicBool::new(false),
    };
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_lock_probe;
    host.string_new = probe_string_new;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();
    let mut out = ptr::null_mut();
    let mut is_na = 0_u8;
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out, &raw mut is_na),
        BN_STOP
    );
    assert!(state.callback_unlocked.load(Ordering::SeqCst));
    assert_eq!(
        state
            .tokenizer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_token(),
        Some("a")
    );
}

struct ResettingHost {
    tokenizer: std::sync::Mutex<TokenizerState>,
    allocations: AtomicUsize,
    releases: AtomicUsize,
}

#[allow(unsafe_code, reason = "FFI regression reads its live host context")]
extern "C" fn resolve_resetting_host(
    context: *mut c_void,
    _: u64,
    _: *const c_char,
) -> *mut c_void {
    // SAFETY: the test keeps ResettingHost alive for the entire native call.
    let host = unsafe { &*context.cast::<ResettingHost>() };
    (&raw const host.tokenizer).cast_mut().cast::<c_void>()
}

#[allow(unsafe_code, reason = "FFI regression allocates a real C string")]
extern "C" fn resetting_string_new(
    context: *mut c_void,
    bytes: *const u8,
    length: i64,
    out: *mut *mut c_char,
) -> i32 {
    // SAFETY: the test keeps ResettingHost alive for the entire native call.
    let host = unsafe { &*context.cast::<ResettingHost>() };
    let Ok(count) = usize::try_from(length) else {
        return HOST_ERR_INVALID_INPUT;
    };
    if bytes.is_null() || out.is_null() || count > HOST_STRING_MAX_BYTES {
        return HOST_ERR_INVALID_INPUT;
    }
    // SAFETY: the provider passes `count` readable bytes from its live token.
    let text = unsafe { std::slice::from_raw_parts(bytes, count) };
    let Ok(value) = std::ffi::CString::new(text) else {
        return HOST_ERR_INVALID_INPUT;
    };
    if host.allocations.fetch_add(1, Ordering::SeqCst) == 0 {
        host.tokenizer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .reset();
    }
    // SAFETY: `out` is a valid writable slot supplied by the provider.
    unsafe { *out = value.into_raw() };
    BN_OK
}

#[allow(unsafe_code, reason = "FFI regression releases the allocated C string")]
extern "C" fn resetting_string_release(context: *mut c_void, value: *mut c_char) -> i32 {
    // SAFETY: the test keeps ResettingHost alive for the entire native call.
    let host = unsafe { &*context.cast::<ResettingHost>() };
    if value.is_null() {
        return HOST_ERR_INVALID_INPUT;
    }
    // SAFETY: `value` came from CString::into_raw in resetting_string_new.
    drop(unsafe { std::ffi::CString::from_raw(value) });
    host.releases.fetch_add(1, Ordering::SeqCst);
    BN_OK
}

#[test]
#[allow(
    unsafe_code,
    reason = "FFI regression reads and releases a host-owned C string"
)]
fn str_token_1_reset_during_allocation_retries_and_releases_old_token() {
    let mut tokenizer = TokenizerState::new("a,b", ",").unwrap_or_else(|_| unreachable!());
    assert_eq!(tokenizer.next_token(), Some("a"));
    let mut state = ResettingHost {
        tokenizer: std::sync::Mutex::new(tokenizer),
        allocations: AtomicUsize::new(0),
        releases: AtomicUsize::new(0),
    };
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_resetting_host;
    host.string_new = resetting_string_new;
    host.string_release = resetting_string_release;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();
    let mut out = ptr::null_mut();
    let mut is_na = 1_u8;
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out, &raw mut is_na),
        BN_OK
    );
    assert_eq!(is_na, 0);
    // SAFETY: the host callback allocated a valid NUL-terminated CString.
    assert_eq!(unsafe { CStr::from_ptr(out) }.to_str(), Ok("a"));
    assert_eq!(state.allocations.load(Ordering::SeqCst), 2);
    assert_eq!(state.releases.load(Ordering::SeqCst), 1);
    assert_eq!(resetting_string_release(ctx.host_context, out), BN_OK);
    assert_eq!(state.releases.load(Ordering::SeqCst), 2);
}

#[test]
fn misaligned_arc_payloads_and_zeroed_host_slots_fail_closed() {
    extern "C" fn misaligned_resolve(_: *mut c_void, _: u64, _: *const c_char) -> *mut c_void {
        ptr::without_provenance_mut::<c_void>(1)
    }

    #[repr(C, align(8))]
    struct ZeroedHost {
        abi_version: u32,
        size: u32,
        slots: [usize; 32],
    }

    // Misaligned payloads passed to destructors must be safe no-ops.
    bn_string_string_destroy(ptr::without_provenance_mut::<c_void>(1));
    bn_string_tokenizer_destroy(ptr::without_provenance_mut::<c_void>(1));

    // Misaligned payload returned by arc_resolve must fail closed without UB.
    let mut host = minimal_host_table();
    host.arc_resolve = misaligned_resolve;
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    assert_eq!(bn_string_string_len(&raw const ctx, 1), 0);
    assert_eq!(bn_string_string_is_empty(&raw const ctx, 1), 0);
    bn_string_tokenizer_reset(&raw const ctx, 2);

    // Zeroed bn_host_v1 slots with valid header must not dereference NULL fn pointers.
    let zeroed = ZeroedHost {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_host_v1>()).unwrap_or(0),
        slots: [0; 32],
    };
    let mut report2 = empty_report();
    let ctx2 = make_ctx((&raw const zeroed).cast::<bn_host_v1>(), &raw mut report2);
    let mut handle = 99_u64;
    assert_eq!(
        bn_string_string_new(&raw const ctx2, ptr::null(), &raw mut handle),
        BN_STOP
    );
    assert_eq!(handle, 0);
    assert_eq!(bn_string_string_len(&raw const ctx2, 1), 0);
    assert_eq!(bn_string_string_is_empty(&raw const ctx2, 1), 0);
    handle = 99;
    assert_eq!(
        bn_string_string_native_tokenizer(&raw const ctx2, 1, ptr::null(), &raw mut handle),
        BN_STOP
    );
    assert_eq!(handle, 0);
}

#[test]
fn string_native_tokenizer_shares_arc_zero_copy_with_source_string() {
    struct CaptureHost {
        source: StringValue,
        captured: *mut c_void,
    }

    extern "C" fn resolve_source(ctx: *mut c_void, handle: u64, _: *const c_char) -> *mut c_void {
        if handle != 1 {
            return ptr::null_mut();
        }
        #[allow(unsafe_code, reason = "test host context dereference")]
        // SAFETY: test passes a live CaptureHost pointer in host_context.
        let host = unsafe { &mut *ctx.cast::<CaptureHost>() };
        (&raw mut host.source).cast::<c_void>()
    }

    extern "C" fn comma_bytes(
        _: *mut c_void,
        _: *const c_char,
        out_bytes: *mut *const u8,
        out_len: *mut u64,
    ) -> i32 {
        write_bytes_len(out_bytes, out_len, b",".as_ptr(), 1);
        BN_OK
    }

    extern "C" fn capture_register(
        ctx: *mut c_void,
        _: *const c_char,
        payload: *mut c_void,
        _: Option<BnLibraryDestructor>,
    ) -> u64 {
        #[allow(unsafe_code, reason = "test host context dereference")]
        // SAFETY: test passes a live CaptureHost pointer in host_context.
        let host = unsafe { &mut *ctx.cast::<CaptureHost>() };
        host.captured = payload;
        77
    }

    let mut state = CaptureHost {
        source: StringValue::new("alpha,beta,gamma").unwrap_or_else(|_| unreachable!()),
        captured: ptr::null_mut(),
    };
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_source;
    host.string_bytes = comma_bytes;
    host.arc_register = capture_register;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();

    let mut tok_handle = 0_u64;
    assert_eq!(
        bn_string_string_native_tokenizer(&raw const ctx, 1, ptr::null(), &raw mut tok_handle),
        BN_OK
    );
    assert_eq!(tok_handle, 77, "zero-copy tokenizer registered");
    assert!(!state.captured.is_null(), "captured tokenizer payload");

    #[allow(
        unsafe_code,
        reason = "test reclaims captured Mutex<TokenizerState> box"
    )]
    // SAFETY: `capture_register` captured the Box::into_raw pointer created by bn_string.
    let boxed = unsafe { Box::from_raw(state.captured.cast::<std::sync::Mutex<TokenizerState>>()) };
    let mut tok = boxed
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let first_ptr = tok.next_token().map(str::as_ptr);
    assert_eq!(
        first_ptr,
        Some(state.source.as_str().as_ptr()),
        "token slice must point directly into StringValue's shared Arc<str> buffer (zero-copy)"
    );
    assert_eq!(tok.next_token(), Some("beta"));
    assert_eq!(tok.next_token(), Some("gamma"));
    assert_eq!(tok.next_token(), None);
}

#[allow(
    unsafe_code,
    reason = "reads static NUL-terminated provider diagnostic in FFI tests"
)]
fn report_message(report: &bn_report) -> &str {
    assert!(!report.message.is_null(), "report message must be set");
    // SAFETY: `record_stop` writes a static NUL-terminated C string into `report.message`.
    unsafe { CStr::from_ptr(report.message) }
        .to_str()
        .unwrap_or_default()
}

extern "C" fn failing_string_bytes(
    _: *mut c_void,
    _: *const c_char,
    out_bytes: *mut *const u8,
    out_len: *mut u64,
) -> i32 {
    write_bytes_len(out_bytes, out_len, ptr::null(), 0);
    HOST_ERR_INVALID_INPUT
}

#[test]
fn module_to_number_exports_fail_closed_on_negative_inputs() {
    let misaligned_ctx = ptr::without_provenance::<bn_ctx>(1);
    assert_eq!(bn_string_native_to_number_kind(ptr::null(), ptr::null()), 0);
    assert_eq!(bn_string_native_to_int32(ptr::null(), ptr::null()), 0);
    assert_eq!(bn_string_native_to_int64(ptr::null(), ptr::null()), 0);
    assert_eq!(
        bn_string_native_to_float(ptr::null(), ptr::null()).to_bits(),
        0.0_f64.to_bits()
    );

    assert_eq!(
        bn_string_native_to_number_kind(misaligned_ctx, ptr::null()),
        0
    );
    assert_eq!(bn_string_native_to_int32(misaligned_ctx, ptr::null()), 0);
    assert_eq!(bn_string_native_to_int64(misaligned_ctx, ptr::null()), 0);
    assert_eq!(
        bn_string_native_to_float(misaligned_ctx, ptr::null()).to_bits(),
        0.0_f64.to_bits()
    );

    for bad_string_bytes in [
        invalid_utf8_bytes,
        over_limit_string_bytes,
        failing_string_bytes,
        stub_string_bytes,
    ] {
        let mut host = minimal_host_table();
        host.string_bytes = bad_string_bytes;
        let mut report = empty_report();
        let ctx = make_ctx(&raw const host, &raw mut report);
        assert_eq!(
            bn_string_native_to_number_kind(&raw const ctx, ptr::null()),
            0
        );
        assert_eq!(bn_string_native_to_int32(&raw const ctx, ptr::null()), 0);
        assert_eq!(bn_string_native_to_int64(&raw const ctx, ptr::null()), 0);
        assert_eq!(
            bn_string_native_to_float(&raw const ctx, ptr::null()).to_bits(),
            0.0_f64.to_bits()
        );
    }

    let mut wrong_abi_host = minimal_host_table();
    wrong_abi_host.abi_version = ABI_VERSION + 1;
    let mut report = empty_report();
    let ctx_bad = make_ctx(&raw const wrong_abi_host, &raw mut report);
    assert_eq!(
        bn_string_native_to_int32(&raw const ctx_bad, ptr::null()),
        0
    );
    assert_eq!(
        bn_string_native_to_int64(&raw const ctx_bad, ptr::null()),
        0
    );
    assert_eq!(
        bn_string_native_to_float(&raw const ctx_bad, ptr::null()).to_bits(),
        0.0_f64.to_bits()
    );
}

#[test]
fn string_query_and_number_exports_fail_closed_on_negative_inputs() {
    let misaligned_ctx = ptr::without_provenance::<bn_ctx>(1);
    for bad_ctx in [ptr::null(), misaligned_ctx] {
        assert_eq!(bn_string_string_len(bad_ctx, 1), 0);
        assert_eq!(bn_string_string_length(bad_ctx, 1), 0);
        assert_eq!(bn_string_string_is_empty(bad_ctx, 1), 0);
        assert_eq!(bn_string_string_contains(bad_ctx, 1, ptr::null()), 0);
        assert_eq!(
            bn_string_string_native_index_of(bad_ctx, 1, ptr::null()),
            -1
        );
        assert_eq!(bn_string_string_native_number_kind(bad_ctx, 1), 0);
        assert_eq!(bn_string_string_native_number_int32(bad_ctx, 1), 0);
        assert_eq!(bn_string_string_native_number_int64(bad_ctx, 1), 0);
        assert_eq!(
            bn_string_string_native_number_float(bad_ctx, 1).to_bits(),
            0.0_f64.to_bits()
        );
    }

    let mut state = CountingHost {
        arc_registrations: AtomicUsize::new(0),
        string_allocs: AtomicUsize::new(0),
        string_payload: StringValue::new("hello").unwrap_or_else(|_| unreachable!()),
        empty_string_payload: StringValue::new("").unwrap_or_else(|_| unreachable!()),
        tokenizer_payload: std::sync::Mutex::new(
            TokenizerState::new("a,b", ",").unwrap_or_else(|_| unreachable!()),
        ),
    };
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_counting_payload;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();

    // Valid receiver sanity for length alias and non-numeric number conversions.
    assert_eq!(bn_string_string_length(&raw const ctx, 1), 5);
    assert_eq!(bn_string_string_native_number_kind(&raw const ctx, 1), 0);
    assert_eq!(bn_string_string_native_number_int32(&raw const ctx, 1), 0);
    assert_eq!(bn_string_string_native_number_int64(&raw const ctx, 1), 0);
    assert_eq!(
        bn_string_string_native_number_float(&raw const ctx, 1).to_bits(),
        0.0_f64.to_bits()
    );

    // Invalid handle (99) fails closed across all query and number exports.
    assert_eq!(bn_string_string_len(&raw const ctx, 99), 0);
    assert_eq!(bn_string_string_length(&raw const ctx, 99), 0);
    assert_eq!(bn_string_string_is_empty(&raw const ctx, 99), 0);
    assert_eq!(
        bn_string_string_contains(&raw const ctx, 99, ptr::null()),
        0
    );
    assert_eq!(
        bn_string_string_native_index_of(&raw const ctx, 99, ptr::null()),
        -1
    );
    assert_eq!(bn_string_string_native_number_kind(&raw const ctx, 99), 0);
    assert_eq!(bn_string_string_native_number_int32(&raw const ctx, 99), 0);
    assert_eq!(bn_string_string_native_number_int64(&raw const ctx, 99), 0);
    assert_eq!(
        bn_string_string_native_number_float(&raw const ctx, 99).to_bits(),
        0.0_f64.to_bits()
    );

    // Valid receiver + invalid needle (invalid UTF-8, >16 MiB, host error) fails closed.
    for bad_needle in [
        invalid_utf8_bytes,
        over_limit_string_bytes,
        failing_string_bytes,
    ] {
        host.string_bytes = bad_needle;
        ctx.host = &raw const host;
        assert_eq!(bn_string_string_contains(&raw const ctx, 1, ptr::null()), 0);
        assert_eq!(
            bn_string_string_native_index_of(&raw const ctx, 1, ptr::null()),
            -1
        );
    }
}

extern "C" fn sep_invalid_utf8(
    _: *mut c_void,
    arg: *const c_char,
    out_bytes: *mut *const u8,
    out_len: *mut u64,
) -> i32 {
    if arg.is_null() {
        write_bytes_len(out_bytes, out_len, b"hello".as_ptr(), 5);
    } else {
        write_bytes_len(out_bytes, out_len, b"\xff".as_ptr(), 1);
    }
    BN_OK
}

extern "C" fn sep_over_limit(
    _: *mut c_void,
    arg: *const c_char,
    out_bytes: *mut *const u8,
    out_len: *mut u64,
) -> i32 {
    if arg.is_null() {
        write_bytes_len(out_bytes, out_len, b"hello".as_ptr(), 5);
    } else {
        write_bytes_len(
            out_bytes,
            out_len,
            b"x".as_ptr(),
            u64::try_from(HOST_STRING_MAX_BYTES + 1).unwrap_or(u64::MAX),
        );
    }
    BN_OK
}

struct ExpandingHost {
    dotted_upper: StringValue,
    sharp_lower: StringValue,
    near_limit: StringValue,
}

extern "C" fn resolve_expanding(ctx: *mut c_void, handle: u64, _: *const c_char) -> *mut c_void {
    #[allow(unsafe_code, reason = "test host context dereference")]
    // SAFETY: test keeps ExpandingHost alive for the entire native call.
    let host = unsafe { &mut *ctx.cast::<ExpandingHost>() };
    match handle {
        1 => (&raw mut host.dotted_upper).cast::<c_void>(),
        2 => (&raw mut host.sharp_lower).cast::<c_void>(),
        3 => (&raw mut host.near_limit).cast::<c_void>(),
        _ => ptr::null_mut(),
    }
}

#[allow(
    unsafe_code,
    reason = "FFI regression allocates a C string and mutates tokenizer state"
)]
extern "C" fn always_resetting_string_new(
    context: *mut c_void,
    bytes: *const u8,
    length: i64,
    out: *mut *mut c_char,
) -> i32 {
    // SAFETY: the test keeps ResettingHost alive for the entire native call.
    let host = unsafe { &*context.cast::<ResettingHost>() };
    let Ok(count) = usize::try_from(length) else {
        return HOST_ERR_INVALID_INPUT;
    };
    if bytes.is_null() || out.is_null() || count > HOST_STRING_MAX_BYTES {
        return HOST_ERR_INVALID_INPUT;
    }
    // SAFETY: the provider passes `count` readable bytes from its live token.
    let text = unsafe { std::slice::from_raw_parts(bytes, count) };
    let Ok(value) = std::ffi::CString::new(text) else {
        return HOST_ERR_INVALID_INPUT;
    };
    let attempt = host.allocations.fetch_add(1, Ordering::SeqCst);
    let mut tok = host
        .tokenizer
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if attempt % 2 == 0 {
        let _ = tok.next_token();
    } else {
        tok.reset();
    }
    // SAFETY: `out` is a valid writable slot supplied by the provider.
    unsafe { *out = value.into_raw() };
    BN_OK
}

fn new_counting_host() -> CountingHost {
    CountingHost {
        arc_registrations: AtomicUsize::new(0),
        string_allocs: AtomicUsize::new(0),
        string_payload: StringValue::new("hello").unwrap_or_else(|_| unreachable!()),
        empty_string_payload: StringValue::new("").unwrap_or_else(|_| unreachable!()),
        tokenizer_payload: std::sync::Mutex::new(
            TokenizerState::new("a,b", ",").unwrap_or_else(|_| unreachable!()),
        ),
    }
}

#[test]
fn handle_returning_exports_reject_null_ctx_out_and_handles() {
    let mut state = new_counting_host();
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_counting_payload;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();

    let null_ctx_calls: [fn(*mut u64) -> i32; 5] = [
        |o| bn_string_string_to_lower(ptr::null(), 1, o),
        |o| bn_string_string_to_upper(ptr::null(), 1, o),
        |o| bn_string_string_trim(ptr::null(), 1, o),
        |o| bn_string_string_native_tokenizer(ptr::null(), 1, ptr::null(), o),
        |o| bn_string_tokenizer_new(ptr::null(), ptr::null(), ptr::null(), o),
    ];
    for call in null_ctx_calls {
        let mut out = 77_u64;
        assert_eq!(call(&raw mut out), BN_STOP);
        assert_eq!(out, 0);
    }

    let misaligned_u64 = ptr::without_provenance_mut::<u64>(1);
    let out_calls: [fn(&bn_ctx, *mut u64) -> i32; 7] = [
        |c, o| bn_string_string_new(c, ptr::null(), o),
        |c, o| bn_string_string_to_lower(c, 1, o),
        |c, o| bn_string_string_to_upper(c, 1, o),
        |c, o| bn_string_string_concat(c, 1, ptr::null(), o),
        |c, o| bn_string_string_trim(c, 1, o),
        |c, o| bn_string_string_native_tokenizer(c, 1, ptr::null(), o),
        |c, o| bn_string_tokenizer_new(c, ptr::null(), ptr::null(), o),
    ];
    for bad_out in [ptr::null_mut(), misaligned_u64] {
        for call in out_calls {
            assert_eq!(call(&ctx, bad_out), BN_STOP);
            assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");
        }
    }

    let handle_calls: [fn(&bn_ctx, u64, *mut u64) -> i32; 5] = [
        |c, h, o| bn_string_string_to_lower(c, h, o),
        |c, h, o| bn_string_string_to_upper(c, h, o),
        |c, h, o| bn_string_string_trim(c, h, o),
        |c, h, o| bn_string_string_concat(c, h, ptr::null(), o),
        |c, h, o| bn_string_string_native_tokenizer(c, h, ptr::null(), o),
    ];
    for handle in [99_u64, 1_u64] {
        for call in handle_calls {
            let mut out = 77_u64;
            assert_eq!(call(&ctx, handle, &raw mut out), BN_STOP);
            assert_eq!(out, 0);
            assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");
        }
    }
}

#[test]
fn handle_returning_exports_distinguish_utf8_and_limit_failures() {
    let mut state = new_counting_host();
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_counting_payload;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();

    let bad_inputs: [(BnStringBytes, &str); 2] = [
        (invalid_utf8_bytes, "LIBRARY_CONTRACT_BROKEN"),
        (over_limit_string_bytes, "ALLOCATION_TOO_LARGE"),
    ];
    let text_calls: [fn(&bn_ctx, *mut u64) -> i32; 3] = [
        |c, o| bn_string_string_new(c, ptr::null(), o),
        |c, o| bn_string_string_native_tokenizer(c, 1, ptr::null(), o),
        |c, o| bn_string_tokenizer_new(c, ptr::null(), ptr::null(), o),
    ];
    for (bad_fn, expected_diag) in bad_inputs {
        host.string_bytes = bad_fn;
        ctx.host = &raw const host;
        for call in text_calls {
            let mut out = 77_u64;
            assert_eq!(call(&ctx, &raw mut out), BN_STOP);
            assert_eq!(out, 0);
            assert_eq!(report_message(&report), expected_diag);
        }
    }

    let sep_tag = c"sep".as_ptr();
    let sep_cases: [(BnStringBytes, &str); 2] = [
        (sep_invalid_utf8, "LIBRARY_CONTRACT_BROKEN"),
        (sep_over_limit, "ALLOCATION_TOO_LARGE"),
    ];
    for (sep_fn, expected_diag) in sep_cases {
        host.string_bytes = sep_fn;
        ctx.host = &raw const host;
        let mut out = 77_u64;
        assert_eq!(
            bn_string_tokenizer_new(&raw const ctx, ptr::null(), sep_tag, &raw mut out),
            BN_STOP
        );
        assert_eq!(out, 0);
        assert_eq!(report_message(&report), expected_diag);
    }

    let mut expanding = ExpandingHost {
        dotted_upper: StringValue::new(&"\u{0130}".repeat((HOST_STRING_MAX_BYTES / 3) + 1))
            .unwrap_or_else(|_| unreachable!()),
        sharp_lower: StringValue::new(&"\u{0390}".repeat((HOST_STRING_MAX_BYTES / 6) + 1))
            .unwrap_or_else(|_| unreachable!()),
        near_limit: StringValue::new(&"a".repeat(HOST_STRING_MAX_BYTES))
            .unwrap_or_else(|_| unreachable!()),
    };
    host.arc_resolve = resolve_expanding;
    host.string_bytes = stub_string_bytes;
    ctx.host = &raw const host;
    ctx.host_context = (&raw mut expanding).cast::<c_void>();

    let limit_calls: [fn(&bn_ctx, *mut u64) -> i32; 3] = [
        |c, o| bn_string_string_to_lower(c, 1, o),
        |c, o| bn_string_string_to_upper(c, 2, o),
        |c, o| bn_string_string_concat(c, 3, ptr::null(), o),
    ];
    for call in limit_calls {
        let mut out = 77_u64;
        assert_eq!(call(&ctx, &raw mut out), BN_STOP);
        assert_eq!(out, 0);
        assert_eq!(report_message(&report), "ALLOCATION_TOO_LARGE");
    }
}

#[test]
fn string_out_exports_and_reset_negative_paths_fail_closed() {
    let mut state = new_counting_host();
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_counting_payload;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();

    let misaligned_str = ptr::without_provenance_mut::<*mut c_char>(1);
    let mut out_str: *mut c_char = ptr::without_provenance_mut::<c_char>(8);
    let mut is_na: u8;

    assert_eq!(
        bn_string_string_to_string(ptr::null(), 1, &raw mut out_str),
        BN_STOP
    );
    assert!(out_str.is_null());

    for handle in [99_u64, 1_u64] {
        out_str = ptr::without_provenance_mut::<c_char>(8);
        assert_eq!(
            bn_string_string_to_string(&raw const ctx, handle, &raw mut out_str),
            BN_STOP
        );
        assert!(out_str.is_null());
        assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");
    }

    out_str = ptr::without_provenance_mut::<c_char>(8);
    is_na = 0;
    assert_eq!(
        bn_string_string_native_char_at(ptr::null(), 1, 0, &raw mut out_str, &raw mut is_na),
        BN_STOP
    );
    assert!(out_str.is_null());
    assert_eq!(is_na, 1);

    is_na = 0;
    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 1, 0, misaligned_str, &raw mut is_na),
        BN_STOP
    );
    assert_eq!(is_na, 1);
    assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");

    for oob in [-1, 5] {
        out_str = ptr::without_provenance_mut::<c_char>(8);
        is_na = 0;
        assert_eq!(
            bn_string_string_native_char_at(
                &raw const ctx,
                1,
                oob,
                &raw mut out_str,
                &raw mut is_na
            ),
            BN_OK
        );
        assert!(out_str.is_null());
        assert_eq!(is_na, 1);
        assert_eq!(report.code, BN_OK);
    }

    out_str = ptr::without_provenance_mut::<c_char>(8);
    is_na = 0;
    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 1, 0, &raw mut out_str, &raw mut is_na),
        BN_STOP
    );
    assert!(out_str.is_null());
    assert_eq!(is_na, 1);
    assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");

    bn_string_tokenizer_reset(ptr::null(), 2);
    bn_string_tokenizer_reset(&raw const ctx, 99);

    out_str = ptr::without_provenance_mut::<c_char>(8);
    is_na = 0;
    assert_eq!(
        bn_string_tokenizer_native_next(ptr::null(), 2, &raw mut out_str, &raw mut is_na),
        BN_STOP
    );
    assert!(out_str.is_null());
    assert_eq!(is_na, 1);

    is_na = 0;
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, misaligned_str, &raw mut is_na),
        BN_STOP
    );
    assert_eq!(is_na, 1);
    assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");
}

#[test]
fn tokenizer_next_retry_exhaustion_stops_and_releases_strings() {
    let mut retry_state = ResettingHost {
        tokenizer: std::sync::Mutex::new(
            TokenizerState::new("a,b", ",").unwrap_or_else(|_| unreachable!()),
        ),
        allocations: AtomicUsize::new(0),
        releases: AtomicUsize::new(0),
    };
    let mut retry_host = minimal_host_table();
    retry_host.arc_resolve = resolve_resetting_host;
    retry_host.string_new = always_resetting_string_new;
    retry_host.string_release = resetting_string_release;
    let mut retry_report = empty_report();
    let mut retry_ctx = make_ctx(&raw const retry_host, &raw mut retry_report);
    retry_ctx.host_context = (&raw mut retry_state).cast::<c_void>();

    let mut out_str = ptr::without_provenance_mut::<c_char>(8);
    let mut is_na = 0_u8;
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const retry_ctx, 2, &raw mut out_str, &raw mut is_na),
        BN_STOP
    );
    assert!(out_str.is_null());
    assert_eq!(is_na, 1);
    assert_eq!(report_message(&retry_report), "LIBRARY_CONTRACT_BROKEN");
    assert_eq!(
        retry_state.allocations.load(Ordering::SeqCst),
        super::TOKEN_COMMIT_RETRIES
    );
    assert_eq!(
        retry_state.releases.load(Ordering::SeqCst),
        super::TOKEN_COMMIT_RETRIES,
        "every uncommitted host string must be released on retry exhaustion"
    );
}

#[test]
fn str_case_3_module_case_exports_fail_closed_on_negative_inputs() {
    let host = minimal_host_table();
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    let misaligned_str = ptr::without_provenance_mut::<*mut c_char>(1);
    let exports: [extern "C" fn(*const bn_ctx, *const c_char, *mut *mut c_char) -> i32; 2] =
        [bn_string_to_lower, bn_string_to_upper];
    for export in exports {
        let mut out_str: *mut c_char = ptr::without_provenance_mut::<c_char>(8);
        assert_eq!(
            export(ptr::null(), c"Ab".as_ptr(), &raw mut out_str),
            BN_STOP
        );
        assert!(out_str.is_null());

        assert_eq!(
            export(&raw const ctx, c"Ab".as_ptr(), misaligned_str),
            BN_STOP
        );
        assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");

        assert_eq!(
            export(&raw const ctx, c"Ab".as_ptr(), ptr::null_mut()),
            BN_STOP
        );
        assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");

        out_str = ptr::without_provenance_mut::<c_char>(8);
        assert_eq!(
            export(&raw const ctx, ptr::null(), &raw mut out_str),
            BN_STOP
        );
        assert!(out_str.is_null());
        assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");
    }
}
