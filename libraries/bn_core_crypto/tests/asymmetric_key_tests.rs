// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

// Basic Next asymmetric key tests
// Checks PublicKey, PrivateKey, KeyPair generation, KeyId (SPKI SHA-256),
// algorithm reporting, public key derivation from private key, and zeroization.

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

use bn_core_crypto::crypto::{ed25519_public_key, p256_public_key};
use bn_core_crypto::crypto_asymmetric::{
    KEY_ALG_ECDSA_P256, KEY_ALG_ED25519, KEY_ALG_X25519, generate_private_entry,
};
use bn_core_crypto::crypto_sign::{
    PEM_FORMAT_PKCS8, bn_export_private_pem, bn_export_private_pem_unencrypted,
    bn_export_public_pem, bn_load_private_pem, bn_load_public_pem, bn_sign, bn_sign_file,
    bn_verify, bn_verify_file,
};

/// Every key-pair algorithm makes a key whose id is the 64-hex SPKI id, the
/// same for its private and public halves (`Alg.ED25519` = 30, `X25519` = 31,
/// `ECDSA_P256` = 32). Handles, `Id()` and zeroize across the boundary are
/// checked by `bn_crypto/tests/key_pair.rs` in the three execution modes.
#[test]
fn key_pairs_of_every_algorithm_share_one_key_id() {
    for algorithm in [KEY_ALG_ED25519, KEY_ALG_X25519, KEY_ALG_ECDSA_P256] {
        let private = generate_private_entry(algorithm).expect("generate a key pair");
        let public = private.to_public_entry();
        assert_eq!(private.key_id.len(), 64, "{algorithm}");
        assert_eq!(public.key_id, private.key_id, "{algorithm}");
        assert_eq!(public.algorithm, algorithm);
        assert_eq!(private.algorithm, algorithm);
        assert!(!private.zeroized);
    }
    assert_eq!(
        generate_private_entry(999)
            .expect_err("unknown algorithm")
            .code(),
        bn_core_crypto::codes::UNSUPPORTED_ALGORITHM
    );
    // 1, 4 and 5, the raw-key codes before the one `Alg` numbering, name no
    // algorithm and are not key-pair selectors.
    for algorithm in [1, 4, 5] {
        let err = generate_private_entry(algorithm).expect_err("not a key-pair selector");
        assert_eq!(err.code(), bn_core_crypto::codes::UNSUPPORTED_ALGORITHM);
    }
}

const PASSWORD: &str = "s3cret-phrase";

fn assert_password_absent(err: &bn_core_crypto::crypto_error::CryptoFailure) {
    assert!(
        !err.message().contains(PASSWORD),
        "the error message never repeats the password"
    );
    assert!(
        !err.cause().contains(PASSWORD),
        "the error cause never repeats the password"
    );
    assert!(
        !err.message().contains("not-the-password"),
        "the error message never repeats the wrong password"
    );
    assert!(
        !err.cause().contains("not-the-password"),
        "the error cause never repeats the wrong password"
    );
}

#[test]
fn detached_signatures_follow_the_key_algorithm() {
    let seed = [9_u8; 32];
    let message = b"asymmetric";
    let ed_public = ed25519_public_key(&seed).expect("ed25519 public");
    let ed_sig = bn_sign(&seed, 30, message).expect("ed25519 sign");
    // 4, the raw Ed25519 code before the one `Alg` numbering, is no algorithm.
    assert_eq!(bn_sign(&seed, 4, message).unwrap_err().code(), 4);
    assert!(bn_verify(&ed_public, 30, message, &ed_sig));
    assert!(!bn_verify(&ed_public, 30, b"other", &ed_sig));
    assert_eq!(bn_sign(&seed, 31, message).unwrap_err().code(), 7);
    assert!(!bn_verify(&ed_public, 31, message, &ed_sig));

    let p256_seed = [1_u8; 32];
    let p256_public = p256_public_key(&p256_seed).expect("p256 public");
    let p256_sig = bn_sign(&p256_seed, 32, message).expect("p256 sign");
    assert_eq!(bn_sign(&p256_seed, 5, message).unwrap_err().code(), 4);
    assert!(bn_verify(&p256_public, 32, message, &p256_sig));
    assert!(!bn_verify(&p256_public, 32, message, &ed_sig));
}

