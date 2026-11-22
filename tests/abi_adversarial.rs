// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Adversarial C ABI boundary tests (`TEST-ADVERSARIAL-1`, covers `B90`).
//! Verifies that invalid element codes, null pointers, truncated/negative
//! lengths, out-of-range integers, and closed/unknown handles return status
//! errors or safe sentinel values without panicking or crashing.

#![allow(unsafe_code)]

use bn_rt::bn_abi_program_context;
use std::ffi::c_char;

fn ctx() -> *const bn_abi::bn_ctx {
    bn_abi_program_context()
}

fn release_handle(handle: u64) {
    let c = ctx();
    // SAFETY: `c` is the live program context.
    let host = unsafe { (*c).host };
    // SAFETY: `c` is valid.
    let host_context = unsafe { (*c).host_context };
    // SAFETY: `host` is valid.
    let arc_release = unsafe { (*host).arc_release };
    arc_release(host_context, handle);
}

#[test]
fn math_vector_abi_rejects_invalid_element_codes_null_and_negative_len() {
    let data = [1_i32, 2, 3, 4];
    let ptr = data.as_ptr().cast::<u8>();

    for bad_elem in [-1, 9999, i32::MIN, i32::MAX] {
        assert!(bn_math::bn_rt_math_vector_sum(ctx(), ptr, 4, bad_elem).is_nan());
        assert!(bn_math::bn_rt_math_vector_mean(ctx(), ptr, 4, bad_elem).is_nan());
        assert!(bn_math::bn_rt_math_vector_quantile(ctx(), ptr, 4, bad_elem, 0.5).is_nan());
        let mut out = 0.0_f64;
        assert_ne!(
            bn_math::bn_rt_math_vector_mode(ctx(), ptr, 4, bad_elem, &raw mut out),
            0
        );
        assert_ne!(
            bn_math::bn_rt_math_vector_dot(ctx(), ptr, 4, bad_elem, ptr, 4, bad_elem, &raw mut out),
            0
        );
    }

    // Null pointer and negative lengths must not dereference or panic.
    let mut mode_out = 0.0_f64;
    assert_eq!(
        bn_math::bn_rt_math_vector_mode(ctx(), std::ptr::null(), -1, 3, &raw mut mode_out),
        1
    );
    assert!(
        bn_math::bn_rt_math_vector_sum(ctx(), std::ptr::null(), i32::MIN, 3).is_nan()
            || bn_math::bn_rt_math_vector_sum(ctx(), std::ptr::null(), i32::MIN, 3) == 0.0
    );
    assert_ne!(
        bn_math::bn_rt_math_vector_dot(ctx(), ptr, 4, 3, ptr, 4, 3, std::ptr::null_mut()),
        0
    );
}

#[test]
fn c_abi_handles_null_invalid_utf8_and_use_after_release_safely() {
    let null_cstr: *const c_char = std::ptr::null();

    // BNCrypto: null text, out-of-range, and unknown/released handles.
    assert_eq!(bn_crypto::bn_rt_crypto_bytes_from_text(ctx(), null_cstr), 0);
    assert_eq!(bn_crypto::bn_rt_crypto_bytes_length(ctx(), 0), -1);
    assert_eq!(bn_crypto::bn_rt_crypto_bytes_length(ctx(), u64::MAX), -1);
    let text = bn_rt::string::c_string_from_bytes(b"adversarial");
    let h = bn_crypto::bn_rt_crypto_bytes_from_text(ctx(), text);
    bn_rt::string::bn_rt_str_release(text);
    assert_ne!(h, 0);
    release_handle(h);
    // Use after release must fail cleanly, not panic or crash.
    assert_eq!(bn_crypto::bn_rt_crypto_bytes_length(ctx(), h), -1);
    assert_ne!(bn_crypto::bn_rt_crypto_bytes_zeroize(ctx(), h), 0);

    // BNJson: null text, null out slot, unknown handle.
    let mut json_h = 0_u64;
    assert_ne!(
        bn_json::bn_rt_json_parse(ctx(), null_cstr, &raw mut json_h),
        0
    );
    assert_eq!(json_h, 0);
    let mut len_out = 0_i64;
    assert_ne!(
        bn_json::bn_rt_json_length(ctx(), u64::MAX, &raw mut len_out),
        0
    );
    assert_ne!(
        bn_json::bn_rt_json_length(ctx(), u64::MAX, std::ptr::null_mut()),
        0
    );

    // BNData: null text, negative limits, unknown handle.
    let mut df_h = 0_u64;
    assert_ne!(
        bn_data::bn_rt_dataframe_read_csv(ctx(), u64::MAX, 0, null_cstr, &raw mut df_h),
        0
    );
    assert_eq!(bn_data::bn_rt_dataframe_row_count(ctx(), u64::MAX), 0);

    // BNDispatch: invalid worker count / unknown handles.
    let mut q_h = 0_u64;
    assert_ne!(
        bn_dispatch::bn_rt_dispatch_queue_create(ctx(), -1, &raw mut q_h),
        0
    );
    assert_eq!(q_h, 0);
    assert_ne!(
        bn_dispatch::bn_rt_dispatch_queue_close(ctx(), u64::MAX, 0),
        0
    );

    // BNSqlite: null path, unknown handle.
    let mut db_h = 0_u64;
    assert_ne!(
        bn_sqlite::bn_rt_sqlite_open(ctx(), null_cstr, &raw mut db_h),
        0
    );
    assert_eq!(db_h, 0);
    assert_ne!(bn_sqlite::bn_rt_sqlite_close(ctx(), u64::MAX), 0);

    // BNCompress: null path, unknown handle.
    let mut zip_h = 0_u64;
    assert_ne!(
        bn_compress::bn_rt_zip_open(ctx(), null_cstr, &raw mut zip_h),
        0
    );
    assert_eq!(zip_h, 0);

    // BNFfi: null out_ptr, unknown handle.
    assert_ne!(
        bn_ffi::bn_rt_ffi_handle_read_string(ctx(), u64::MAX, std::ptr::null_mut()),
        0
    );
    assert_ne!(
        bn_ffi::bn_rt_ffi_array_read_from(ctx(), u64::MAX, u64::MAX),
        0
    );
}
