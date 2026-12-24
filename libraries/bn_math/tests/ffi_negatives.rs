// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Direct FFI layout equivalence and adversarial boundary tests for `bn_math`.

use std::ffi::CStr;
use std::mem::{align_of, offset_of, size_of};
use std::ptr;

use bn_math::{
    bn_ctx, bn_library_info, bn_math_abs_int8, bn_math_abs_int32, bn_math_abs_int64, bn_math_dot,
    bn_math_max_float32_vector, bn_math_max_float64_vector, bn_math_max_int16_vector,
    bn_math_max_int32_vector, bn_math_mean, bn_math_median, bn_math_min_int32_vector,
    bn_math_min_uint64_vector, bn_math_mode, bn_math_quantile, bn_math_sqrt, bn_math_sum,
    bn_math_todate, bn_math_totime, bn_report,
};
use bn_provider_abi::abi_types::{ABI_VERSION, BN_NULL_ARGUMENT, BN_OK, BN_STOP};
use bn_provider_abi::numeric::NumericElement;
use bn_types::numeric_abi::NumericElement as HostNumericElement;
use bn_types::{FloatType, IntegerType};

fn empty_report() -> bn_report {
    bn_report {
        code: 0,
        operation: ptr::null_mut(),
        message: ptr::null_mut(),
        cause: ptr::null_mut(),
        domain: std::ptr::null_mut(),
    }
}

fn test_ctx(report: &mut bn_report) -> bn_ctx {
    bn_ctx {
        abi_version: ABI_VERSION,
        size: u32::try_from(size_of::<bn_ctx>()).unwrap_or(0),
        host: ptr::null(),
        host_context: ptr::null_mut(),
        copy: ptr::null_mut(),
        report: &raw mut *report,
    }
}

#[allow(unsafe_code, reason = "reads static CStr diagnostic set by bn_math")]
fn report_message(report: &bn_report) -> String {
    if report.message.is_null() {
        return String::new();
    }
    // SAFETY: `bn_math` writes static NUL-terminated ASCII CStr diagnostic ids.
    unsafe { CStr::from_ptr(report.message) }
        .to_string_lossy()
        .into_owned()
}

#[test]
fn provider_abi_layout_and_numeric_codes_match_host_exactly() {
    assert_eq!(ABI_VERSION, bn_abi::ABI_VERSION, "ABI_VERSION");
    assert_eq!(BN_OK, bn_abi::BN_OK, "BN_OK");
    assert_eq!(
        BN_NULL_ARGUMENT,
        bn_abi::BN_NULL_ARGUMENT,
        "BN_NULL_ARGUMENT"
    );
    assert_eq!(BN_STOP, bn_abi::BN_STOP, "BN_STOP");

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
        offset_of!(bn_report, message),
        offset_of!(bn_abi::bn_report, message),
        "bn_report.message offset"
    );
    assert_eq!(
        size_of::<bn_library_info>(),
        size_of::<bn_abi::bn_library_info>(),
        "bn_library_info size"
    );

    let pairs = [
        (
            NumericElement::Byte,
            HostNumericElement::Integer(IntegerType::Byte),
        ),
        (
            NumericElement::Int8,
            HostNumericElement::Integer(IntegerType::Int8),
        ),
        (
            NumericElement::Int16,
            HostNumericElement::Integer(IntegerType::Int16),
        ),
        (
            NumericElement::Int32,
            HostNumericElement::Integer(IntegerType::Int32),
        ),
        (
            NumericElement::Int64,
            HostNumericElement::Integer(IntegerType::Int64),
        ),
        (
            NumericElement::UInt16,
            HostNumericElement::Integer(IntegerType::UInt16),
        ),
        (
            NumericElement::UInt32,
            HostNumericElement::Integer(IntegerType::UInt32),
        ),
        (
            NumericElement::UInt64,
            HostNumericElement::Integer(IntegerType::UInt64),
        ),
        (
            NumericElement::Float32,
            HostNumericElement::Float(FloatType::Float32),
        ),
        (
            NumericElement::Float64,
            HostNumericElement::Float(FloatType::Float64),
        ),
    ];
    for (local, host) in pairs {
        assert_eq!(
            local as i32,
            host.code(),
            "element code mismatch for {local:?}"
        );
        assert_eq!(
            NumericElement::from_code(host.code()),
            Some(local),
            "from_code roundtrip"
        );
    }
    assert_eq!(NumericElement::from_code(-1), None, "negative element code");
    assert_eq!(
        NumericElement::from_code(10),
        None,
        "out-of-range element code"
    );
}

