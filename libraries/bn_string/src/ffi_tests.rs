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
use bn_provider_abi::numeric::NumericElement;

use crate::abi_types::{
    ABI_VERSION, BN_NULL_ARGUMENT, BN_OK, BN_STOP, BnLibraryDestructor, BnStringBytes,
    HOST_STRING_MAX_BYTES, bn_ctx, bn_host_v1, bn_library_info, bn_report,
};

use super::{
    bn_string_string_concat, bn_string_string_destroy, bn_string_string_native_char_at,
    bn_string_string_native_tokenizer, bn_string_string_new, bn_string_string_to_lower,
    bn_string_string_to_string, bn_string_string_to_upper, bn_string_string_trim,
    bn_string_to_lower, bn_string_to_upper, bn_string_tokenizer_destroy,
    bn_string_tokenizer_native_next, bn_string_tokenizer_new, bn_string_tokenizer_reset,
};

#[path = "ffi_chunker_tests.rs"]
mod chunker_member;
#[path = "ffi_export_tests.rs"]
mod exports;
#[path = "ffi_tokenizer_tests.rs"]
mod tokenizer;

/// Calls each member that answers a plain value and gives the value, or the
/// status of its stop; a stop leaves the out-slot at its initial value.
macro_rules! answers {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)*) => {$(
        fn $name(ctx: *const bn_ctx, $($arg: $ty),*) -> Result<$out, i32> {
            let mut out = <$out>::default();
            let status = super::$name(ctx, $($arg,)* &raw mut out);
            if status == BN_OK {
                return Ok(out);
            }
            assert!(out.to_ne_bytes().iter().all(|byte| *byte == 0));
            Err(status)
        }
    )*};
}

answers! {
    bn_string_chunker_native_has_next(handle: u64) -> i32;
    bn_string_chunker_position(handle: u64) -> i64;
    bn_string_string_contains(handle: u64, needle: *const c_char) -> i32;
    bn_string_string_is_empty(handle: u64) -> i32;
    bn_string_string_len(handle: u64) -> i64;
    bn_string_string_length(handle: u64) -> i64;
    bn_string_string_native_index_of(handle: u64, needle: *const c_char) -> i64;
    bn_string_tokenizer_native_has_next(handle: u64) -> i32;
}

/// What one read of a number answers.
#[derive(Debug, PartialEq)]
enum Read {
    Na,
    Whole { kind: i64, value: i64 },
    Float(f64),
}

/// Calls an export that reads a number, with the region the module lends it;
/// a stop leaves the out-slot, the flag and the region as they were.
fn read_number(
    export: impl FnOnce(*mut u8, i32, i32, *mut f64, *mut u8) -> i32,
) -> Result<Read, i32> {
    let (mut whole, mut out, mut na) = ([0_i64; 2], 0.0_f64, 0_u8);
    let status = export(
        whole.as_mut_ptr().cast(),
        2,
        NumericElement::Int64 as i32,
        &raw mut out,
        &raw mut na,
    );
    if status != BN_OK {
        assert_eq!((whole, out.to_bits(), na), ([0, 0], 0, 0));
        return Err(status);
    }
    Ok(match (na, whole) {
        (0, _) => Read::Float(out),
        (_, [0, _]) => Read::Na,
        (_, [kind, value]) => Read::Whole { kind, value },
    })
}

fn bn_string_native_to_number(ctx: *const bn_ctx, text: *const c_char) -> Result<Read, i32> {
    read_number(|ptr, len, element, out, na| {
        super::bn_string_native_to_number(ctx, text, ptr, len, element, out, na)
    })
}

fn bn_string_string_native_to_number(ctx: *const bn_ctx, handle: u64) -> Result<Read, i32> {
    read_number(|ptr, len, element, out, na| {
        super::bn_string_string_native_to_number(ctx, handle, ptr, len, element, out, na)
    })
}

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

extern "C" fn stub_borrowed_region(_: *mut c_void, _: u32) -> u64 {
    0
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
        borrowed_region_id: stub_borrowed_region,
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
    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 99, 0, &raw mut out),
        BN_STOP
    );
    assert!(out.is_null());
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 99, &raw mut out),
        BN_STOP
    );
    assert!(out.is_null());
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
    assert_eq!(
        bn_string_native_to_number(&raw const ctx, ptr::null()),
        Ok(Read::Na)
    );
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
        Err(BN_STOP),
        "null ctx stops"
    );
    assert_eq!(
        bn_string_native_to_number(ptr::null(), ptr::null()),
        Err(BN_STOP),
        "null ctx stops"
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
        bn_string_native_to_number(&raw const ctx_bad, ptr::null()),
        Err(BN_STOP),
        "wrong host ABI stops"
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
        borrowed_region_id,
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
        Err(BN_STOP),
        "misaligned ctx stops"
    );
    let misaligned_u64 = ptr::without_provenance_mut::<u64>(1);
    assert_eq!(
        bn_string_string_to_upper(short_ptr, 1, misaligned_u64),
        BN_NULL_ARGUMENT,
        "misaligned out handle pointer rejected"
    );
    let misaligned_str = ptr::without_provenance_mut::<*mut c_char>(1);
    assert_eq!(
        bn_string_string_to_string(short_ptr, 1, misaligned_str),
        BN_NULL_ARGUMENT,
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
        bn_string_native_to_number(&raw const ctx, ptr::null()),
        Ok(Read::Whole { kind: 1, value: 42 }),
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
        bn_string_native_to_number(&raw const ctx_huge, ptr::null()),
        Err(BN_STOP),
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
        BN_NULL_ARGUMENT
    );
    assert_eq!(
        bn_string_string_to_upper(&raw const ctx, 1, ptr::null_mut()),
        BN_NULL_ARGUMENT
    );
    assert_eq!(
        bn_string_string_concat(&raw const ctx, 1, ptr::null(), ptr::null_mut()),
        BN_NULL_ARGUMENT
    );
    assert_eq!(
        bn_string_string_to_string(&raw const ctx, 1, ptr::null_mut()),
        BN_NULL_ARGUMENT
    );

    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 1, 0, ptr::null_mut()),
        BN_NULL_ARGUMENT
    );
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, ptr::null_mut()),
        BN_NULL_ARGUMENT
    );

    assert_eq!(
        counting.arc_registrations.load(Ordering::SeqCst),
        0,
        "no ARC handle registered when out pointer is null"
    );
    assert_eq!(
        counting.string_allocs.load(Ordering::SeqCst),
        0,
        "no host STRING allocated when the out pointer is null"
    );
    assert_eq!(
        counting
            .tokenizer_payload
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_token(),
        Some("a"),
        "tokenizer cursor was not advanced when the out pointer was null"
    );

    assert_eq!(
        bn_string_string_is_empty(&raw const ctx, 1),
        Ok(0),
        "non-empty string returns FALSE (0)"
    );
    assert_eq!(
        bn_string_string_is_empty(&raw const ctx, 3),
        Ok(1),
        "empty string returns TRUE (1)"
    );
    assert_eq!(
        bn_string_tokenizer_native_has_next(&raw const ctx, 2),
        Ok(1)
    );
    assert_eq!(
        bn_string_string_is_empty(&raw const ctx, 99),
        Err(BN_STOP),
        "unknown handle stops"
    );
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
