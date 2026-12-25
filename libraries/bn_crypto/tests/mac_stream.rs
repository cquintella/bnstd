// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The MAC members across the provider boundary, in the three execution
//! modes: a `MacStream` gives the one-shot tag, `Verify` and `VerifyMac`
//! accept it, `MacWith` with the default options is `Mac`, and a
//! `MacStream` produces one result: a later `Update`, `Finish` or `Verify`
//! stops the program (`bncrypto.md`).

use bn_provider_test::Provider;

const CRYPTO: Provider = Provider::new("bn_crypto");

const STREAMING: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET key AS Crypto.SecretKey = Crypto.NewSecretKey()
    LET data AS Crypto.Bytes = Crypto.FromText(\"C ABI MAC streaming test\")
    LET whole AS Crypto.Bytes OR Error = Crypto.Mac(key, data)
    LET stream AS Crypto.MacStream OR Error = Crypto.MacStream.New(key)
    IF whole IS Crypto.Bytes AND stream IS Crypto.MacStream THEN
        stream.Update(Crypto.FromText(\"C ABI MAC \"))
        stream.Update(Crypto.FromText(\"streaming test\"))
        LET tag AS Crypto.Bytes = stream.Finish()
        PRINT tag.Length(), tag.ToHex() = whole.ToHex()
        PRINT Crypto.VerifyMac(key, data, tag)
        PRINT Crypto.VerifyMac(key, Crypto.FromText(\"other\"), tag)
        LET verifying AS Crypto.MacStream OR Error = Crypto.MacStream.New(key)
        IF verifying IS Crypto.MacStream THEN
            verifying.Update(data)
            PRINT verifying.Verify(tag)
        END IF
        LET with AS Crypto.Bytes OR Error = Crypto.MacWith(key, data, [Crypto.Alg.HMAC_SHA256, [FALSE, FALSE]])
        IF with IS Crypto.Bytes THEN
            PRINT with.ToHex() = whole.ToHex()
        END IF
        LET streamWith AS Crypto.MacStream OR Error = Crypto.MacStream.NewWith(key, [Crypto.Alg.HMAC_SHA256, [FALSE, FALSE]])
        PRINT streamWith IS Crypto.MacStream
    END IF
END FUNCTION
";

#[test]
fn a_mac_stream_gives_the_one_shot_tag_and_the_verifiers_accept_it() {
    CRYPTO.assert_three_way_parity(
        "crypto-mac-stream",
        STREAMING,
        "32 TRUE\nTRUE\nFALSE\nTRUE\nTRUE\nTRUE\n",
    );
}

fn after_finish(call: &str) -> String {
    format!(
        "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET stream AS Crypto.MacStream OR Error = Crypto.MacStream.New(Crypto.NewSecretKey())
    IF stream IS Crypto.MacStream THEN
        LET tag AS Crypto.Bytes = stream.Finish()
        PRINT tag.Length()
        {call}
    END IF
END FUNCTION
"
    )
}

#[test]
fn update_finish_or_verify_after_finish_stops_the_program() {
    for (label, call) in [
        (
            "crypto-mac-update-after-finish",
            "stream.Update(Crypto.FromText(\"late\"))",
        ),
        ("crypto-mac-second-finish", "PRINT stream.Finish().Length()"),
        ("crypto-mac-verify-after-finish", "PRINT stream.Verify(tag)"),
    ] {
        CRYPTO.assert_three_way_stop(label, &after_finish(call), "LIBRARY_CONTRACT_BROKEN");
    }
}
