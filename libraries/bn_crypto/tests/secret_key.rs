// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `SecretKey` across the provider boundary, in the three execution modes:
//! its lifecycle, raw export and import, key wrapping, and the RFC 3394
//! section 4.1 known answer.

use bn_provider_test::Provider;

const CRYPTO: Provider = Provider::new("bn_crypto");

const LIFECYCLE: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET k1 AS Crypto.SecretKey = Crypto.NewSecretKeyWith([256, \"AEAD\", \"AES256\"])
    PRINT k1.Bits(), k1.Length(), LEN(k1.Id()), k1.Purpose(), k1.Algorithm()
    LET raw AS Crypto.Bytes = k1.ExportSecret(\"RAW\")
    PRINT raw.Length()
    LET imported AS Crypto.SecretKey = Crypto.SecretKeyFromBytes(raw, \"AEAD\")
    PRINT imported.Id() = k1.Id()
    LET kek AS Crypto.SecretKey = Crypto.NewSecretKeyWith([256, \"AEAD\", \"AES256\"])
    LET wrapped AS Crypto.Bytes = Crypto.WrapKey(kek, k1)
    PRINT wrapped.Length()
    LET unwrapped AS Crypto.SecretKey = Crypto.UnwrapKeyWith(kek, wrapped, [256, \"AEAD\", \"AES256\"])
    PRINT unwrapped.Id() = k1.Id()
    k1.Zeroize()
    PRINT k1.Bits()
END FUNCTION
";

#[test]
fn a_secret_key_exports_imports_wraps_and_zeroizes() {
    CRYPTO.assert_three_way_parity(
        "crypto-secret-key",
        LIFECYCLE,
        "256 32 64 AEAD AES256\n32\nTRUE\n40\nTRUE\n0\n",
    );
}

const RFC3394: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET kekBytes AS Crypto.Bytes OR Error = Crypto.FromHex(\"000102030405060708090A0B0C0D0E0F\")
    LET keyBytes AS Crypto.Bytes OR Error = Crypto.FromHex(\"00112233445566778899AABBCCDDEEFF\")
    IF kekBytes IS Crypto.Bytes AND keyBytes IS Crypto.Bytes THEN
        LET kek AS Crypto.SecretKey = Crypto.SecretKeyFromBytes(kekBytes, \"AEAD\")
        LET key AS Crypto.SecretKey = Crypto.SecretKeyFromBytes(keyBytes, \"AEAD\")
        LET wrapped AS Crypto.Bytes = Crypto.WrapKey(kek, key)
        PRINT wrapped.ToHex()
        LET unwrapped AS Crypto.SecretKey = Crypto.UnwrapKeyWith(kek, wrapped, [128, \"AEAD\", \"AES128\"])
        PRINT unwrapped.Bits(), unwrapped.Id() = key.Id()
    END IF
END FUNCTION
";

/// RFC 3394, section 4.1: wrap 128 bits of key data with a 128-bit KEK.
#[test]
fn key_wrap_matches_the_rfc_3394_known_answer() {
    CRYPTO.assert_three_way_parity(
        "crypto-rfc3394",
        RFC3394,
        "1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5\n128 TRUE\n",
    );
}
