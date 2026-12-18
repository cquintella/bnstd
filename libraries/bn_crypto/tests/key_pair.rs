// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Key pairs across the provider boundary, in the three execution modes:
//! both halves of an Ed25519, X25519 and P-256 pair carry one 64-hex id and
//! their algorithm; the public half stays derivable after `Zeroize` (it holds
//! no secret); an unknown algorithm is an `Error`; fingerprints are
//! `SHA256:` or `SHA512:` and unpadded Base64 (50 and 93 characters), a
//! legacy hash is refused; `SignFile` of a missing file is an `Error` and
//! `VerifyFile` of one is `FALSE`. The algorithms themselves are tested in
//! `bn_core_crypto`.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const CRYPTO: Provider = Provider::new("bn_crypto");

const KEY_PAIRS: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    FOR EACH alg AS INT32 IN [Crypto.Alg.ED25519, Crypto.Alg.X25519, Crypto.Alg.ECDSA_P256]
        LET pair AS Crypto.KeyPair OR Error = Crypto.NewKeyPairFor(alg)
        IF pair IS Crypto.KeyPair THEN
            LET id AS STRING = pair.PublicKey.Id()
            PRINT LEN(id), id = pair.PrivateKey.Id(), pair.PublicKey.Algorithm(), pair.PrivateKey.Algorithm()
            PRINT pair.PrivateKey.PublicKey().Id() = id
            pair.PrivateKey.Zeroize()
            PRINT pair.PrivateKey.Algorithm(), pair.PrivateKey.PublicKey().Id() = id
        END IF
    END FOR
    LET unknown AS Crypto.KeyPair OR Error = Crypto.NewKeyPairFor(999)
    PRINT unknown IS Error
    LET signer AS Crypto.KeyPair OR Error = Crypto.NewKeyPair()
    IF signer IS Crypto.KeyPair THEN
        LET fp256 AS STRING OR Error = signer.PublicKey.Fingerprint(Crypto.Alg.SHA256)
        IF fp256 IS STRING THEN
            PRINT LEN(fp256)
        END IF
        LET fp512 AS STRING OR Error = signer.PublicKey.Fingerprint(Crypto.Alg.SHA512)
        IF fp512 IS STRING THEN
            PRINT LEN(fp512)
        END IF
        LET legacy AS STRING OR Error = signer.PublicKey.Fingerprint(Crypto.Alg.MD5)
        PRINT legacy IS Error
        LET signature AS Crypto.Bytes OR Error = Crypto.SignFile(signer.PrivateKey, \"body.txt\")
        IF signature IS Crypto.Bytes THEN
            PRINT signature.Length(), Crypto.VerifyFile(signer.PublicKey, \"body.txt\", signature)
            PRINT Crypto.VerifyFile(signer.PublicKey, \"missing.txt\", signature)
        END IF
        LET missing AS Crypto.Bytes OR Error = Crypto.SignFile(signer.PrivateKey, \"missing.txt\")
        PRINT missing IS Error
    END IF
END FUNCTION
";

#[test]
fn key_pairs_fingerprints_and_file_signatures_cross_the_provider_boundary() {
    let dir = ScratchDir::new("crypto-key-pair");
    assert!(
        fs::write(dir.join("body.txt"), "file-body").is_ok(),
        "write body.txt"
    );
    let main = dir.join("main.bn");
    assert!(fs::write(&main, KEY_PAIRS).is_ok(), "write main.bn");
    assert_outputs(
        "crypto-key-pair",
        CRYPTO.run_three_modes_in(&dir, "crypto-key-pair", &main),
        "64 TRUE 30 30\nTRUE\n30 TRUE\n64 TRUE 31 31\nTRUE\n31 TRUE\n64 TRUE 32 32\nTRUE\n32 TRUE\nTRUE\n50\n93\nTRUE\n64 TRUE\nFALSE\nTRUE\n",
    );
}
