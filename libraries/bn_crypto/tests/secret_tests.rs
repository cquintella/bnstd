// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(unsafe_code, clippy::similar_names)]
#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

mod common;

use bn_crypto::crypto::constant_time_equals;
use bn_crypto::crypto_abi::{
    bn_rt_crypto_bytes_constant_time_equals, bn_rt_crypto_bytes_from_text,
    bn_rt_crypto_bytes_length, bn_rt_crypto_bytes_to_hex, bn_rt_crypto_secret_constant_time_equals,
    bn_rt_crypto_secret_from_text, bn_rt_crypto_secret_length, bn_rt_crypto_secret_to_bytes,
    bn_rt_crypto_secret_zeroize,
};
use bn_crypto::string::{bn_rt_str_release, c_string_from_bytes};
use std::ffi::c_char;

struct BnString(*mut c_char);

impl BnString {
    fn new(bytes: &[u8]) -> Self {
        let pointer = c_string_from_bytes(bytes);
        assert!(!pointer.is_null(), "allocate STRING");
        Self(pointer)
    }

    fn as_ptr(&self) -> *const c_char {
        self.0
    }
}

impl Drop for BnString {
    fn drop(&mut self) {
        bn_rt_str_release(self.0);
    }
}

#[test]
fn test_constant_time_equals_unit() {
    assert!(constant_time_equals(b"secret123", b"secret123"));
    assert!(!constant_time_equals(b"secret123", b"secret124"));
    assert!(!constant_time_equals(b"secret123", b"secret12"));
    assert!(!constant_time_equals(b"", b"a"));
    assert!(constant_time_equals(b"", b""));
}

#[test]
fn test_bytes_constant_time_equals_abi() {
    let t1 = BnString::new(b"symmetric-key-material-32-bytes!");
    let t2 = BnString::new(b"symmetric-key-material-32-bytes!");
    let t3 = BnString::new(b"symmetric-key-material-32-bytes?");

    let h1 = bn_rt_crypto_bytes_from_text(common::ctx(), t1.as_ptr());
    let h2 = bn_rt_crypto_bytes_from_text(common::ctx(), t2.as_ptr());
    let h3 = bn_rt_crypto_bytes_from_text(common::ctx(), t3.as_ptr());

    assert_eq!(
        bn_rt_crypto_bytes_constant_time_equals(common::ctx(), h1, h2),
        1
    );
    assert_eq!(
        bn_rt_crypto_bytes_constant_time_equals(common::ctx(), h1, h3),
        0
    );
    assert_eq!(
        bn_rt_crypto_bytes_constant_time_equals(common::ctx(), h1, 999_999),
        0
    );

    common::release_handle(h1);
    common::release_handle(h2);
    common::release_handle(h3);
}

#[test]
fn test_secret_lifecycle_and_operations_abi() {
    let t1 = BnString::new(b"my-api-token-value");
    let t2 = BnString::new(b"my-api-token-value");
    let t3 = BnString::new(b"other-token-value");

    let s1 = bn_rt_crypto_secret_from_text(common::ctx(), t1.as_ptr());
    let s2 = bn_rt_crypto_secret_from_text(common::ctx(), t2.as_ptr());
    let s3 = bn_rt_crypto_secret_from_text(common::ctx(), t3.as_ptr());

    assert_ne!(s1, 0);
    assert_ne!(s2, 0);
    assert_ne!(s3, 0);

    assert_eq!(bn_rt_crypto_secret_length(common::ctx(), s1), 18);
    assert_eq!(
        bn_rt_crypto_secret_constant_time_equals(common::ctx(), s1, s2),
        1
    );
    assert_eq!(
        bn_rt_crypto_secret_constant_time_equals(common::ctx(), s1, s3),
        0
    );

    // Convert secret to Bytes
    let b1 = bn_rt_crypto_secret_to_bytes(common::ctx(), s1);
    assert_ne!(b1, 0);
    assert_eq!(bn_rt_crypto_bytes_length(common::ctx(), b1), 18);

    // Zeroize secret
    assert_eq!(bn_rt_crypto_secret_zeroize(common::ctx(), s1), 0);
    assert_eq!(
        bn_rt_crypto_secret_constant_time_equals(common::ctx(), s1, s2),
        0
    );

    let b1_zero = bn_rt_crypto_secret_to_bytes(common::ctx(), s1);
    let hex_ptr = bn_rt_crypto_bytes_to_hex(common::ctx(), b1_zero);
    assert!(!hex_ptr.is_null());
    // SAFETY: the runtime returned this NUL-terminated STRING, alive until it is released.
    let hex_str = unsafe { std::ffi::CStr::from_ptr(hex_ptr) }
        .to_str()
        .unwrap();
    assert_eq!(hex_str, "00".repeat(18));
    bn_rt_str_release(hex_ptr);

    common::release_handle(b1);
    common::release_handle(b1_zero);
    common::release_handle(s1);
    common::release_handle(s2);
    common::release_handle(s3);
}
