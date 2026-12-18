// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Ed25519 PKCS#8 (RFC 8410) written and read without ed25519-dalek's own
//! PKCS#8 support: the RFC's example key loads to its seed and public key,
//! an exported key loads back, and a version-2 key whose public key is not
//! the seed's own is refused.

#![allow(clippy::expect_used, clippy::panic, reason = "integration tests")]

use bn_core_crypto::crypto::{decode_hex, encode_hex};
use bn_core_crypto::crypto_asymmetric::KEY_ALG_ED25519;
use bn_core_crypto::crypto_sign::{
    PEM_FORMAT_PKCS8, bn_export_private_pem, bn_export_private_pem_unencrypted, bn_load_private_pem,
};

/// RFC 8410, section 10.3: the example Ed25519 private key (version 1).
const RFC_8410_PRIVATE: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEINTuctv5E1hK1bbY8fdp+K06/nwoy/HU++CXqI9EdVhC\n\
-----END PRIVATE KEY-----\n";
/// Its seed, the OCTET STRING the PEM above carries.
const RFC_8410_SEED: &str = "d4ee72dbf913584ad5b6d8f1f769f8ad3afe7c28cbf1d4fbe097a88f44755842";
/// RFC 8410, section 10.1: the public key of that seed.
const RFC_8410_PUBLIC: &str = "19bf44096984cdfe8541bac167dc3b96c85086aa30b6b6cb0c5c38ad703166e1";

#[test]
fn the_rfc_8410_example_key_loads_to_its_seed_and_public_key() {
    let entry = bn_load_private_pem(RFC_8410_PRIVATE, None).expect("load the RFC key");
    assert_eq!(entry.algorithm, KEY_ALG_ED25519);
    assert_eq!(encode_hex(&entry.seed), RFC_8410_SEED);
    assert_eq!(encode_hex(&entry.raw_public), RFC_8410_PUBLIC);
}

#[test]
fn an_exported_key_loads_back_plain_and_encrypted() {
    let seed = decode_hex(RFC_8410_SEED).expect("hex seed");
    let plain = bn_export_private_pem_unencrypted(&seed, KEY_ALG_ED25519, PEM_FORMAT_PKCS8)
        .expect("export plain");
    let loaded = bn_load_private_pem(&plain, None).expect("load plain");
    assert_eq!(encode_hex(&loaded.seed), RFC_8410_SEED);
    let sealed = bn_export_private_pem(&seed, KEY_ALG_ED25519, PEM_FORMAT_PKCS8, "pw")
        .expect("export encrypted");
    let loaded = bn_load_private_pem(&sealed, Some("pw")).expect("load encrypted");
    assert_eq!(encode_hex(&loaded.seed), RFC_8410_SEED);
    assert!(bn_load_private_pem(&sealed, Some("other")).is_err());
}

#[test]
fn a_version_2_key_with_another_public_key_is_refused() {
    let seed = decode_hex(RFC_8410_SEED).expect("hex seed");
    let plain = bn_export_private_pem_unencrypted(&seed, KEY_ALG_ED25519, PEM_FORMAT_PKCS8)
        .expect("export plain");
    let body: String = plain
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    let mut der = base64_decode(&body);
    // The public key is the last 32 bytes of the version-2 encoding.
    let last = der.len() - 1;
    der[last] ^= 1;
    let tampered = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        base64_encode(&der)
    );
    assert!(bn_load_private_pem(&tampered, None).is_err());
}

fn base64_decode(text: &str) -> Vec<u8> {
    bn_core_crypto::crypto_encoding::bn_base64_decode(text).expect("valid base64")
}

fn base64_encode(bytes: &[u8]) -> String {
    bn_core_crypto::crypto_encoding::bn_base64_encode(bytes)
}
