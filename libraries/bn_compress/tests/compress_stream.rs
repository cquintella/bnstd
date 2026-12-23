// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Integration tests for `COMPRESS-STREAM-1` (`B369`): `AddFile`, `ExtractFile`,
//! and `ExtractAll` stream multi-megabyte files through bounded scratch space
//! over host file handles across `bni`, static `bnc`, and
//! `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test writes and inspects scratch directory files"
)]

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const COMPRESS: Provider = Provider::new("bn_compress");

const STREAM_PROGRAM: &str = r#"IMPORT BNCompress AS Compress

FUNCTION Start() AS VOID
    LET z AS Compress.ZipArchive OR Error = Compress.ZipArchive.Create("stream.zip")
    IF z IS Compress.ZipArchive THEN
        LET miss AS VOID OR Error = z.AddFile("missing.bin", "does_not_exist.bin")
        IF miss IS Error THEN
            PRINT "missing", miss.Code = Compress.NOT_FOUND
        END IF
        LET added AS VOID OR Error = z.AddFile("payload/big.bin", "big_input.bin")
        IF added IS Error THEN
            PRINT "add-err", added.Code, added.Message
            RETURN
        END IF
        LET closed AS VOID OR Error = z.Close()
        IF closed IS Error THEN
            PRINT "close-err", closed.Code
            RETURN
        END IF
    END IF

    LET r AS Compress.ZipArchive OR Error = Compress.ZipArchive.Open("stream.zip")
    IF r IS Compress.ZipArchive THEN
        PRINT "count", r.EntryCount()
        LET exFile AS VOID OR Error = r.ExtractFile("payload/big.bin", "out_single.bin")
        LET exAll AS VOID OR Error = r.ExtractAll("out_tree")
        IF exFile IS Error OR exAll IS Error THEN
            PRINT "extract-err"
            RETURN
        END IF
        LET rc AS VOID OR Error = r.Close()
        IF rc IS Error THEN
            PRINT "rc-err", rc.Code
            RETURN
        END IF
    END IF
    PRINT "ok"
END FUNCTION
"#;

#[test]
fn add_file_and_extract_stream_large_files_in_three_modes() {
    let label = "compress-stream-large";
    let dir = ScratchDir::new(label);
    // 2 MiB payload (> 32x the 64 KiB streaming scratch buffer).
    let mut payload = Vec::with_capacity(2 * 1024 * 1024);
    for i in 0_u64..(2 * 1024 * 1024 / 8) {
        payload.extend_from_slice(&i.to_le_bytes());
    }
    assert!(
        fs::write(dir.join("big_input.bin"), &payload).is_ok(),
        "write big_input.bin"
    );
    let main = dir.join("main.bn");
    assert!(fs::write(&main, STREAM_PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        COMPRESS.run_three_modes_in(&dir, label, &main),
        "missing TRUE\ncount 1\nok\n",
    );
    assert_eq!(
        fs::read(dir.join("out_single.bin")).expect("read out_single.bin"),
        payload
    );
    assert_eq!(
        fs::read(dir.join("out_tree").join("payload").join("big.bin")).expect("read extracted"),
        payload
    );
}
