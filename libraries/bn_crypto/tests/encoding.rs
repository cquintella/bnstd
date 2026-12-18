// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Encodings and checksums across the provider boundary, in the three
//! execution modes (the encoders themselves are tested in `bn_core_crypto`).
//! The checksums of "123456789" are the published check values: CRC-32
//! 0xCBF43926, CRC-32C 0xE3069283, Adler-32 0x091E01DE, and XXH64 (seed 0)
//! 0x8CB841DB40E6AE83, which an `INT64` carries as its two's-complement bits.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const CRYPTO: Provider = Provider::new("bn_crypto");

const ENCODING: &str = "IMPORT BNCrypto AS Crypto

FUNCTION Start() AS VOID
    LET data AS Crypto.Bytes = Crypto.FromText(\"Hello ABI Encoding!\")
    PRINT data.ToBase64()
    PRINT data.ToBase64Url()
    LET back AS Crypto.Bytes OR Error = Crypto.FromBase64(data.ToBase64())
    IF back IS Crypto.Bytes THEN
        PRINT back.Length()
    END IF
    LET backUrl AS Crypto.Bytes OR Error = Crypto.FromBase64Url(data.ToBase64Url())
    IF backUrl IS Crypto.Bytes THEN
        PRINT backUrl.Length()
    END IF
    LET bad AS Crypto.Bytes OR Error = Crypto.FromBase64(\"QR==\")
    PRINT bad IS Error
    LET text AS STRING OR Error = data.ToText()
    IF text IS STRING THEN
        PRINT text
    END IF
    LET raw AS Crypto.Bytes OR Error = Crypto.FromHex(\"fffe12\")
    IF raw IS Crypto.Bytes THEN
        LET notText AS STRING OR Error = raw.ToText()
        PRINT notText IS Error
    END IF
    PRINT Crypto.Concat(data, data).Length()
    LET pem AS STRING = Crypto.ToPem(\"TEST MESSAGE\", data)
    LET der AS Crypto.Bytes OR Error = Crypto.FromPem(pem)
    IF der IS Crypto.Bytes THEN
        PRINT der.Length()
    END IF
    LET check AS Crypto.Bytes = Crypto.FromText(\"123456789\")
    PRINT Crypto.Checksum.Crc32(check), Crypto.Checksum.Crc32c(check)
    PRINT Crypto.Checksum.Adler32(check), Crypto.Checksum.XxHash64(check)
    PRINT Crypto.Checksum.VerifyFileChecksum(\"check.txt\", \"crc32:cbf43926\")
    PRINT Crypto.Checksum.VerifyFileChecksum(\"check.txt\", \"sha256:15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\")
    PRINT Crypto.Checksum.VerifyFileChecksum(\"check.txt\", \"crc32:00000000\")
    PRINT Crypto.Checksum.VerifyFileChecksum(\"missing.txt\", \"crc32:cbf43926\")
END FUNCTION
";

#[test]
fn encodings_and_checksums_cross_the_provider_boundary() {
    let dir = ScratchDir::new("crypto-encoding");
    assert!(
        fs::write(dir.join("check.txt"), "123456789").is_ok(),
        "write check.txt"
    );
    let main = dir.join("main.bn");
    assert!(fs::write(&main, ENCODING).is_ok(), "write main.bn");
    assert_outputs(
        "crypto-encoding",
        CRYPTO.run_three_modes_in(&dir, "crypto-encoding", &main),
        "SGVsbG8gQUJJIEVuY29kaW5nIQ==\nSGVsbG8gQUJJIEVuY29kaW5nIQ\n19\n19\nTRUE\nHello ABI Encoding!\nTRUE\n38\n19\n3421780262 3808858755\n152961502 -8306817102742376829\nTRUE\nTRUE\nFALSE\nFALSE\n",
    );
}
