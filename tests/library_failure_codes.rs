// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A text result above the 16 MiB of a `STRING` is the `Error` of the library
//! that made it, with the library's own code and a message that says the limit
//! (`bnsqlite.md`, `bncompress.md`, `bncrypto.md`), on `bni`, static `bnc` and
//! `bnc --dynamic-libraries`. A member without `OR Error` stops with
//! `ALLOCATION_TOO_LARGE`.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const SQLITE: Provider = Provider::new("bn_sqlite").with_companions(&["bn_data"]);
const COMPRESS: Provider = Provider::new("bn_compress");
const CRYPTO: Provider = Provider::new("bn_crypto");

/// Above the 16,777,216 bytes of a `STRING`.
const ENTRY_BYTES: usize = 17_000_000;

const SQLITE_PROGRAM: &str = r#"IMPORT BNSqlite AS Sqlite
IMPORT BNData AS Data

FUNCTION Show(label AS STRING, result AS Data.DataFrame OR Error) AS VOID
    IF result IS Error THEN
        PRINT label, result.Code = Sqlite.LIMIT_EXCEEDED, result.Operation, result.Message
        RETURN
    END IF
    PRINT label, result.RowCount()
END FUNCTION

FUNCTION Start() AS VOID
    LET db AS Sqlite.Connection OR Error = Sqlite.Open(":memory:")
    IF db IS Error THEN
        PRINT db.Message
        RETURN
    END IF
    Show("at the limit", db.Query("SELECT hex(zeroblob(8388608))"))
    Show("query", db.Query("SELECT 1, hex(zeroblob(9000000))"))
    LET statement AS Sqlite.Statement OR Error = db.Prepare("SELECT hex(zeroblob(9000000))")
    IF statement IS Error THEN
        PRINT statement.Message
        RETURN
    END IF
    Show("statement", statement.Query())
END FUNCTION
"#;

const COMPRESS_PROGRAM: &str = r#"IMPORT BNCompress AS Compress

FUNCTION Show(label AS STRING, result AS STRING OR Error) AS VOID
    IF result IS Error THEN
        PRINT label, result.Code = Compress.LIMIT_EXCEEDED, result.Operation, result.Message
        RETURN
    END IF
    PRINT label, "text"
END FUNCTION

FUNCTION Start() AS VOID
    LET made AS Compress.ZipArchive OR Error = Compress.ZipArchive.Create("long.zip")
    IF made IS Error THEN
        PRINT made.Message
        RETURN
    END IF
    LET added AS VOID OR Error = made.AddFile("long.txt", "long.txt")
    IF added IS Error THEN
        PRINT added.Message
        RETURN
    END IF
    LET closed AS VOID OR Error = made.Close()
    IF closed IS Error THEN
        PRINT closed.Message
        RETURN
    END IF
    LET archive AS Compress.ZipArchive OR Error = Compress.ZipArchive.Open("long.zip")
    IF archive IS Error THEN
        PRINT archive.Message
        RETURN
    END IF
    Show("extract", archive.ExtractText("long.txt"))
    LET data AS Compress.Bytes OR Error = archive.ExtractBytes("long.txt")
    IF data IS Error THEN
        PRINT data.Message
        RETURN
    END IF
    Show("bytes", data.ToText())
    LET deflated AS Compress.Bytes OR Error = Compress.Deflate(data)
    IF deflated IS Compress.Bytes THEN
        Show("inflate", Compress.InflateText(deflated))
    END IF
    LET gzipped AS Compress.Bytes OR Error = Compress.Gzip(data)
    IF gzipped IS Compress.Bytes THEN
        Show("gunzip", Compress.GunzipText(gzipped))
    END IF
    PRINT Compress.INTERNAL_ERROR
END FUNCTION
"#;

const CRYPTO_PROGRAM: &str = r#"IMPORT BNCrypto AS Crypto

FUNCTION Show(label AS STRING, result AS STRING OR Error) AS VOID
    IF result IS Error THEN
        PRINT label, result.Code = Crypto.INVALID_ARGUMENT, result.Operation, result.Message
        RETURN
    END IF
    PRINT label, "text"
END FUNCTION

