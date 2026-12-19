// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A formatted (`{:?}`) value that holds secret bytes never shows them:
//! keys, private seeds, and the Argon2 secret input.

use bn_core_crypto::crypto::{Argon2Params, KeyEntry};
use bn_core_crypto::crypto_asymmetric::PrivateKeyEntry;
use bn_core_crypto::crypto_secret::SecretKeyEntry;
use zeroize::Zeroizing;

/// Bytes no formatter would print by chance: `Debug` of a byte slice writes
/// them as `[165, 165, …]`.
const SECRET: [u8; 32] = [0xA5; 32];

fn assert_redacted(formatted: &str) {
    assert!(
        !formatted.contains("165"),
        "secret bytes leaked through Debug: {formatted}"
    );
}

#[test]
fn secret_key_entry_debug_hides_the_material() {
    let entry = SecretKeyEntry {
        material: Zeroizing::new(SECRET.to_vec()),
        bits: 256,
        purpose: String::new(),
        alg: String::new(),
        zeroized: false,
    };
    assert_redacted(&format!("{entry:?}"));
}

#[test]
fn key_entry_debug_hides_the_material() {
    let entry = KeyEntry::new(4, Zeroizing::new(SECRET.to_vec()));
    assert_redacted(&format!("{entry:?}"));
}

#[test]
fn private_key_entry_debug_hides_the_seed() {
    let entry = PrivateKeyEntry {
        seed: Zeroizing::new(SECRET.to_vec()),
        spki: Vec::new(),
        raw_public: Vec::new(),
        algorithm: 30,
        key_id: String::new(),
        zeroized: false,
    };
    assert_redacted(&format!("{entry:?}"));
}

#[test]
fn argon2_params_debug_hides_the_secret_input() {
    let params = Argon2Params {
        secret: &SECRET,
        associated_data: &[],
        memory_kib: 19456,
        iterations: 2,
        parallelism: 1,
        tag_length: 32,
    };
    assert_redacted(&format!("{params:?}"));
}
