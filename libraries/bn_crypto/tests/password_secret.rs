// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Password hashing, HKDF, `Bytes.ConstantTimeEquals` and the `Secret`
//! lifecycle across the provider boundary, in the three execution modes.
//! (The binding-1 test also compared a `Bytes` with a forged handle; a BN
//! program cannot name one, and the SDK tests cover handle resolution.)

use bn_provider_test::Provider;

const CRYPTO: Provider = Provider::new("bn_crypto");

const PASSWORD_AND_HKDF: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET phc AS STRING = Crypto.HashPassword(\"test-c-abi-password\")
    PRINT Crypto.NeedsRehash(phc, [19456, 2, 1])
    PRINT Crypto.VerifyPassword(\"test-c-abi-password\", phc)
    PRINT Crypto.VerifyPassword(\"wrong-pw\", phc)
    LET derived AS Crypto.SecretKey OR Error = Crypto.Hkdf(Crypto.NewSecretKey(), Crypto.FromText(\"salt-bytes\"), Crypto.FromText(\"info-label\"), 32)
    IF derived IS Crypto.SecretKey THEN
        PRINT derived.Bits()
    END IF
    LET odd AS Crypto.SecretKey OR Error = Crypto.Hkdf(Crypto.NewSecretKey(), Crypto.FromText(\"salt-bytes\"), Crypto.FromText(\"info-label\"), 13)
    PRINT odd IS Error
END FUNCTION
";

#[test]
fn password_hashes_verify_and_hkdf_derives_a_key_of_the_asked_size() {
    CRYPTO.assert_three_way_parity(
        "crypto-password-hkdf",
        PASSWORD_AND_HKDF,
        "FALSE\nTRUE\nFALSE\n256\nTRUE\n",
    );
}

const SECRETS: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET b1 AS Crypto.Bytes = Crypto.FromText(\"symmetric-key-material-32-bytes!\")
    LET b2 AS Crypto.Bytes = Crypto.FromText(\"symmetric-key-material-32-bytes!\")
    LET b3 AS Crypto.Bytes = Crypto.FromText(\"symmetric-key-material-32-bytes?\")
    PRINT b1.ConstantTimeEquals(b2), b1.ConstantTimeEquals(b3)
    LET s1 AS Crypto.Secret = Crypto.SecretFromText(\"my-api-token-value\")
    LET s2 AS Crypto.Secret = Crypto.SecretFromText(\"my-api-token-value\")
    LET s3 AS Crypto.Secret = Crypto.SecretFromText(\"other-token-value\")
    PRINT s1.Length(), s1.ConstantTimeEquals(s2), s1.ConstantTimeEquals(s3)
    PRINT s1.ToBytes().Length()
    s1.Zeroize()
    PRINT s1.ConstantTimeEquals(s2)
    PRINT s1.ToBytes().ToHex()
END FUNCTION
";

#[test]
fn secrets_compare_in_constant_time_and_a_zeroized_secret_reads_zero_bytes() {
    CRYPTO.assert_three_way_parity(
        "crypto-secrets",
        SECRETS,
        "TRUE FALSE\n18 TRUE FALSE\n18\nFALSE\n000000000000000000000000000000000000\n",
    );
}
