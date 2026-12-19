// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! AES key wrap against every test vector of RFC 3394 section 4 (4.1 to
//! 4.6), both directions, and its refusals.
//!
//! Vectors copied from <https://www.rfc-editor.org/rfc/rfc3394.txt>
//! (SHA-256 of the file read on 2026-12-19:
//! faa400c69c22e5f4a911222dc19c17091931a4b8c0658adc7011163e63b253ff).

use bn_core_crypto::crypto::decode_hex;
use bn_core_crypto::crypto_error::CryptoFailure;
use bn_core_crypto::crypto_secret::{rfc3394_key_unwrap, rfc3394_key_wrap};

const KEK_128: &str = "000102030405060708090A0B0C0D0E0F";
const KEK_192: &str = "000102030405060708090A0B0C0D0E0F1011121314151617";
const KEK_256: &str = "000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F";
const DATA_128: &str = "00112233445566778899AABBCCDDEEFF";
const DATA_192: &str = "00112233445566778899AABBCCDDEEFF0001020304050607";
const DATA_256: &str = "00112233445566778899AABBCCDDEEFF000102030405060708090A0B0C0D0E0F";

/// (section, KEK, key data, ciphertext).
const VECTORS: [(&str, &str, &str, &str); 6] = [
    (
        "4.1",
        KEK_128,
        DATA_128,
        "1FA68B0A8112B447AEF34BD8FB5A7B829D3E862371D2CFE5",
    ),
    (
        "4.2",
        KEK_192,
        DATA_128,
        "96778B25AE6CA435F92B5B97C050AED2468AB8A17AD84E5D",
    ),
    (
        "4.3",
        KEK_256,
        DATA_128,
        "64E8C3F9CE0F5BA263E9777905818A2A93C8191E7D6E8AE7",
    ),
    (
        "4.4",
        KEK_192,
        DATA_192,
        "031D33264E15D33268F24EC260743EDCE1C6C7DDEE725A936BA814915C6762D2",
    ),
    (
        "4.5",
        KEK_256,
        DATA_192,
        "A8F9BC1612C68B3FF6E6F4FBE30E71E4769C8B80A32CB8958CD5D17D6B254DA1",
    ),
    (
        "4.6",
        KEK_256,
        DATA_256,
        "28C9F404C4B810F4CBCCB35CFB87F8263F5786E2D80ED326CBC7F0E71A99F43BFB988B9B7A02DD21",
    ),
];

fn hex(text: &str) -> Vec<u8> {
    let bytes = decode_hex(text);
    assert!(bytes.is_some(), "hex: {text}");
    bytes.unwrap_or_default()
}

#[test]
fn wrap_and_unwrap_match_every_rfc_3394_vector() {
    for (section, kek, data, ciphertext) in VECTORS {
        let (kek, data, ciphertext) = (hex(kek), hex(data), hex(ciphertext));
        assert_eq!(
            rfc3394_key_wrap(&kek, &data),
            Ok(ciphertext.clone()),
            "wrap {section}"
        );
        let unwrapped = rfc3394_key_unwrap(&kek, &ciphertext);
        assert_eq!(
            unwrapped.map(|key| key.to_vec()),
            Ok(data),
            "unwrap {section}"
        );
    }
}

#[test]
fn an_altered_wrapping_or_another_kek_fails_the_integrity_check() {
    let (_, kek, _, ciphertext) = VECTORS[0];
    let (kek, ciphertext) = (hex(kek), hex(ciphertext));
    for index in [0, 8, ciphertext.len() - 1] {
        let mut altered = ciphertext.clone();
        altered[index] ^= 1;
        assert!(matches!(
            rfc3394_key_unwrap(&kek, &altered),
            Err(CryptoFailure::KeyUnwrapAuth)
        ));
    }
    let other = hex(KEK_192);
    assert!(matches!(
        rfc3394_key_unwrap(&other, &ciphertext),
        Err(CryptoFailure::KeyUnwrapAuth)
    ));
}

#[test]
fn lengths_outside_the_rules_are_refused() {
    let kek = hex(KEK_128);
    assert!(matches!(
        rfc3394_key_wrap(&kek[..15], &hex(DATA_128)),
        Err(CryptoFailure::KeyLength { .. })
    ));
    // Key data: at least 16 bytes, a multiple of 8.
    for length in [0, 8, 17, 23] {
        assert!(matches!(
            rfc3394_key_wrap(&kek, &vec![0; length]),
            Err(CryptoFailure::KeyWrapLength)
        ));
    }
    // Wrapped data: at least 24 bytes, a multiple of 8.
    for length in [0, 16, 25, 31] {
        assert!(matches!(
            rfc3394_key_unwrap(&kek, &vec![0; length]),
            Err(CryptoFailure::KeyWrapLength)
        ));
    }
}
