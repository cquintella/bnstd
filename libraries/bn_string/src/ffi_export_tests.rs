// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Every `bn_string` export refuses a null context, a null output, a dead
//! handle and a text outside its bounds.

use super::*;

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
    assert_eq!(
        bn_string_native_to_number_kind(ptr::null(), ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_int32(ptr::null(), ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_int64(ptr::null(), ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_float(ptr::null(), ptr::null()).map(f64::to_bits),
        Err(BN_STOP)
    );

    assert_eq!(
        bn_string_native_to_number_kind(misaligned_ctx, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_int32(misaligned_ctx, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_int64(misaligned_ctx, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_float(misaligned_ctx, ptr::null()).map(f64::to_bits),
        Err(BN_STOP)
    );

    for bad_string_bytes in [
        invalid_utf8_bytes,
        over_limit_string_bytes,
        failing_string_bytes,
    ] {
        let mut host = minimal_host_table();
        host.string_bytes = bad_string_bytes;
        let mut report = empty_report();
        let ctx = make_ctx(&raw const host, &raw mut report);
        assert_eq!(
            bn_string_native_to_number_kind(&raw const ctx, ptr::null()),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_native_to_int32(&raw const ctx, ptr::null()),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_native_to_int64(&raw const ctx, ptr::null()),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_native_to_float(&raw const ctx, ptr::null()).map(f64::to_bits),
            Err(BN_STOP)
        );
    }

    // A readable text that is no number has the kind `NA` and no number to read.
    let host = minimal_host_table();
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    assert_eq!(
        bn_string_native_to_number_kind(&raw const ctx, ptr::null()),
        Ok(0)
    );
    assert_eq!(
        bn_string_native_to_int32(&raw const ctx, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_int64(&raw const ctx, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_float(&raw const ctx, ptr::null()).map(f64::to_bits),
        Err(BN_STOP)
    );

    let mut wrong_abi_host = minimal_host_table();
    wrong_abi_host.abi_version = ABI_VERSION + 1;
    let mut report = empty_report();
    let ctx_bad = make_ctx(&raw const wrong_abi_host, &raw mut report);
    assert_eq!(
        bn_string_native_to_int32(&raw const ctx_bad, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_int64(&raw const ctx_bad, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_native_to_float(&raw const ctx_bad, ptr::null()).map(f64::to_bits),
        Err(BN_STOP)
    );
}

#[test]
fn string_query_and_number_exports_fail_closed_on_negative_inputs() {
    let misaligned_ctx = ptr::without_provenance::<bn_ctx>(1);
    for bad_ctx in [ptr::null(), misaligned_ctx] {
        assert_eq!(bn_string_string_len(bad_ctx, 1), Err(BN_STOP));
        assert_eq!(bn_string_string_length(bad_ctx, 1), Err(BN_STOP));
        assert_eq!(bn_string_string_is_empty(bad_ctx, 1), Err(BN_STOP));
        assert_eq!(
            bn_string_string_contains(bad_ctx, 1, ptr::null()),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_string_native_index_of(bad_ctx, 1, ptr::null()),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_string_native_number_kind(bad_ctx, 1),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_string_native_number_int32(bad_ctx, 1),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_string_native_number_int64(bad_ctx, 1),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_string_native_number_float(bad_ctx, 1).map(f64::to_bits),
            Err(BN_STOP)
        );
    }

    let mut state = new_counting_host();
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_counting_payload;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();

    // Valid receiver sanity for length alias and non-numeric number conversions.
    assert_eq!(bn_string_string_length(&raw const ctx, 1), Ok(5));
    assert_eq!(
        bn_string_string_native_number_kind(&raw const ctx, 1),
        Ok(0)
    );
    assert_eq!(
        bn_string_string_native_number_int32(&raw const ctx, 1),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_string_native_number_int64(&raw const ctx, 1),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_string_native_number_float(&raw const ctx, 1).map(f64::to_bits),
        Err(BN_STOP)
    );

    // Invalid handle (99) fails closed across all query and number exports.
    assert_eq!(bn_string_string_len(&raw const ctx, 99), Err(BN_STOP));
    assert_eq!(bn_string_string_length(&raw const ctx, 99), Err(BN_STOP));
    assert_eq!(bn_string_string_is_empty(&raw const ctx, 99), Err(BN_STOP));
    assert_eq!(
        bn_string_string_contains(&raw const ctx, 99, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_string_native_index_of(&raw const ctx, 99, ptr::null()),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_string_native_number_kind(&raw const ctx, 99),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_string_native_number_int32(&raw const ctx, 99),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_string_native_number_int64(&raw const ctx, 99),
        Err(BN_STOP)
    );
    assert_eq!(
        bn_string_string_native_number_float(&raw const ctx, 99).map(f64::to_bits),
        Err(BN_STOP)
    );

    // Valid receiver + invalid needle (invalid UTF-8, >16 MiB, host error) fails closed.
    for bad_needle in [
        invalid_utf8_bytes,
        over_limit_string_bytes,
        failing_string_bytes,
    ] {
        host.string_bytes = bad_needle;
        ctx.host = &raw const host;
        assert_eq!(
            bn_string_string_contains(&raw const ctx, 1, ptr::null()),
            Err(BN_STOP)
        );
        assert_eq!(
            bn_string_string_native_index_of(&raw const ctx, 1, ptr::null()),
            Err(BN_STOP)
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
            assert_eq!(call(&ctx, bad_out), BN_NULL_ARGUMENT);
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

    is_na = 0;
    assert_eq!(
        bn_string_string_native_char_at(&raw const ctx, 1, 0, misaligned_str, &raw mut is_na),
        BN_NULL_ARGUMENT
    );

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

    is_na = 0;
    assert_eq!(
        bn_string_tokenizer_native_next(&raw const ctx, 2, misaligned_str, &raw mut is_na),
        BN_NULL_ARGUMENT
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
            BN_NULL_ARGUMENT
        );

        assert_eq!(
            export(&raw const ctx, c"Ab".as_ptr(), ptr::null_mut()),
            BN_NULL_ARGUMENT
        );

        out_str = ptr::without_provenance_mut::<c_char>(8);
        assert_eq!(
            export(&raw const ctx, ptr::null(), &raw mut out_str),
            BN_STOP
        );
        assert!(out_str.is_null());
        assert_eq!(report_message(&report), "LIBRARY_CONTRACT_BROKEN");
    }
}
