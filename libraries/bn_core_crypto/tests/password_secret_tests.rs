// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

// Password hashing, HKDF and constant-time comparison (moved from the
// binding-1 bn_crypto password and secret tests; the members across the C
// ABI are checked by bn_crypto/tests/password_secret.rs in the three modes).

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

use bn_core_crypto::codes::INVALID_ARGUMENT;
use bn_core_crypto::crypto::constant_time_equals;
use bn_core_crypto::crypto_password::{bn_hash_password, bn_hkdf_sha256, bn_verify_password};

#[test]
fn a_password_hash_is_argon2id_at_the_owasp_floor_and_verifies_only_its_password() {
    let password = "correct-horse-battery-staple";
    let phc = bn_hash_password(password).expect("hash password");
    assert!(
        phc.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "phc format: {phc}"
    );
    assert!(bn_verify_password(password, &phc));
    assert!(!bn_verify_password("wrong-password", &phc));
}

#[test]
fn hkdf_is_deterministic_and_refuses_a_length_outside_the_key_sizes() {
    let ikm = [0x11_u8; 32];
    let salt = b"salt-for-hkdf";
    let info = b"application-info-context";
    let okm = bn_hkdf_sha256(&ikm, salt, info, 32).expect("hkdf 32 bytes");
    assert_eq!(okm.len(), 32);
    assert_eq!(
        okm,
        bn_hkdf_sha256(&ikm, salt, info, 32).expect("hkdf repeat")
    );
    let error = bn_hkdf_sha256(&ikm, salt, info, 13).expect_err("length 13");
    assert_eq!(error.code(), INVALID_ARGUMENT);
    assert_eq!(error.operation(), "BNCrypto.Hkdf");
    assert_eq!(
        error.message(),
        "derived key length must be 16, 24, 32, or 64 bytes"
    );
}

#[test]
fn constant_time_equals_compares_content_and_length() {
    assert!(constant_time_equals(b"secret123", b"secret123"));
    assert!(!constant_time_equals(b"secret123", b"secret124"));
    assert!(!constant_time_equals(b"secret123", b"secret12"));
    assert!(!constant_time_equals(b"", b"a"));
    assert!(constant_time_equals(b"", b""));
}
