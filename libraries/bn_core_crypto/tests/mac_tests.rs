// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

// MAC algorithms, verification and the streaming MacStream (moved from the
// binding-1 bn_crypto MAC tests; MacStream across the C ABI is checked by
// bn_crypto/tests/mac_stream.rs in the three execution modes).

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

use bn_core_crypto::crypto_mac::{
    MAC_BLAKE3_KEYED, MAC_HMAC_SHA256, MAC_HMAC_SHA384, MAC_HMAC_SHA512, MacStream, bn_mac,
    bn_mac_verify,
};

#[test]
fn every_algorithm_tags_and_verifies_and_a_tampered_tag_fails() {
    let key = [0x42_u8; 32];
    let data = b"Hello Basic Next MAC!";
    for (alg, length) in [
        (MAC_HMAC_SHA256, 32),
        (MAC_HMAC_SHA384, 48),
        (MAC_HMAC_SHA512, 64),
        (MAC_BLAKE3_KEYED, 32),
    ] {
        let tag = bn_mac(&key, data, alg).expect("tag");
        assert_eq!(tag.len(), length, "alg {alg}");
        assert!(bn_mac_verify(&key, data, &tag, alg), "alg {alg}");
        let mut tampered = tag.clone();
        tampered[0] ^= 0x01;
        assert!(!bn_mac_verify(&key, data, &tampered, alg), "alg {alg}");
    }
}

#[test]
fn the_streaming_mac_matches_the_one_shot_tag_and_verifies_it() {
    let key = [0x5a_u8; 32];
    let expected = bn_mac(&key, b"Hello Basic Next MAC!", MAC_HMAC_SHA256).expect("one-shot tag");
    let mut stream = MacStream::new(&key, MAC_HMAC_SHA256).expect("stream");
    stream.update(b"Hello ");
    stream.update(b"Basic Next MAC!");
    assert_eq!(stream.finish(), expected);
    let mut verifying = MacStream::new(&key, MAC_HMAC_SHA256).expect("stream");
    verifying.update(b"Hello Basic Next MAC!");
    assert!(verifying.verify(&expected));
}