#[test]
fn ffi_rejects_invalid_elements_null_ptrs_negative_lengths_and_records_stops() {
    let data = [1_i32, 2, 3, 4];
    let ptr = data.as_ptr().cast::<u8>();
    let mut report = empty_report();
    let ctx = test_ctx(&mut report);

    for bad_elem in [-1, 10, 9999, i32::MIN, i32::MAX] {
        let mut out = 0.0_f64;
        assert_eq!(
            bn_math_sum(&raw const ctx, ptr, 4, bad_elem, &raw mut out),
            BN_NULL_ARGUMENT,
            "sum bad elem"
        );
        assert_eq!(
            bn_math_mean(&raw const ctx, ptr, 4, bad_elem, &raw mut out),
            BN_NULL_ARGUMENT,
            "mean bad elem"
        );
        assert_eq!(
            bn_math_quantile(&raw const ctx, ptr, 4, bad_elem, 0.5, &raw mut out),
            BN_NULL_ARGUMENT,
            "quantile bad elem"
        );
        assert_eq!(out.to_bits(), 0, "a failure is never written as a value");
        let mut na = 0_u8;
        assert_eq!(
            bn_math_mode(&raw const ctx, ptr, 4, bad_elem, &raw mut out, &raw mut na),
            BN_NULL_ARGUMENT,
            "mode bad elem"
        );
        assert_eq!(
            bn_math_dot(
                &raw const ctx,
                ptr,
                4,
                bad_elem,
                ptr,
                4,
                bad_elem,
                &raw mut out
            ),
            BN_NULL_ARGUMENT,
            "dot bad elem"
        );
    }

    // Null pointer with positive len or negative len must fail cleanly without dereferencing.
    let mut f_out = 0.0_f64;
    let mut na = 0_u8;
    assert_eq!(
        bn_math_mode(
            &raw const ctx,
            ptr::null(),
            -1,
            3,
            &raw mut f_out,
            &raw mut na
        ),
        BN_NULL_ARGUMENT,
        "mode negative len"
    );
    assert_eq!(
        bn_math_mode(
            &raw const ctx,
            ptr::null(),
            4,
            3,
            &raw mut f_out,
            &raw mut na
        ),
        BN_NULL_ARGUMENT,
        "mode null ptr positive len"
    );
    assert_eq!(na, 0, "a broken contract never reads as NA");
    assert_eq!(
        bn_math_sum(&raw const ctx, ptr::null(), i32::MIN, 3, &raw mut f_out),
        BN_NULL_ARGUMENT,
        "sum negative len"
    );
    assert_eq!(
        bn_math_sum(&raw const ctx, ptr, 4, 3, ptr::null_mut()),
        BN_NULL_ARGUMENT,
        "sum null out slot"
    );
    assert_eq!(
        bn_math_dot(&raw const ctx, ptr, 4, 3, ptr, 4, 3, ptr::null_mut()),
        BN_NULL_ARGUMENT,
        "dot null out slot"
    );
}

