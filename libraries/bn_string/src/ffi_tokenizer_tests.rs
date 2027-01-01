// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The tokenizer keeps its state across a failed allocation, a host callback
//! and a reset, and never shares a payload it cannot lock.

use super::*;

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
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out),
        BN_STOP,
        "failed string_new must stop"
    );
    assert!(out.is_null());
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

/// A host with no memory for a text: `string_new` answers `HOST_ERR_OTHER`,
/// as `bn_rt` does.
pub(super) extern "C" fn exhausted_string_new(
    _: *mut c_void,
    _: *const u8,
    _: i64,
    _: *mut *mut c_char,
) -> i32 {
    crate::abi_types::HOST_ERR_OTHER
}

#[test]
fn str_stop_1_a_host_without_memory_stops_char_at_and_next_and_keeps_the_cursor() {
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
    host.string_new = exhausted_string_new;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();

    let mut out = ptr::without_provenance_mut::<c_char>(8);
    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 1, 0, &raw mut out),
        BN_STOP
    );
    assert!(out.is_null());
    assert_eq!(report_message(&report), "ALLOCATION_TOO_LARGE");

    for _ in 0..2 {
        out = ptr::without_provenance_mut::<c_char>(8);
        report = empty_report();
        assert_eq!(
            bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out),
            BN_STOP
        );
        assert!(out.is_null());
        assert_eq!(report_message(&report), "ALLOCATION_TOO_LARGE");
        assert_eq!(
            bn_string_tokenizer_native_has_next(&raw const ctx, 2),
            Ok(1)
        );
    }
    let tokenizer = state.tokenizer_payload.get_mut();
    let tokenizer = tokenizer.unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(tokenizer.next_token(), Some("a"), "the cursor did not move");
    assert_eq!(tokenizer.next_token(), Some("b"));
    assert_eq!(
        bn_string_tokenizer_native_has_next(&raw const ctx, 2),
        Ok(0)
    );
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out),
        BN_STOP,
        "the module never asks for a field past the end"
    );
    assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");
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
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out),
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
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, &raw mut out),
        BN_OK
    );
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
    assert_eq!(bn_string_string_len(&raw const ctx, 1), Err(BN_STOP));
    assert_eq!(bn_string_string_is_empty(&raw const ctx, 1), Err(BN_STOP));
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
    assert_eq!(bn_string_string_len(&raw const ctx2, 1), Err(BN_STOP));
    assert_eq!(bn_string_string_is_empty(&raw const ctx2, 1), Err(BN_STOP));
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
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const retry_ctx, 2, &raw mut out_str),
        BN_STOP
    );
    assert!(out_str.is_null());
    assert_eq!(report_message(&retry_report), "LIBRARY_CONTRACT_BROKEN");
    assert_eq!(
        retry_state.allocations.load(Ordering::SeqCst),
        super::super::COMMIT_RETRIES
    );
    assert_eq!(
        retry_state.releases.load(Ordering::SeqCst),
        super::super::COMMIT_RETRIES,
        "every uncommitted host string must be released on retry exhaustion"
    );
}
