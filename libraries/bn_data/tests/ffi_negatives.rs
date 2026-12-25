// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Adversarial calls straight into the `bn_data` exports: a null or
//! host-less context, null pointers, bad lengths and element codes, and
//! unknown handles are a failure status, never a crash or a value.

use std::mem::size_of;
use std::ptr;

use bn_data::{
    bn_ctx, bn_data_data_frame_add_integer_column, bn_data_data_frame_add_string_column,
    bn_data_data_frame_column_count, bn_data_data_frame_destroy, bn_data_data_frame_mean,
    bn_data_data_frame_new, bn_data_data_frame_row_count, bn_data_native_check_separator,
    bn_data_native_parse_csv, bn_report,
};
use bn_provider_abi::abi_types::{ABI_VERSION, BN_OK};

fn empty_report() -> bn_report {
    bn_report {
        code: 0,
        operation: ptr::null_mut(),
        message: ptr::null_mut(),
        cause: ptr::null_mut(),
        domain: std::ptr::null_mut(),
    }
}

/// A well-formed context with no host table: every call that needs the host
/// (a handle, a STRING) must refuse.
fn hostless_ctx(report: &mut bn_report) -> bn_ctx {
    bn_ctx {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_ctx>()).unwrap_or(0),
        host: ptr::null(),
        host_context: ptr::null_mut(),
        copy: ptr::null_mut(),
        report: &raw mut *report,
    }
}

#[test]
fn a_null_context_is_refused_by_every_kind_of_export() {
    let mut handle = 0_u64;
    let mut count = 0_i64;
    let mut mean = 0.0_f64;
    assert_ne!(bn_data_data_frame_new(ptr::null(), &raw mut handle), BN_OK);
    assert_eq!(handle, 0, "no handle is published without a host");
    assert_ne!(
        bn_data_data_frame_row_count(ptr::null(), 1, &raw mut count),
        BN_OK
    );
    assert_ne!(
        bn_data_data_frame_column_count(ptr::null(), 1, &raw mut count),
        BN_OK
    );
    assert_ne!(
        bn_data_native_check_separator(ptr::null(), c";".as_ptr()),
        BN_OK
    );
    assert_ne!(
        bn_data_data_frame_mean(ptr::null(), 1, c"x".as_ptr(), &raw mut mean),
        BN_OK
    );
}

#[test]
fn a_context_without_a_host_refuses_handles_and_strings() {
    let mut report = empty_report();
    let ctx = hostless_ctx(&mut report);
    let mut handle = 0_u64;
    let mut count = 0_i64;
    assert_ne!(
        bn_data_data_frame_new(&raw const ctx, &raw mut handle),
        BN_OK
    );
    assert_eq!(handle, 0);
    assert_ne!(
        bn_data_data_frame_row_count(&raw const ctx, 7, &raw mut count),
        BN_OK
    );
    assert_ne!(
        bn_data_native_check_separator(&raw const ctx, c";".as_ptr()),
        BN_OK
    );
    let mut parsed = 0_u64;
    assert_ne!(
        bn_data_native_parse_csv(
            &raw const ctx,
            c"a;b\n1;2\n".as_ptr(),
            1,
            c";".as_ptr(),
            &raw mut parsed
        ),
        BN_OK
    );
    assert_eq!(parsed, 0);
}

#[test]
fn null_pointers_bad_lengths_and_element_codes_are_refused() {
    let mut report = empty_report();
    let ctx = hostless_ctx(&mut report);
    let mut count = 0_i64;
    let values = [1_i32, 2, 3];
    assert_ne!(
        bn_data_data_frame_row_count(&raw const ctx, 7, ptr::null_mut()),
        BN_OK
    );
    assert_ne!(
        bn_data_native_check_separator(&raw const ctx, ptr::null()),
        BN_OK
    );
    for (pointer, len, element) in [
        (ptr::null::<u8>(), 3, 4),
        (values.as_ptr().cast::<u8>(), -1, 4),
        (values.as_ptr().cast::<u8>(), 3, 99),
        (values.as_ptr().cast::<u8>(), 3, 9),
    ] {
        assert_ne!(
            bn_data_data_frame_add_integer_column(
                &raw const ctx,
                1,
                c"x".as_ptr(),
                pointer,
                len,
                element
            ),
            BN_OK,
            "pointer null={} len={len} element={element}",
            pointer.is_null()
        );
    }
    assert_ne!(
        bn_data_data_frame_add_string_column(&raw const ctx, 1, c"s".as_ptr(), ptr::null(), 2, 0),
        BN_OK
    );
    assert_ne!(
        bn_data_data_frame_column_count(&raw const ctx, u64::MAX, &raw mut count),
        BN_OK
    );
}

#[test]
fn the_destructor_ignores_a_null_payload() {
    bn_data_data_frame_destroy(ptr::null_mut());
}