#[test]
fn ffi_records_numeric_overflow_index_length_and_format_stops() {
    let data = [1_i32, 2, 3, 4];
    let ptr = data.as_ptr().cast::<u8>();
    let mut report = empty_report();
    let ctx = test_ctx(&mut report);
    let mut f_out = 0.0_f64;
    let mut i_out = 0_i64;
    assert_eq!(
        bn_math_abs_int8(&raw const ctx, -128, &raw mut i_out),
        BN_STOP,
        "abs_int8 min stop"
    );
    assert_eq!(report_message(&report), "NUMERIC_OVERFLOW", "abs_int8 diag");

    assert_eq!(
        bn_math_abs_int32(&raw const ctx, i32::MIN, &raw mut i_out),
        BN_STOP,
        "abs_int32 min stop"
    );
    assert_eq!(
        report_message(&report),
        "NUMERIC_OVERFLOW",
        "abs_int32 diag"
    );

    assert_eq!(
        bn_math_abs_int64(&raw const ctx, i64::MIN, &raw mut i_out),
        BN_STOP,
        "abs_int64 min stop"
    );
    assert_eq!(
        report_message(&report),
        "NUMERIC_OVERFLOW",
        "abs_int64 diag"
    );

    assert_eq!(
        bn_math_min_int32_vector(&raw const ctx, ptr::null(), 0, 3, &raw mut i_out),
        BN_STOP,
        "min empty vector stop"
    );
    assert_eq!(
        report_message(&report),
        "INDEX_OUT_OF_BOUNDS",
        "min empty diag"
    );

    assert_eq!(
        bn_math_dot(&raw const ctx, ptr, 4, 3, ptr, 3, 3, &raw mut f_out),
        BN_STOP,
        "dot mismatch stop"
    );
    assert_eq!(
        report_message(&report),
        "VECTOR_LENGTH_MISMATCH",
        "dot mismatch diag"
    );

    assert_eq!(
        bn_math_todate(&raw const ctx, i64::MAX, &raw mut i_out),
        BN_STOP,
        "todate out of range stop"
    );
    assert_eq!(
        report_message(&report),
        "FORMAT_OUT_OF_RANGE",
        "todate diag"
    );

    assert_eq!(
        bn_math_totime(&raw const ctx, i64::MIN, &raw mut i_out),
        BN_STOP,
        "totime out of range stop"
    );
    assert_eq!(
        report_message(&report),
        "FORMAT_OUT_OF_RANGE",
        "totime diag"
    );

    // Null ctx must never crash on stop or ok paths.
    assert_eq!(
        bn_math_abs_int32(ptr::null(), -42, &raw mut i_out),
        BN_OK,
        "null ctx ok"
    );
    assert_eq!(i_out, 42, "abs_int32(-42)");
    assert_eq!(
        bn_math_abs_int32(ptr::null(), i32::MIN, &raw mut i_out),
        BN_STOP,
        "null ctx stop"
    );
}

#[test]
fn typed_vector_exports_reject_a_mismatched_element_code() {
    let ints = [7_i32, -2, 9];
    let int_ptr = ints.as_ptr().cast::<u8>();
    let wide = [i64::MAX, 1, 2];
    let wide_ptr = wide.as_ptr().cast::<u8>();
    let floats = [1.5_f64, -0.5];
    let float_ptr = floats.as_ptr().cast::<u8>();
    let mut report = empty_report();
    let ctx = test_ctx(&mut report);
    let mut i_out = 0_i64;
    let mut f_out = 0.0_f64;

    let int32 = NumericElement::Int32 as i32;
    let int64 = NumericElement::Int64 as i32;
    let float64 = NumericElement::Float64 as i32;

    assert_eq!(
        bn_math_min_int32_vector(&raw const ctx, int_ptr, 3, int32, &raw mut i_out),
        BN_OK,
        "matching element code"
    );
    assert_eq!(i_out, -2, "MIN_INT32_VECTOR");

    // A FLOAT vector is not an empty INT32 vector: no INDEX_OUT_OF_BOUNDS stop.
    report = empty_report();
    let ctx = test_ctx(&mut report);
    assert_eq!(
        bn_math_min_int32_vector(&raw const ctx, float_ptr, 2, float64, &raw mut i_out),
        BN_NULL_ARGUMENT,
        "float elements into an INT32 vector export"
    );
    assert!(
        report.message.is_null(),
        "no stop recorded for a contract break"
    );

    // An INT64 vector into the INT32 export must not truncate.
    i_out = 0;
    assert_eq!(
        bn_math_max_int32_vector(&raw const ctx, wide_ptr, 3, int64, &raw mut i_out),
        BN_NULL_ARGUMENT,
        "INT64 elements into an INT32 vector export"
    );
    assert_eq!(i_out, 0, "out slot untouched");

    // An INT32 vector into the FLOAT vector export.
    assert_eq!(
        bn_math_max_float64_vector(&raw const ctx, int_ptr, 3, int32, &raw mut f_out),
        BN_NULL_ARGUMENT,
        "INT32 elements into a FLOAT vector export"
    );
    assert_eq!(
        bn_math_max_float32_vector(&raw const ctx, float_ptr, 2, float64, &raw mut f_out),
        BN_NULL_ARGUMENT,
        "FLOAT elements into a FLOAT32 vector export"
    );
    assert_eq!(
        bn_math_min_uint64_vector(&raw const ctx, wide_ptr, 3, int64, &raw mut i_out),
        BN_NULL_ARGUMENT,
        "INT64 elements into a UINT64 vector export"
    );
}

