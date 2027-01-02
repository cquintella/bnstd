// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The crypto vectors and failure cases keep their public results in the
//! three execution modes (`bni`, static `bnc`, `bnc --dynamic-libraries`).
//!
//! Vectors, from the sources the `bn_core_crypto` tests already use:
//! * SHA-256 and SHA-512: the FIPS 180-4 examples ("", "abc", the 448-bit
//!   message) as in the `crypto.rs` unit tests.
//! * Ed25519: RFC 8032 section 7.1, TEST 2.
//! * ECDSA P-256 with SHA-256: RFC 6979 appendix A.2.5. "test" has a low s and
//!   is printed as the RFC gives it; the RFC's "sample" signature has a high s
//!   and must not verify (low-S, BDFL decision, 2026-12-19).
//!
//! Failure codes, from the `bncrypto.md` error table: `LEGACY_DISABLED` (5)
//! for MD5, `UNSUPPORTED_ALGORITHM` (4) for BLAKE3 under `fipsOnly`, and
//! `AUTHENTICATION_FAILED` (2) for a tampered envelope.

use bn_provider_test::Provider;

const CRYPTO: Provider = Provider::new("bn_crypto");

const VECTORS: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    PRINT Crypto.SHA256(\"\")
    PRINT Crypto.SHA256(\"abc\")
    PRINT Crypto.SHA256(\"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq\")
    PRINT Crypto.SHA512(\"abc\")

    LET seed AS Crypto.Bytes OR Error = Crypto.FromHex(\"4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb\")
    LET message AS Crypto.Bytes OR Error = Crypto.FromHex(\"72\")
    IF seed IS Crypto.Bytes AND message IS Crypto.Bytes THEN
        LET key AS Crypto.Key OR Error = Crypto.ImportKey(seed, Crypto.Alg.ED25519)
        IF key IS Crypto.Key THEN
            LET publicKey AS Crypto.Bytes OR Error = Crypto.Ed25519PublicKey(key)
            LET signature AS Crypto.Bytes OR Error = Crypto.Ed25519Sign(key, message)
            IF publicKey IS Crypto.Bytes AND signature IS Crypto.Bytes THEN
                PRINT publicKey.ToHex()
                PRINT signature.ToHex()
                PRINT Crypto.Ed25519Verify(publicKey, message, signature)
                PRINT Crypto.Ed25519Verify(publicKey, Crypto.FromText(\"s\"), signature)
            END IF
        END IF
    END IF

    LET scalar AS Crypto.Bytes OR Error = Crypto.FromHex(\"c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721\")
    LET highS AS Crypto.Bytes OR Error = Crypto.FromHex(\"efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8\")
    IF scalar IS Crypto.Bytes AND highS IS Crypto.Bytes THEN
        LET ecKey AS Crypto.Key OR Error = Crypto.ImportKey(scalar, Crypto.Alg.ECDSA_P256)
        IF ecKey IS Crypto.Key THEN
            LET ecPublic AS Crypto.Bytes OR Error = Crypto.EcdsaP256PublicKey(ecKey)
            LET ecSignature AS Crypto.Bytes OR Error = Crypto.EcdsaP256Sign(ecKey, Crypto.FromText(\"test\"))
            IF ecPublic IS Crypto.Bytes AND ecSignature IS Crypto.Bytes THEN
                PRINT ecPublic.ToHex()
                PRINT ecSignature.ToHex()
                PRINT Crypto.EcdsaP256Verify(ecPublic, Crypto.FromText(\"test\"), ecSignature)
                PRINT Crypto.EcdsaP256Verify(ecPublic, Crypto.FromText(\"sample\"), highS)
            END IF
        END IF
    END IF
END FUNCTION
";

const VECTORS_OUTPUT: &str = concat!(
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n",
    "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n",
    "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1\n",
    "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a",
    "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f\n",
    "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c\n",
    "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da",
    "085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00\n",
    "TRUE\n",
    "FALSE\n",
    "0460fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
    "7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299\n",
    "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367",
    "019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083\n",
    "TRUE\n",
    "FALSE\n",
);

#[test]
fn known_answer_vectors_match_in_the_three_modes() {
    CRYPTO.assert_three_way_parity("crypto-parity-vectors", VECTORS, VECTORS_OUTPUT);
}

const FAILURES: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET data AS Crypto.Bytes = Crypto.FromText(\"abc\")
    LET md5 AS Crypto.Bytes OR Error = Crypto.HashWith(data, [Crypto.Alg.MD5, [TRUE, FALSE]])
    IF md5 IS Error THEN
        PRINT md5.Code
    END IF
    LET blake AS Crypto.Bytes OR Error = Crypto.HashWith(data, [Crypto.Alg.BLAKE3, [FALSE, TRUE]])
    IF blake IS Error THEN
        PRINT blake.Code
    END IF
    LET key AS Crypto.SecretKey = Crypto.NewSecretKey()
    LET sealed AS Crypto.Bytes OR Error = Crypto.Encrypt(key, data)
    IF sealed IS Crypto.Bytes THEN
        LET tampered AS Crypto.Bytes OR Error = Crypto.FromHex(sealed.ToHex() + \"00\")
        IF tampered IS Crypto.Bytes THEN
            LET opened AS Crypto.Bytes OR Error = Crypto.Decrypt(key, tampered)
            IF opened IS Error THEN
                PRINT opened.Code
            END IF
        END IF
    END IF
    LET notHex AS Crypto.Bytes OR Error = Crypto.FromHex(\"zz\")
    PRINT notHex IS Error
END FUNCTION
";

#[test]
fn failure_cases_keep_their_codes_in_the_three_modes() {
    CRYPTO.assert_three_way_parity("crypto-parity-failures", FAILURES, "5\n4\n2\nTRUE\n");
}

/// One algorithm numbering (`bncrypto.md`, "Raw keys"): every `Key`
/// algorithm is an `Alg` code; an old raw code (4) is not an algorithm; a key
/// of one algorithm is refused by another algorithm's raw function.
const RAW_KEYS: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Report(label AS STRING, key AS Crypto.Key OR Error) AS VOID
    IF key IS Crypto.Key THEN
        PRINT label + \" \" + STR(key.Algorithm()) + \" \" + STR(key.Length())
    ELSE
        PRINT label + \" error \" + STR(key.Code)
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    Report(\"aes\", Crypto.GenerateKey(Crypto.Alg.AES_256_GCM))
    Report(\"chacha\", Crypto.GenerateKey(Crypto.Alg.CHACHA20_POLY1305))
    Report(\"hmac\", Crypto.GenerateKey(Crypto.Alg.HMAC_SHA256))
    Report(\"ed25519\", Crypto.GenerateKey(Crypto.Alg.ED25519))
    Report(\"p256\", Crypto.GenerateKey(Crypto.Alg.ECDSA_P256))
    Report(\"mlkem\", Crypto.GenerateKey(Crypto.Alg.ML_KEM_768))
    Report(\"mldsa\", Crypto.GenerateKey(Crypto.Alg.ML_DSA_65))
    Report(\"old\", Crypto.GenerateKey(4))
    Report(\"sha\", Crypto.GenerateKey(Crypto.Alg.SHA256))

    LET seed AS Crypto.Bytes OR Error = Crypto.FromHex(\"4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb\")
    IF seed IS Crypto.Bytes THEN
        LET key AS Crypto.Key OR Error = Crypto.ImportKey(seed, Crypto.Alg.ED25519)
        Report(\"import\", key)
        Report(\"import-old\", Crypto.ImportKey(seed, 4))
        Report(\"import-short\", Crypto.ImportKey(Crypto.FromText(\"x\"), Crypto.Alg.ED25519))
        IF key IS Crypto.Key THEN
            LET nonce AS Crypto.Bytes OR Error = Crypto.GenerateNonce(Crypto.Alg.AES_256_GCM)
            IF nonce IS Crypto.Bytes THEN
                PRINT \"nonce \" + STR(nonce.Length())
                LET sealed AS Crypto.Bytes OR Error = Crypto.SealAesGcm(key, nonce, Crypto.FromText(\"m\"), Crypto.FromText(\"\"))
                IF sealed IS Error THEN
                    PRINT \"seal-with-ed25519 \" + STR(sealed.Code)
                END IF
            END IF
            LET pk AS Crypto.Bytes OR Error = Crypto.EcdsaP256PublicKey(key)
            IF pk IS Error THEN
                PRINT \"p256-with-ed25519 \" + STR(pk.Code)
            END IF
            PRINT Crypto.VerifyHmacSha256(key, Crypto.FromText(\"m\"), Crypto.FromText(\"t\"))
        END IF
    END IF
    LET badNonce AS Crypto.Bytes OR Error = Crypto.GenerateNonce(Crypto.Alg.ED25519)
    IF badNonce IS Error THEN
        PRINT \"nonce-ed25519 \" + STR(badNonce.Code)
    END IF
END FUNCTION
";

const RAW_KEYS_OUTPUT: &str = "aes 20 32
chacha 21 32
hmac 11 32
ed25519 30 32
p256 32 32
mlkem 40 64
mldsa 41 32
old error 4
sha error 4
import 30 32
import-old error 4
import-short error 1
nonce 12
seal-with-ed25519 7
p256-with-ed25519 7
FALSE
nonce-ed25519 4
";

#[test]
fn raw_keys_use_one_algorithm_numbering_in_the_three_modes() {
    CRYPTO.assert_three_way_parity("crypto-parity-raw-keys", RAW_KEYS, RAW_KEYS_OUTPUT);
}
