// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Encrypt`, `Decrypt`, `EncryptText` and `DecryptText` across the provider
//! boundary, in the three execution modes: the sealed size is header +
//! plaintext + tag, a wrong key is an `Error`, and the text forms round-trip.

use bn_provider_test::Provider;

const CRYPTO: Provider = Provider::new("bn_crypto");

const ENVELOPE: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET key AS Crypto.SecretKey = Crypto.NewSecretKey()
    LET sealed AS Crypto.Bytes OR Error = Crypto.Encrypt(key, Crypto.FromText(\"Sensitive payload data\"))
    IF sealed IS Crypto.Bytes THEN
        PRINT sealed.Length()
        LET opened AS Crypto.Bytes OR Error = Crypto.Decrypt(key, sealed)
        IF opened IS Crypto.Bytes THEN
            PRINT opened.Length()
        END IF
        LET refused AS Crypto.Bytes OR Error = Crypto.Decrypt(Crypto.NewSecretKey(), sealed)
        PRINT refused IS Error
    END IF
    LET token AS STRING OR Error = Crypto.EncryptText(key, \"Sensitive payload data\")
    IF token IS STRING THEN
        LET recovered AS STRING OR Error = Crypto.DecryptText(key, token)
        IF recovered IS STRING THEN
            PRINT recovered
        END IF
    END IF
END FUNCTION
";

#[test]
fn envelopes_round_trip_through_the_provider_and_a_wrong_key_is_an_error() {
    CRYPTO.assert_three_way_parity(
        "crypto-envelope",
        ENVELOPE,
        "69\n22\nTRUE\nSensitive payload data\n",
    );
}