#[test]
fn a_file_signature_verifies_only_the_signed_content() {
    let seed = [3_u8; 32];
    let public = ed25519_public_key(&seed).expect("public");
    let signature = bn_sign_file(&seed, 30, &mut b"file-body".as_slice()).expect("sign file");
    assert!(bn_verify_file(
        &public,
        30,
        &mut b"file-body".as_slice(),
        &signature
    ));
    assert!(!bn_verify_file(
        &public,
        30,
        &mut b"file-bodY".as_slice(),
        &signature
    ));
}

#[test]
fn pem_format_constant_matches_the_module() {
    let module = include_str!("../../../modules/bn/BNCrypto.bn");
    assert!(module.contains("PUBLIC STATIC PKCS8 AS INT32 = 1"));
    assert!(module.contains("alg AS INT32 = 30"));
    assert_eq!(PEM_FORMAT_PKCS8, 1);
}

#[test]
fn pkcs8_export_roundtrips_and_fails_closed() {
    for algorithm in [30, 31, 32] {
        let seed = match algorithm {
            32 => vec![1_u8; 32],
            _ => vec![9_u8; 32],
        };
        let encrypted = bn_export_private_pem(&seed, algorithm, PEM_FORMAT_PKCS8, PASSWORD)
            .unwrap_or_else(|err| panic!("export {algorithm}: {err:?}"));
        assert!(encrypted.contains("ENCRYPTED PRIVATE KEY"));
        assert!(!encrypted.contains(PASSWORD));
        let loaded = bn_load_private_pem(&encrypted, Some(PASSWORD)).expect("load");
        assert_eq!(loaded.algorithm, algorithm);
        assert_eq!(loaded.seed.as_slice(), seed.as_slice());

        let wrong = bn_load_private_pem(&encrypted, Some("not-the-password")).unwrap_err();
        assert_eq!(wrong.code(), 9);
        assert_password_absent(&wrong);
        let missing = bn_load_private_pem(&encrypted, None).unwrap_err();
        assert_eq!(missing.code(), 9);

        let plain =
            bn_export_private_pem_unencrypted(&seed, algorithm, PEM_FORMAT_PKCS8).expect("plain");
        assert!(plain.contains("BEGIN PRIVATE KEY"));
        assert!(!plain.contains("ENCRYPTED"));
        let opened = bn_load_private_pem(&plain, None).expect("plain load");
        assert_eq!(opened.seed.as_slice(), seed.as_slice());
        assert_eq!(bn_load_private_pem(&plain, Some("")).unwrap_err().code(), 6);
        assert_eq!(
            bn_load_private_pem(&plain, Some(PASSWORD))
                .unwrap_err()
                .code(),
            6
        );
        assert_eq!(bn_load_public_pem(&plain).unwrap_err().code(), 6);

        let ambiguous = format!("{encrypted}\n{plain}");
        assert_eq!(
            bn_load_private_pem(&ambiguous, Some(PASSWORD))
                .unwrap_err()
                .code(),
            6
        );

        let public_pem = bn_export_public_pem(&loaded.spki);
        let public = bn_load_public_pem(&public_pem).expect("public");
        assert_eq!(public.key_id, loaded.key_id);
        assert_eq!(public.algorithm, algorithm);
    }
    assert_eq!(
        bn_export_private_pem(&[9_u8; 32], 30, 2, PASSWORD)
            .unwrap_err()
            .code(),
        1
    );
    let empty =
        bn_export_private_pem(&[9_u8; 32], 30, PEM_FORMAT_PKCS8, "").expect("empty password");
    assert!(empty.contains("ENCRYPTED PRIVATE KEY"));
}

/// The Ed25519 identity point: a small-order public key under which a
/// signature with R = identity and S = 0 verifies any message unless the
/// check is strict.
fn ed25519_identity_point() -> [u8; 32] {
    let mut point = [0_u8; 32];
    point[0] = 1;
    point
}

#[test]
fn ed25519_verify_refuses_a_forgery_under_a_small_order_key() {
    let key = ed25519_identity_point();
    let mut forged = [0_u8; 64];
    forged[..32].copy_from_slice(&key);
    assert!(!bn_verify(&key, 30, b"one message", &forged));
    assert!(!bn_verify(&key, 30, b"another message", &forged));
}

