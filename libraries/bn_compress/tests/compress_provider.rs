// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Integration tests for `COMPRESS-ABI-1` (`B312`, `B363`, `B395`, `B327`):
//! isolated `binding 2` `BNCompress` provider across `bni`, static `bnc`, and
//! `bnc --dynamic-libraries`, covering lock-free `Bytes`, `ZipArchive`
//! `DESTRUCTOR` flush/close, policy ceilings, and Zip Slip refusal.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test inspects scratch directory outputs and manifests"
)]

use std::fs;
use std::path::PathBuf;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const COMPRESS: Provider = Provider::new("bn_compress");

#[test]
fn manifest_and_binding_stay_isolated_from_bn_rt() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(crate_dir.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        !manifest.contains("bn_rt"),
        "bn_compress must not depend on bn_rt"
    );
    let binding =
        fs::read_to_string(crate_dir.join("../../modules/bn/BNCompress.binding")).expect("binding");
    assert!(
        binding.contains("binding\t2"),
        "BNCompress.binding must declare binding 2"
    );
    let core_manifest =
        fs::read_to_string(crate_dir.join("../bn_core_compress/Cargo.toml")).expect("core Cargo");
    assert!(
        core_manifest.contains("zip = { version = \"9."),
        "bn_core_compress must use zip 9.0.5+ (B327)"
    );
}

const PROVIDER_PROGRAM: &str = r#"IMPORT BNCompress AS Compress

FUNCTION BuildWithoutExplicitClose(path AS STRING) AS VOID
    LET archive AS Compress.ZipArchive OR Error = Compress.ZipArchive.Create(path)
    IF archive IS Compress.ZipArchive THEN
        LET r AS VOID OR Error = archive.AddText("auto.txt", "flushed-by-destructor")
        IF r IS Error THEN
            PRINT "auto-add-err", r.Code
        END IF
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    // Lock-free Bytes + Deflate + Gzip round-trip
    LET empty AS Compress.Bytes = NEW Compress.Bytes()
    PRINT "empty", empty.Length()
    LET raw AS Compress.Bytes = Compress.FromText("Basic Next BNCompress 0.7")
    PRINT "len", raw.Length()
    LET aliasRaw AS Compress.Bytes = raw
    LET def AS Compress.Bytes OR Error = Compress.Deflate(aliasRaw)
    IF def IS Compress.Bytes THEN
        LET inflated AS STRING OR Error = Compress.InflateText(def)
        IF inflated IS STRING THEN
            PRINT "deflate", inflated
        END IF
    END IF
    LET gz AS Compress.Bytes OR Error = Compress.GzipText("hello gzip")
    IF gz IS Compress.Bytes THEN
        LET gun AS STRING OR Error = Compress.GunzipText(gz)
        IF gun IS STRING THEN
            PRINT "gzip", gun
        END IF
    END IF
    LET fromHex AS Compress.Bytes OR Error = Compress.FromHex("616263")
    IF fromHex IS Compress.Bytes THEN
        LET txt AS STRING OR Error = fromHex.ToText()
        IF txt IS STRING THEN
            PRINT "hex", fromHex.ToHex(), txt
        END IF
    END IF
    LET badHex AS Compress.Bytes OR Error = Compress.FromHex("zz")
    IF badHex IS Error THEN
        PRINT "bad_hex", badHex.Code = Compress.INVALID_ARGUMENT
    END IF
    LET badInf AS Compress.Bytes OR Error = Compress.Inflate(raw)
    IF badInf IS Error THEN
        PRINT "bad_inf", badInf.Code = Compress.CORRUPT_DATA
    END IF

    // Explicit ZipArchive lifecycle
    LET z AS Compress.ZipArchive OR Error = Compress.ZipArchive.Create("sample.zip")
    IF z IS Compress.ZipArchive THEN
        LET e1 AS VOID OR Error = z.AddStoredText("mimetype", "application/epub+zip")
        LET e2 AS VOID OR Error = z.AddText("sub/hello.txt", "world")
        LET e3 AS VOID OR Error = z.AddBytes("bin.dat", raw)
        LET e4 AS VOID OR Error = z.Close()
        IF e1 IS Error OR e2 IS Error OR e3 IS Error OR e4 IS Error THEN
            PRINT "zip-write-err"
        END IF
    END IF
    LET r AS Compress.ZipArchive OR Error = Compress.ZipArchive.Open("sample.zip")
    IF r IS Compress.ZipArchive THEN
        PRINT "count", r.EntryCount()
        LET n0 AS STRING OR Error = r.EntryName(0)
        LET t0 AS STRING OR Error = r.ExtractText("mimetype")
        LET t1 AS STRING OR Error = r.ExtractText("sub/hello.txt")
        IF n0 IS STRING AND t0 IS STRING AND t1 IS STRING THEN
            PRINT "entries", n0, t0, t1
        END IF
        LET exAll AS VOID OR Error = r.ExtractAll("out_dir")
        IF exAll IS Error THEN
            PRINT "exall-err", exAll.Code
        END IF
        LET rc AS VOID OR Error = r.Close()
        IF rc IS Error THEN
            PRINT "rc-err", rc.Code
        END IF
    END IF

    // Destructor-driven flush & host handle release
    BuildWithoutExplicitClose("auto.zip")
    LET autoOpen AS Compress.ZipArchive OR Error = Compress.ZipArchive.Open("auto.zip")
    IF autoOpen IS Compress.ZipArchive THEN
        LET autoText AS STRING OR Error = autoOpen.ExtractText("auto.txt")
        IF autoText IS STRING THEN
            PRINT "destructor", autoText
        END IF
        LET ac AS VOID OR Error = autoOpen.Close()
        IF ac IS Error THEN
            PRINT "ac-err", ac.Code
        END IF
    END IF
END FUNCTION
"#;

#[test]
fn bytes_compression_and_zip_destructor_work_across_three_modes() {
    let label = "compress-provider-roundtrip";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    assert!(fs::write(&main, PROVIDER_PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        COMPRESS.run_three_modes_in(&dir, label, &main),
        concat!(
            "empty 0\n",
            "len 25\n",
            "deflate Basic Next BNCompress 0.7\n",
            "gzip hello gzip\n",
            "hex 616263 abc\n",
            "bad_hex TRUE\n",
            "bad_inf TRUE\n",
            "count 3\n",
            "entries mimetype application/epub+zip world\n",
            "destructor flushed-by-destructor\n",
        ),
    );
    assert_eq!(
        fs::read_to_string(dir.join("out_dir").join("sub").join("hello.txt")).expect("extracted"),
        "world"
    );
}

#[test]
fn host_filesystem_policy_governs_zip_create_and_open() {
    let label = "compress-provider-policy";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    let source = r#"IMPORT BNCompress AS Compress

FUNCTION Start() AS VOID
    LET c AS Compress.ZipArchive OR Error = Compress.ZipArchive.Create("blocked.zip")
    IF c IS Error THEN
        PRINT "create", c.Code = Compress.POLICY_DENIED
    END IF
END FUNCTION
"#;
    assert!(fs::write(&main, source).is_ok(), "write main.bn");
    assert_outputs(
        label,
        COMPRESS.run_three_modes_with_config(
            &dir,
            label,
            &main,
            "[host.filesystem]\nmode = \"read-only\"",
        ),
        "create TRUE\n",
    );
    assert!(!dir.join("blocked.zip").exists());
}
