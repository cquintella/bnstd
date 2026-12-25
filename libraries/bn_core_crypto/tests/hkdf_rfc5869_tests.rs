// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! HKDF-SHA256 against the SHA-256 test cases of RFC 5869, Appendix A
//! (A.1, A.2 and A.3, copied from <https://www.rfc-editor.org/rfc/rfc5869.txt>,
//! SHA-256 of that text 7a40eb3835b35fc947eb12a2ed614db079d43b26e50dbc537c31fba16397089c).
//!
//! `Hkdf` accepts the lengths 16, 24, 32 and 64 only, and the RFC cases ask
//! for 42 and 82 bytes. RFC 5869 section 2.3 defines OKM as the first L octets
//! of T(1) | T(2) | ..., so every accepted length must give the matching prefix
//! of the RFC's OKM.

use bn_core_crypto::crypto::decode_hex;
use bn_core_crypto::crypto_password::bn_hkdf_sha256;

struct Case {
    name: &'static str,
    ikm: &'static str,
    salt: &'static str,
    info: &'static str,
    okm: &'static str,
}

const CASES: [Case; 3] = [
    Case {
        name: "A.1",
        ikm: "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b",
        salt: "000102030405060708090a0b0c",
        info: "f0f1f2f3f4f5f6f7f8f9",
        okm: concat!(
            "3cb25f25faacd57a90434f64d0362f2a",
            "2d2d0a90cf1a5a4c5db02d56ecc4c5bf",
            "34007208d5b887185865"
        ),
    },
    Case {
        name: "A.2",
        ikm: concat!(
            "000102030405060708090a0b0c0d0e0f",
            "101112131415161718191a1b1c1d1e1f",
            "202122232425262728292a2b2c2d2e2f",
            "303132333435363738393a3b3c3d3e3f",
            "404142434445464748494a4b4c4d4e4f"
        ),
        salt: concat!(
            "606162636465666768696a6b6c6d6e6f",
            "707172737475767778797a7b7c7d7e7f",
            "808182838485868788898a8b8c8d8e8f",
            "909192939495969798999a9b9c9d9e9f",
            "a0a1a2a3a4a5a6a7a8a9aaabacadaeaf"
        ),
        info: concat!(
            "b0b1b2b3b4b5b6b7b8b9babbbcbdbebf",
            "c0c1c2c3c4c5c6c7c8c9cacbcccdcecf",
            "d0d1d2d3d4d5d6d7d8d9dadbdcdddedf",
            "e0e1e2e3e4e5e6e7e8e9eaebecedeeef",
            "f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff"
        ),
        okm: concat!(
            "b11e398dc80327a1c8e7f78c596a4934",
            "4f012eda2d4efad8a050cc4c19afa97c",
            "59045a99cac7827271cb41c65e590e09",
            "da3275600c2f09b8367793a9aca3db71",
            "cc30c58179ec3e87c14c01d5c1f3434f",
            "1d87"
        ),
    },
    Case {
        name: "A.3",
        ikm: "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b",
        salt: "",
        info: "",
        okm: concat!(
            "8da4e775a563c18f715f802a063c5a31",
            "b8a11f5c5ee1879ec3454e5f3c738d2d",
            "9d201395faa4b61a96c8"
        ),
    },
];

fn bytes(hex: &str) -> Vec<u8> {
    let decoded = decode_hex(hex);
    assert!(decoded.is_some(), "test vector is not hex: {hex}");
    decoded.unwrap_or_default()
}

#[test]
fn hkdf_sha256_gives_the_rfc_5869_okm_prefix_for_every_accepted_length() {
    let mut checked = 0;
    for case in &CASES {
        let okm = bytes(case.okm);
        for length in [16, 24, 32, 64] {
            if length > okm.len() {
                continue;
            }
            let result = bn_hkdf_sha256(
                &bytes(case.ikm),
                &bytes(case.salt),
                &bytes(case.info),
                length,
            );
            assert!(result.is_ok(), "{} length {length}: {result:?}", case.name);
            let derived = result.unwrap_or_default();
            assert_eq!(derived, okm[..length], "{} length {length}", case.name);
            checked += 1;
        }
    }
    // A.1 and A.3 (42 bytes) cover 16, 24, 32; A.2 (82 bytes) covers all four.
    assert_eq!(checked, 10);
}
