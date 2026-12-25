// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Argon2 memory ceiling of 1 GiB (BDFL decision, 2026-12-19) and the
//! Argon2id-only rule of `VerifyPassword` (`bncrypto.md`).
//!
//! A cost above the ceiling is refused before any memory is taken: by the
//! raw `Argon2id`, by `HashPasswordWith`, and by `VerifyPassword`, whose cost
//! comes from a PHC string a program may have read from untrusted storage.

use argon2::password_hash::PasswordHasher;
use argon2::{Algorithm, Argon2, Params, Version};
use bn_core_crypto::crypto::{ARGON2_MAX_MEMORY_KIB, Argon2Params, argon2id};
use bn_core_crypto::crypto_error::CryptoFailure;
use bn_core_crypto::crypto_password::{PasswordCost, bn_hash_password_with, bn_verify_password};

#[test]
fn the_ceiling_is_one_gibibyte() {
    assert_eq!(u64::from(ARGON2_MAX_MEMORY_KIB) * 1024, 1 << 30);
}

#[test]
fn raw_argon2id_refuses_memory_above_the_ceiling() {
    let refused = argon2id(
        b"password",
        &[2; 16],
        Argon2Params {
            secret: &[],
            associated_data: &[],
            memory_kib: ARGON2_MAX_MEMORY_KIB + 1,
            iterations: 1,
            parallelism: 1,
            tag_length: 32,
        },
    );
    assert_eq!(refused, None);
}

#[test]
fn hash_password_with_refuses_memory_above_the_ceiling() {
    let over = PasswordCost {
        memory_kib: ARGON2_MAX_MEMORY_KIB + 1,
        iterations: 2,
        parallelism: 1,
    };
    assert!(matches!(
        bn_hash_password_with("password", over),
        Err(CryptoFailure::PasswordCost { .. })
    ));
}

/// A PHC string of `password` made by the argon2 crate with `algorithm` and
/// `version` at a small cost: a correct hash, so only the rule refuses it.
fn phc(algorithm: Algorithm, version: Version, password: &str) -> String {
    let params = Params::new(19456, 2, 1, Some(32));
    assert!(params.is_ok(), "params");
    let hasher = Argon2::new(algorithm, version, params.unwrap_or_default());
    let hash = hasher.hash_password_with_salt(password.as_bytes(), &[7; 16]);
    assert!(hash.is_ok(), "hash");
    hash.map(|hash| hash.to_string()).unwrap_or_default()
}

#[test]
fn verify_password_accepts_argon2id_version_19_only() {
    let good = phc(Algorithm::Argon2id, Version::V0x13, "password");
    assert!(bn_verify_password("password", &good));
    for (algorithm, version) in [
        (Algorithm::Argon2i, Version::V0x13),
        (Algorithm::Argon2d, Version::V0x13),
        (Algorithm::Argon2id, Version::V0x10),
    ] {
        let other = phc(algorithm, version, "password");
        assert!(
            !bn_verify_password("password", &other),
            "{algorithm:?} {version:?} must not verify"
        );
    }
}

#[test]
fn verify_password_refuses_a_recorded_memory_above_the_ceiling_without_computing() {
    let good = phc(Algorithm::Argon2id, Version::V0x13, "password");
    let hostile = good.replace(
        "m=19456,t=2,p=1",
        &format!("m={},t=2,p=1", ARGON2_MAX_MEMORY_KIB + 1),
    );
    assert_ne!(hostile, good, "the cost field was rewritten");
    let started = std::time::Instant::now();
    assert!(!bn_verify_password("password", &hostile));
    // Computing at more than 1 GiB takes seconds; a refusal takes none.
    assert!(started.elapsed() < std::time::Duration::from_millis(500));
}
