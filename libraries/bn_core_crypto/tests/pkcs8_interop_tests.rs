// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

// Encrypted PKCS#8 interoperability and the parameters BNCrypto writes.
// tests/vectors/openssl_pkcs8.txt holds keys OpenSSL encrypted with scrypt
// and with PBKDF2 for Ed25519, X25519 and P-256, the public key OpenSSL
// exported for each, and a key above the scrypt ceiling; its header records
// the commands. A loaded key must be the same key OpenSSL wrote: its id is
// the id of OpenSSL's public key.

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

use bn_core_crypto::codes::{PARSE_ERROR, WRONG_PASSWORD};
use bn_core_crypto::crypto_asymmetric::{KEY_ALG_ECDSA_P256, KEY_ALG_ED25519, KEY_ALG_X25519};
use bn_core_crypto::crypto_sign::{
    PEM_FORMAT_PKCS8, bn_export_private_pem, bn_load_private_pem, bn_load_public_pem,
};
use pkcs8::der::Decode;
use pkcs8::pkcs5::pbes2::{EncryptionScheme, Kdf};

const VECTORS: &str = include_str!("vectors/openssl_pkcs8.txt");
const PASSWORD: &str = "bn-interop-pass";

/// The PEM recorded under `name`.
fn record(name: &str) -> String {
    let mut lines = VECTORS.lines().skip_while(|line| *line != name);
    assert_eq!(lines.next(), Some(name), "no record {name}");
    let pem: Vec<&str> = lines.take_while(|line| *line != ".").collect();
    assert!(!pem.is_empty(), "empty record {name}");
    pem.join("\n") + "\n"
}

#[test]
fn openssl_encrypted_keys_load_as_the_key_openssl_wrote() {
    for (name, algorithm) in [
        ("ed25519", KEY_ALG_ED25519),
        ("x25519", KEY_ALG_X25519),
        ("p256", KEY_ALG_ECDSA_P256),
    ] {
        let public = bn_load_public_pem(&record(&format!("{name}-public"))).expect("public key");
        assert_eq!(public.algorithm, algorithm, "{name}");
        for kdf in ["scrypt", "pbkdf2"] {
            let pem = record(&format!("{name}-{kdf}"));
            let key = bn_load_private_pem(&pem, Some(PASSWORD))
                .unwrap_or_else(|err| panic!("{name}-{kdf}: {err:?}"));
            assert_eq!(key.algorithm, algorithm, "{name}-{kdf}");
            assert_eq!(key.key_id, public.key_id, "{name}-{kdf}");
            let wrong =
                bn_load_private_pem(&pem, Some("not-the-password")).expect_err("wrong password");
            assert_eq!(wrong.code(), WRONG_PASSWORD, "{name}-{kdf}");
        }
    }
}

/// p = 2 is above the scrypt ceiling: refused as malformed before any key
/// derivation, whatever the password.
#[test]
fn a_key_above_the_scrypt_ceiling_is_refused_before_derivation() {
    let pem = record("ed25519-scrypt-over-ceiling");
    for password in [PASSWORD, "not-the-password"] {
        assert_eq!(
            bn_load_private_pem(&pem, Some(password))
                .expect_err("above the ceiling")
                .code(),
            PARSE_ERROR
        );
    }
}

/// `ExportPem` writes PBES2 with scrypt N = 2^17, r = 8, p = 1 and a 16-byte
/// salt, then AES-256-CBC, with a fresh salt and IV each time.
#[test]
fn export_writes_scrypt_at_the_ceiling_with_a_fresh_salt_and_iv() {
    let mut salts_and_ivs = Vec::new();
    for algorithm in [KEY_ALG_ED25519, KEY_ALG_X25519, KEY_ALG_ECDSA_P256] {
        let seed = [1_u8; 32];
        let pem =
            bn_export_private_pem(&seed, algorithm, PEM_FORMAT_PKCS8, PASSWORD).expect("export");
        let (label, document) = pkcs8::Document::from_pem(&pem).expect("one PEM block");
        assert_eq!(label, "ENCRYPTED PRIVATE KEY");
        let info = pkcs8::EncryptedPrivateKeyInfoRef::from_der(document.as_bytes())
            .expect("EncryptedPrivateKeyInfo");
        let parameters = info.encryption_algorithm.pbes2().expect("PBES2");
        let Kdf::Scrypt(scrypt) = &parameters.kdf else {
            panic!("{algorithm}: not scrypt");
        };
        assert_eq!(scrypt.cost_parameter, 1 << 17, "{algorithm}");
        assert_eq!(scrypt.block_size, 8, "{algorithm}");
        assert_eq!(scrypt.parallelization, 1, "{algorithm}");
        assert_eq!(scrypt.salt.as_bytes().len(), 16, "{algorithm}");
        let EncryptionScheme::Aes256Cbc { iv } = parameters.encryption else {
            panic!("{algorithm}: not AES-256-CBC");
        };
        salts_and_ivs.push((scrypt.salt.as_bytes().to_vec(), iv));
        assert_eq!(
            bn_load_private_pem(&pem, Some(PASSWORD))
                .expect("round trip")
                .seed
                .as_slice(),
            seed.as_slice()
        );
    }
    for (index, entry) in salts_and_ivs.iter().enumerate() {
        assert!(
            salts_and_ivs
                .iter()
                .skip(index + 1)
                .all(|other| other.0 != entry.0 && other.1 != entry.1),
            "salt and IV are fresh"
        );
    }
}
