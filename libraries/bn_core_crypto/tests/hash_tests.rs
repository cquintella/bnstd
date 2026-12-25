// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

// Hash algorithms, the streaming Hasher and file hashing (moved from the
// binding-1 bn_crypto hash tests; the Hasher crossing the C ABI is checked by
// bn_crypto/tests/hasher.rs in the three execution modes).

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

use std::fs;

use bn_core_crypto::codes::{LEGACY_DISABLED, UNSUPPORTED_ALGORITHM};
use bn_core_crypto::crypto_hash::{
    HASH_BLAKE2B, HASH_BLAKE3, HASH_MD5, HASH_SHA1, HASH_SHA3_256, HASH_SHA3_512, HASH_SHA256,
    HASH_SHA384, HASH_SHA512, HASH_SHA512_256, Hasher, bn_hash, bn_hash_file,
};

#[test]
fn every_algorithm_returns_its_digest_length_and_legacy_ids_are_refused() {
    let input = b"Hello Basic Next Hash!";
    for (alg, length) in [
        (HASH_SHA256, 32),
        (HASH_SHA384, 48),
        (HASH_SHA512, 64),
        (HASH_SHA512_256, 32),
        (HASH_SHA3_256, 32),
        (HASH_SHA3_512, 64),
        (HASH_BLAKE2B, 64),
        (HASH_BLAKE3, 32),
    ] {
        assert_eq!(
            bn_hash(input, alg).expect("digest").len(),
            length,
            "alg {alg}"
        );
    }
    // MD5 and SHA-1 are reserved: refused whatever the policy.
    for legacy in [HASH_MD5, HASH_SHA1] {
        assert_eq!(
            bn_hash(input, legacy).expect_err("legacy hash").code(),
            LEGACY_DISABLED
        );
    }
    assert_eq!(
        bn_hash(input, 999).expect_err("unknown hash").code(),
        UNSUPPORTED_ALGORITHM
    );
}

#[test]
fn the_streaming_hasher_matches_the_one_shot_digest() {
    for alg in [HASH_SHA256, HASH_BLAKE3] {
        let expected = bn_hash(b"Hello Basic Next Hash!", alg).expect("one-shot digest");
        let mut hasher = Hasher::new(alg).expect("hasher");
        hasher.update(b"Hello ");
        hasher.update(b"Basic Next Hash!");
        assert_eq!(hasher.finish(), expected, "alg {alg}");
    }
}

#[test]
fn a_file_larger_than_one_read_segment_hashes_as_its_bytes() {
    let payload = vec![0x37_u8; 150_000]; // crosses 64 KiB read segments
    let dir = std::env::temp_dir().join(format!("bn-core-hash-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("payload.dat");
    fs::write(&path, &payload).expect("write file");
    let mut file = fs::File::open(&path).expect("open file");
    let hashed = bn_hash_file(&mut file, HASH_SHA256).expect("hash file");
    assert_eq!(
        hashed,
        bn_hash(&payload, HASH_SHA256).expect("hash payload")
    );
    drop(file);
    fs::remove_dir_all(&dir).expect("remove temp dir");
}
