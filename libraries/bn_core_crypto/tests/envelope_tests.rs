// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

// The BNC1 sealed envelope: layout, round trip and fail-closed opening
// (moved from the binding-1 bn_crypto envelope tests; Encrypt, Decrypt and
// the text forms across the C ABI are checked by bn_crypto/tests/envelope.rs
// in the three execution modes).

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

use bn_core_crypto::crypto_envelope::{bn_decrypt_envelope, bn_encrypt_envelope};

/// 4 magic + 1 version + 1 algorithm + 1 flags + 24 nonce.
const HEADER: usize = 31;
const TAG: usize = 16;

#[test]
fn an_envelope_round_trips_and_any_tampering_or_wrong_key_fails() {
    let key = [0x42_u8; 32];
    let plaintext = b"Hello, Basic Next authenticated encryption envelopes!";
    let sealed = bn_encrypt_envelope(&key, plaintext).expect("encrypt envelope");
    assert!(sealed.starts_with(b"BNC1"), "BNC1 magic");
    assert_eq!(sealed.len(), HEADER + plaintext.len() + TAG);
    assert_eq!(
        bn_decrypt_envelope(&key, &sealed).expect("decrypt envelope"),
        plaintext
    );
    let last = sealed.len() - 1;
    for (label, index) in [("header", 0), ("ciphertext", HEADER + 5), ("tag", last)] {
        let mut tampered = sealed.clone();
        tampered[index] ^= 0x01;
        assert!(bn_decrypt_envelope(&key, &tampered).is_err(), "{label}");
    }
    assert!(
        bn_decrypt_envelope(&[0x43_u8; 32], &sealed).is_err(),
        "wrong key"
    );
}