/// `MODE` is `FLOAT OR NA`: NA comes through the flag with status 0, a value
/// through `out`; a missing flag slot breaks the contract, never reads as NA.
#[test]
fn mode_returns_na_through_its_flag_and_never_through_its_status() {
    let mut report = empty_report();
    let ctx = test_ctx(&mut report);
    let mut f_out = 0.0_f64;
    let mut na = 0_u8;
    let tie = [1.0_f64, 2.0];
    let tie_ptr = tie.as_ptr().cast::<u8>();
    assert_eq!(
        bn_math_mode(&raw const ctx, tie_ptr, 2, 9, &raw mut f_out, &raw mut na),
        0,
        "mode tie status"
    );
    assert_eq!(na, 1, "mode tie is NA through the flag");
    let single = [4.0_f64, 4.0, 1.0];
    let mut value_na = 0_u8;
    assert_eq!(
        bn_math_mode(
            &raw const ctx,
            single.as_ptr().cast::<u8>(),
            3,
            9,
            &raw mut f_out,
            &raw mut value_na
        ),
        0,
        "mode value status"
    );
    assert_eq!((f_out, value_na), (4.0, 0), "mode value");
    assert_eq!(
        bn_math_mode(
            &raw const ctx,
            tie_ptr,
            2,
            9,
            &raw mut f_out,
            ptr::null_mut()
        ),
        BN_NULL_ARGUMENT,
        "mode without an NA slot"
    );
}

/// A member that has a value writes it with status 0; a scalar member with
/// a NaN argument answers NaN as data (bnmath.md), never as a failure.
#[test]
fn scalar_and_vector_members_answer_through_their_out_slot() {
    let mut report = empty_report();
    let ctx = test_ctx(&mut report);
    let mut f_out = 0.0_f64;
    assert_eq!(bn_math_sqrt(&raw const ctx, 9.0, &raw mut f_out), BN_OK);
    assert_eq!(f_out.to_bits(), 3.0_f64.to_bits(), "SQRT(9)");
    assert_eq!(
        bn_math_sqrt(&raw const ctx, f64::NAN, &raw mut f_out),
        BN_OK
    );
    assert!(f_out.is_nan(), "SQRT(NaN) is NaN data");
    assert_eq!(
        bn_math_sqrt(&raw const ctx, 9.0, ptr::null_mut()),
        BN_NULL_ARGUMENT,
        "SQRT without an out slot"
    );

    // An unaligned INT16 vector is read in place.
    let mut bytes = vec![0_u8];
    for value in [3_i16, -1, 7] {
        bytes.extend_from_slice(&value.to_ne_bytes());
    }
    let int16 = NumericElement::Int16 as i32;
    // SAFETY: one byte past the start of a live vector.
    #[allow(unsafe_code, reason = "an unaligned host vector")]
    let unaligned = unsafe { bytes.as_ptr().add(1) };
    assert_eq!(
        bn_math_sum(&raw const ctx, unaligned, 3, int16, &raw mut f_out),
        BN_OK
    );
    assert_eq!(
        f_out.to_bits(),
        9.0_f64.to_bits(),
        "SUM of an unaligned INT16 vector"
    );
    assert_eq!(
        bn_math_median(&raw const ctx, unaligned, 3, int16, &raw mut f_out),
        BN_OK
    );
    assert_eq!(
        f_out.to_bits(),
        3.0_f64.to_bits(),
        "MEDIAN of an unaligned INT16 vector"
    );
    let mut i_out = 0_i64;
    assert_eq!(
        bn_math_max_int16_vector(&raw const ctx, unaligned, 3, int16, &raw mut i_out),
        BN_OK
    );
    assert_eq!(i_out, 7, "MAX of an unaligned INT16 vector");
}
