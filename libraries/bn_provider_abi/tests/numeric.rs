// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The in-place vector reader refuses malformed vectors without reading,
//! never reads an empty vector's pointer, decodes every element type from
//! unaligned native-endian bytes, and refuses another declared type.

#![allow(
    unsafe_code,
    clippy::panic,
    clippy::expect_used,
    reason = "integration tests of the C ABI vector reader"
)]

use std::ptr;

use bn_provider_abi::numeric::{NumericElement, Typed, with_elements, with_elements_of};

/// Collects a vector of `f64` elements, or `None` when the reader refused it.
fn floats(ptr: *const u8, len: i32, element: i32) -> Option<Vec<f64>> {
    // SAFETY: each caller passes a buffer of at least `len` elements, or a
    // case the reader refuses before reading.
    unsafe {
        with_elements(ptr, len, element, |typed| match typed {
            Typed::Float64(elements) => elements.collect(),
            other => panic!("not FLOAT: {other:?}"),
        })
    }
}

#[test]
fn malformed_vectors_are_refused_without_reading() {
    let dangling = ptr::dangling::<u8>();
    for code in [-1, 10, i32::MIN, i32::MAX] {
        assert_eq!(floats(dangling, 0, code), None, "code {code}");
    }
    assert_eq!(floats(dangling, -1, 9), None, "negative length");
    assert_eq!(floats(dangling, i32::MIN, 9), None, "least length");
    assert_eq!(floats(ptr::null(), 1, 9), None, "null with elements");
}

#[test]
fn an_empty_vector_never_reads_its_pointer() {
    assert_eq!(floats(ptr::null(), 0, 9), Some(Vec::new()));
    assert_eq!(floats(ptr::dangling(), 0, 9), Some(Vec::new()));
}

#[test]
fn every_element_type_decodes_from_unaligned_native_endian_bytes() {
    macro_rules! round_trip {
        ($ty:ty, $variant:ident, $code:expr, [$($value:expr),*]) => {{
            let values: Vec<$ty> = vec![$($value),*];
            // One leading byte makes the elements unaligned for any width.
            let mut bytes = vec![0_u8];
            for value in &values {
                bytes.extend_from_slice(&value.to_ne_bytes());
            }
            let len = i32::try_from(values.len()).expect("small vector");
            // SAFETY: `bytes[1..]` holds `len` elements of the type.
            let read = unsafe {
                with_elements(bytes.as_ptr().add(1), len, $code, |typed| match typed {
                    Typed::$variant(elements) => {
                        assert_eq!(elements.len(), values.len());
                        elements.collect::<Vec<$ty>>()
                    }
                    other => panic!("{other:?}"),
                })
            };
            assert_eq!(
                read.map(|read| read.iter().map(|value| value.to_ne_bytes()).collect::<Vec<_>>()),
                Some(values.iter().map(|value| value.to_ne_bytes()).collect()),
                stringify!($ty)
            );
        }};
    }
    round_trip!(u8, Byte, 0, [0, 1, u8::MAX]);
    round_trip!(i8, Int8, 1, [i8::MIN, -1, i8::MAX]);
    round_trip!(i16, Int16, 2, [i16::MIN, -1, i16::MAX]);
    round_trip!(i32, Int32, 3, [i32::MIN, -1, i32::MAX]);
    round_trip!(i64, Int64, 4, [i64::MIN, -1, i64::MAX]);
    round_trip!(u16, UInt16, 5, [0, 1, u16::MAX]);
    round_trip!(u32, UInt32, 6, [0, 1, u32::MAX]);
    round_trip!(u64, UInt64, 7, [0, 1 << 63, u64::MAX]);
    round_trip!(f32, Float32, 8, [f32::MIN, -0.0, f32::NAN, f32::INFINITY]);
    round_trip!(f64, Float64, 9, [f64::MIN, -0.0, f64::NAN, f64::INFINITY]);
}

