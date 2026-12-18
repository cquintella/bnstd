// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Zeroize and the explicit-nonce AEAD members across the provider
//! boundary, in the three execution modes.

use bn_provider_test::Provider;

const CRYPTO: Provider = Provider::new("bn_crypto");

const ZEROIZE: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET b AS Crypto.Bytes = Crypto.FromText(\"super-secret-password-123\")
    PRINT b.Length()
    b.Zeroize()
    PRINT b.Length()
    PRINT b.ToHex()
END FUNCTION
";

/// `Zeroize` keeps the length and overwrites every byte with zero.
#[test]
fn zeroize_keeps_the_length_and_overwrites_every_byte() {
    CRYPTO.assert_three_way_parity(
        "crypto-zeroize",
        ZEROIZE,
        &format!("25\n25\n{}\n", "00".repeat(25)),
    );
}

const AFTER_RELEASE: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET b AS Crypto.Bytes = Crypto.FromText(\"super-secret-password-123\")
    PRINT b.Length()
    RELEASE b
    PRINT b.Length()
END FUNCTION
";

/// A released `Bytes` cannot be used again: the program stops.
#[test]
fn a_released_buffer_cannot_be_used() {
    CRYPTO.assert_three_way_stop("crypto-after-release", AFTER_RELEASE, "USE_AFTER_RELEASE");
}

const AEAD: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET key AS Crypto.Key OR Error = Crypto.GenerateKey(Crypto.ALG_AES_GCM_256)
    LET nonce AS Crypto.Bytes OR Error = Crypto.GenerateNonce(Crypto.ALG_AES_GCM_256)
    IF key IS Crypto.Key AND nonce IS Crypto.Bytes THEN
        LET aad AS Crypto.Bytes = Crypto.FromText(\"public-aad\")
        LET sealed AS Crypto.Bytes OR Error = Crypto.SealAesGcm(key, nonce, Crypto.FromText(\"confidential-message\"), aad)
        IF sealed IS Crypto.Bytes THEN
            LET opened AS Crypto.Bytes OR Error = Crypto.OpenAesGcm(key, nonce, sealed, aad)
            IF opened IS Crypto.Bytes THEN
                PRINT opened.ToHex()
            END IF
            LET tampered AS Crypto.Bytes OR Error = Crypto.OpenAesGcm(key, nonce, sealed, Crypto.FromText(\"other-aad\"))
            PRINT tampered IS Error
        END IF
        key.Zeroize()
        PRINT key.Length()
    END IF
END FUNCTION
";

/// Seal then open round-trips the plaintext; another AAD fails to
/// authenticate; a zeroized key reports length 0, as the binding-1 code did.
#[test]
fn an_explicit_nonce_seal_opens_with_its_aad_only() {
    CRYPTO.assert_three_way_parity(
        "crypto-aead",
        AEAD,
        "636f6e666964656e7469616c2d6d657373616765\nTRUE\n0\n",
    );
}
