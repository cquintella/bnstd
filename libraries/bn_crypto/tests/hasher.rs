// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `Hasher` handle across the provider boundary, in the three execution
//! modes: chunks fed through `Update` give the one-shot digest, `HashFile`
//! of a missing file is an `Error`, and a `Hasher` produces one result: a
//! later `Update` or `Finish` stops the program (`bncrypto.md`).

use bn_provider_test::Provider;

const CRYPTO: Provider = Provider::new("bn_crypto");

const STREAMING: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    FOR EACH alg AS INTEGER IN [Crypto.Alg.SHA256, Crypto.Alg.BLAKE3]
        LET hasher AS Crypto.Hasher OR Error = Crypto.Hasher.New(alg)
        LET whole AS Crypto.Bytes OR Error = Crypto.HashWith(Crypto.FromText(\"c abi hash streaming test\"), [alg, [FALSE, FALSE]])
        IF hasher IS Crypto.Hasher AND whole IS Crypto.Bytes THEN
            hasher.Update(Crypto.FromText(\"c abi hash \"))
            hasher.Update(Crypto.FromText(\"streaming test\"))
            LET digest AS Crypto.Bytes = hasher.Finish()
            PRINT digest.ToHex() = whole.ToHex(), LEN(digest.ToHex())
        END IF
    END FOR
    LET missing AS Crypto.Bytes OR Error = Crypto.HashFile(\"missing.bin\")
    PRINT missing IS Error
END FUNCTION
";

#[test]
fn update_chunks_give_the_one_shot_digest_and_a_missing_file_is_an_error() {
    CRYPTO.assert_three_way_parity("crypto-hasher", STREAMING, "TRUE 64\nTRUE 64\nTRUE\n");
}

fn after_finish(call: &str) -> String {
    format!(
        "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET hasher AS Crypto.Hasher OR Error = Crypto.Hasher.New(Crypto.Alg.SHA256)
    IF hasher IS Crypto.Hasher THEN
        LET digest AS Crypto.Bytes = hasher.Finish()
        PRINT LEN(digest.ToHex())
        {call}
    END IF
END FUNCTION
"
    )
}

#[test]
fn update_after_finish_stops_the_program() {
    CRYPTO.assert_three_way_stop(
        "crypto-hasher-update-after-finish",
        &after_finish("hasher.Update(Crypto.FromText(\"late\"))"),
        "LIBRARY_CONTRACT_BROKEN",
    );
}

#[test]
fn a_second_finish_stops_the_program() {
    CRYPTO.assert_three_way_stop(
        "crypto-hasher-second-finish",
        &after_finish("PRINT LEN(hasher.Finish().ToHex())"),
        "LIBRARY_CONTRACT_BROKEN",
    );
}