#[test]
fn load_public_key_refuses_a_small_order_ed25519_key() {
    let mut spki = bn_core_crypto::crypto_asymmetric::ED25519_SPKI_HEADER.to_vec();
    spki.extend_from_slice(&ed25519_identity_point());
    let refused = bn_core_crypto::crypto_asymmetric::public_entry_from_spki(&spki);
    assert_eq!(
        refused.map(|_| ()).map_err(|failure| failure.code()),
        Err(bn_core_crypto::codes::PARSE_ERROR)
    );
}

/// A private key entry never prints its seed, even through `Debug`.
#[test]
fn private_key_entry_debug_redacts_the_seed() {
    let seed = vec![0xAB_u8; 32];
    let entry = bn_core_crypto::crypto_asymmetric::private_entry_from_seed(
        zeroize::Zeroizing::new(seed),
        30,
    )
    .expect("entry");
    let shown = format!("{entry:?}");
    assert!(!shown.contains("171"), "{shown}");
    assert!(!shown.to_lowercase().contains("abab"), "{shown}");
}

/// Ed25519 public key generated outside BN; the expected strings come from
/// `openssl pkey -pubin -outform DER | openssl dgst -<alg> -binary | base64`.
const OPENSSL_PUBLIC_PEM: &str = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEAk+xWWxvNZSixctwFqhD5ShMD7ODc71kn6ZHIVjh4eoY=\n-----END PUBLIC KEY-----\n";

#[test]
fn test_fingerprint_known_answers_and_refusals() {
    use bn_core_crypto::crypto_asymmetric::bn_spki_fingerprint;
    use bn_core_crypto::crypto_error::CryptoFailure;
    use bn_core_crypto::crypto_hash::{HASH_MD5, HASH_SHA1, HASH_SHA256, HASH_SHA512};

    let entry = bn_load_public_pem(OPENSSL_PUBLIC_PEM).expect("load the openssl public key");
    assert_eq!(
        bn_spki_fingerprint(&entry.spki, HASH_SHA256).expect("sha256"),
        "SHA256:4fyOdzq5wz64hRbUcAvXZ2kqm4hTC2K9fYNEvUXClMg"
    );
    assert_eq!(
        bn_spki_fingerprint(&entry.spki, HASH_SHA512).expect("sha512"),
        "SHA512:rB+QpjB88c7ZhmBLWuCIEHP5cLK9UiZWREQtLTHqSrwPDtf8GwNHuo1heF6VA6l1OPtIwCT4hWXiJJsq02RcAw"
    );
    for legacy in [HASH_MD5, HASH_SHA1] {
        assert!(matches!(
            bn_spki_fingerprint(&entry.spki, legacy),
            Err(CryptoFailure::LegacyDisabled { .. })
        ));
    }
    // 11 is HMAC_SHA256, 0 and a negative id name no algorithm at all.
    for unsupported in [11, 0, -1, i32::MIN, i32::MAX] {
        assert!(
            matches!(
                bn_spki_fingerprint(&entry.spki, unsupported),
                Err(CryptoFailure::UnsupportedAlgorithm { .. })
            ),
            "{unsupported}"
        );
    }
}

/// The Ed25519 group order L (RFC 8032, section 5.1), little-endian.
const ED25519_ORDER_LE: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
];

/// A valid signature with L added to its scalar S is the same equation but
/// a second encoding: a verifier that accepts it makes signatures malleable.
#[test]
fn ed25519_verify_refuses_a_signature_with_a_non_canonical_scalar() {
    let seed = [7_u8; 32];
    let public = ed25519_public_key(&seed).expect("32-byte seed");
    let signature = bn_core_crypto::crypto::ed25519_sign(&seed, b"message").expect("32-byte seed");
    assert!(bn_verify(&public, 30, b"message", &signature));
    let mut malleated = signature.clone();
    let mut carry = 0_u16;
    for (byte, order) in malleated[32..].iter_mut().zip(ED25519_ORDER_LE) {
        let sum = u16::from(*byte) + u16::from(order) + carry;
        *byte = (sum & 0xff) as u8;
        carry = sum >> 8;
    }
    assert_eq!(carry, 0, "S + L fits in 32 bytes");
    assert!(!bn_verify(&public, 30, b"message", &malleated));
}