FUNCTION Start() AS VOID
    LET half AS STRING = "a"
    FOR stage AS INTEGER = 1 TO 23
        half = half + half
    END FOR
    LET part AS Crypto.Bytes = Crypto.FromText(half)
    LET limit AS Crypto.Bytes = Crypto.Concat(part, part)
    Show("at the limit", limit.ToText())
    LET long AS Crypto.Bytes = Crypto.Concat(limit, Crypto.FromText("b"))
    Show("bytes", long.ToText())
    Show("function", Crypto.ToText(long))
    Show("encrypt", Crypto.EncryptText(Crypto.NewSecretKey(), half + half))
    PRINT Crypto.INTERNAL_ERROR
END FUNCTION
"#;

fn stop_program(library: &str, call: &str) -> String {
    format!(
        r#"IMPORT {library} AS Lib

FUNCTION Start() AS VOID
    LET half AS STRING = "a"
    FOR stage AS INTEGER = 1 TO 24
        half = half + half
    END FOR
    LET data AS Lib.Bytes = Lib.FromText(half)
    PRINT "before"
    LET text AS STRING = {call}
    PRINT "after"
END FUNCTION
"#
    )
}

#[test]
fn a_query_with_a_text_above_the_limit_is_an_error() {
    SQLITE.assert_three_way_parity(
        "sqlite-long-text",
        SQLITE_PROGRAM,
        "at the limit 1\n\
         query TRUE BNSqlite.Connection.Query The text result has 18000000 bytes; the limit is 16777216.\n\
         statement TRUE BNSqlite.Statement.Query The text result has 18000000 bytes; the limit is 16777216.\n",
    );
}

#[test]
fn a_decompressed_text_above_the_limit_is_an_error() {
    let dir = ScratchDir::new("compress-long-text");
    fs::write(dir.join("long.txt"), vec![b'a'; ENTRY_BYTES]).expect("write the entry");
    let source = dir.join("main.bn");
    fs::write(&source, COMPRESS_PROGRAM).expect("write the program");
    let outputs = COMPRESS.run_three_modes_in(&dir, "compress-long-text", &source);
    assert_outputs(
        "compress-long-text",
        outputs,
        "extract TRUE ZipArchive.ExtractText The text result has 17000000 bytes; the limit is 16777216.\n\
         bytes TRUE Bytes.ToText The text result has 17000000 bytes; the limit is 16777216.\n\
         inflate TRUE InflateText The text result has 17000000 bytes; the limit is 16777216.\n\
         gunzip TRUE GunzipText The text result has 17000000 bytes; the limit is 16777216.\n\
         8\n",
    );
}

#[test]
fn a_cryptographic_text_above_the_limit_is_an_error() {
    let dir = ScratchDir::new("crypto-long-text");
    let source = dir.join("main.bn");
    fs::write(&source, CRYPTO_PROGRAM).expect("write the program");
    // The size of the sealed text is the envelope's: the message is checked
    // up to the number.
    let (bni, fixed, dynamic) = CRYPTO.run_three_modes_in(&dir, "crypto-long-text", &source);
    let expected = "at the limit text\n\
         bytes TRUE BNCrypto.Bytes.ToText The text result has 16777217 bytes; the limit is 16777216.\n\
         function TRUE BNCrypto.ToText The text result has 16777217 bytes; the limit is 16777216.\n\
         encrypt TRUE BNCrypto.EncryptText The text result has ";
    for output in [&bni, &fixed, &dynamic] {
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{output:?}");
        assert!(stdout.starts_with(expected), "{stdout}");
        assert!(
            stdout.ends_with(" bytes; the limit is 16777216.\n10\n"),
            "{stdout}"
        );
        assert_eq!(output.stdout, bni.stdout);
    }
}

#[test]
fn a_member_without_an_error_stops_with_its_declared_diagnostic() {
    for (provider, library, call) in [
        (COMPRESS, "BNCompress", "data.ToHex()"),
        (CRYPTO, "BNCrypto", "data.ToHex()"),
        (CRYPTO, "BNCrypto", "Lib.ToBase64(data)"),
        (CRYPTO, "BNCrypto", "data.ToBase64Url()"),
        (CRYPTO, "BNCrypto", "Lib.ToPem(\"DATA\", data)"),
    ] {
        provider.assert_three_way_stop(
            "long-text-stop",
            &stop_program(library, call),
            "ALLOCATION_TOO_LARGE",
        );
    }
}