#[test]
fn a_typed_reader_refuses_another_declared_type() {
    let values = [1_i32, 2];
    // SAFETY: `values` holds two `INT32` elements.
    let read = |code: i32| unsafe {
        with_elements_of(
            values.as_ptr().cast(),
            2,
            code,
            NumericElement::Int32,
            |typed| typed.len(),
        )
    };
    assert_eq!(read(3), Some(2));
    assert_eq!(read(4), None, "INT64 code for an INT32 vector");
    assert_eq!(read(6), None, "UINT32 code for an INT32 vector");
}

#[test]
fn a_region_stores_range_checked_elements_and_refuses_malformed_regions() {
    use bn_provider_abi::numeric::with_region;
    // One leading byte makes the INT16 elements unaligned.
    let mut bytes = [0_u8; 1 + 2 * 3];
    let unaligned = bytes[1..].as_mut_ptr();
    // SAFETY: `unaligned` holds three INT16 elements lent to this call.
    let stored = unsafe {
        with_region(unaligned, 3, 2, |mut region| {
            assert_eq!(region.len(), 3);
            (
                region.store_integer(0, -7),
                region.store_integer(1, i64::from(i16::MAX) + 1),
                region.store_integer(3, 1),
                region.store_float(2, 1.0),
            )
        })
    };
    assert_eq!(stored, Some((true, false, false, false)));
    assert_eq!(i16::from_ne_bytes([bytes[1], bytes[2]]), -7);
    assert_eq!(
        bytes[3..],
        [0, 0, 0, 0],
        "a refused element is never written"
    );

    let mut floats = [0.0_f32; 1];
    // SAFETY: one FLOAT32 element lent to this call.
    let narrowed = unsafe {
        with_region(floats.as_mut_ptr().cast(), 1, 8, |mut region| {
            region.store_float(0, f64::MAX)
        })
    };
    assert_eq!(narrowed, Some(true));
    assert!(floats[0].is_infinite() && floats[0].is_sign_positive());

    // SAFETY: refused before any access (a null pointer with elements).
    let null_with_elements = unsafe { with_region(ptr::null_mut(), 1, 3, |_| ()) };
    // SAFETY: as above.
    let negative = unsafe { with_region(ptr::null_mut(), -1, 3, |_| ()) };
    // SAFETY: as above.
    let unknown = unsafe { with_region(ptr::null_mut(), 0, 99, |_| ()) };
    // SAFETY: as above.
    let empty = unsafe { with_region(ptr::null_mut(), 0, 3, |region| region.is_empty()) };
    assert_eq!(null_with_elements, None, "null with elements");
    assert_eq!(negative, None, "negative length");
    assert_eq!(unknown, None, "unknown code");
    assert_eq!(empty, Some(true));
}

#[test]
fn boolean_and_string_vectors_refuse_malformed_shapes() {
    use bn_provider_abi::numeric::{with_booleans, with_string_pointers};
    let flags = [0_u8, 1, 2];
    // SAFETY: three readable bytes.
    let read = unsafe { with_booleans(flags.as_ptr(), 3, <[u8]>::to_vec) };
    assert_eq!(read, Some(vec![0, 1, 2]));
    // SAFETY: refused before any access (a null pointer with elements).
    let null_flags = unsafe { with_booleans(ptr::null(), 1, |_| ()) };
    assert_eq!(null_flags, None);
    // SAFETY: refused before any access (a negative length).
    let negative = unsafe { with_string_pointers(ptr::null(), -1, |_| ()) };
    assert_eq!(negative, None);
    let pointers = [c"a".as_ptr(), c"bc".as_ptr()];
    // SAFETY: two readable, aligned pointers.
    let count = unsafe { with_string_pointers(pointers.as_ptr().cast(), 2, <[_]>::len) };
    assert_eq!(count, Some(2));
    let mut bytes = [0_u8; 1 + 2 * size_of::<*const u8>()];
    let misaligned = bytes[1..].as_mut_ptr().cast_const();
    // SAFETY: refused before any access (a misaligned pointer array).
    let refused = unsafe { with_string_pointers(misaligned, 2, |_| ()) };
    assert_eq!(refused, None);
}
