// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A program class that implements `C.Value` stops with `TYPE_MISMATCH` in
//! `bni`, static `bnc`, and dynamic `bnc` (`bnffi.md`, section 1.1; D-8),
//! while genuine `BNFfi` values held as `C.Value` keep working and
//! `ReadString` refuses a C string above the 16 MiB host bound with
//! `C.INVALID_ARGUMENT`.

#![allow(clippy::expect_used, reason = "shared test fixture must build")]

mod support;

fn diagnostic_summary(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.starts_with("error[TYPE_MISMATCH]:")
                || line.starts_with("= cause:")
                || line.starts_with("= help:")
        })
        .map(str::to_owned)
        .collect()
}

fn assert_stops_type_mismatch(label: &str, program: &str) {
    let (bni, fixed, dynamic) = support::run_program(label, program);
    let mut summaries = Vec::new();
    for (mode, output) in [
        ("bni", &bni),
        ("bnc static", &fixed),
        ("bnc dynamic", &dynamic),
    ] {
        assert!(
            !output.status.success(),
            "{label} should stop on {mode}; stdout={:?} stderr={:?}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("error[TYPE_MISMATCH]:"),
            "{label} on {mode} expected TYPE_MISMATCH, got:\n{stderr}"
        );
        assert!(
            !stderr.contains("LIBRARY_CONTRACT_BROKEN"),
            "{label} on {mode} must not report LIBRARY_CONTRACT_BROKEN:\n{stderr}"
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            !stdout.contains("CONTINUED") && !stdout.contains("C_SIDE_EFFECT_INVOKED"),
            "{label} on {mode} must stop before C runs:\n{stdout}"
        );
        summaries.push((mode, diagnostic_summary(&output.stderr)));
    }
    assert!(
        !summaries[0].1.is_empty(),
        "{label} missing diagnostic summary lines"
    );
    assert_eq!(
        summaries[0].1, summaries[1].1,
        "{label} bni vs bnc static diagnostic mismatch"
    );
    assert_eq!(
        summaries[0].1, summaries[2].1,
        "{label} bni vs bnc dynamic diagnostic mismatch"
    );
}

#[test]
fn args_add_with_program_class_stops_with_type_mismatch() {
    assert_stops_type_mismatch(
        "ffi-program-value-add-direct",
        r#"IMPORT BNFfi AS C

CLASS Mine IMPLEMENTS C.Value
    PUBLIC FUNCTION CONSTRUCTOR()
    END FUNCTION
END CLASS

FUNCTION Start() AS VOID
    LET args AS C.Args = NEW C.Args()
    args.Add(NEW Mine())
    PRINT "CONTINUED"
END FUNCTION
"#,
    );
}

#[test]
fn args_add_with_interface_typed_program_class_stops_with_type_mismatch() {
    assert_stops_type_mismatch(
        "ffi-program-value-add-interface",
        r#"IMPORT BNFfi AS C

CLASS Mine IMPLEMENTS C.Value
    PUBLIC FUNCTION CONSTRUCTOR()
    END FUNCTION
END CLASS

FUNCTION Start() AS VOID
    LET args AS C.Args = NEW C.Args()
    LET v AS C.Value = NEW Mine()
    args.Add(v)
    PRINT "CONTINUED"
END FUNCTION
"#,
    );
}

#[test]
fn call_result_with_program_class_stops_with_type_mismatch() {
    assert_stops_type_mismatch(
        "ffi-program-value-call-direct",
        r#"IMPORT BNFfi AS C

CLASS Mine IMPLEMENTS C.Value
    PUBLIC FUNCTION CONSTRUCTOR()
    END FUNCTION
END CLASS

FUNCTION Start() AS VOID
    LET args AS C.Args = NEW C.Args()
    LET r AS VOID OR Error = C.Call("@LIBRARY@", "test_side_effect_stdout", args, NEW Mine())
    IF r IS Error THEN
        PRINT "CONTINUED", r.Code
    ELSE
        PRINT "CONTINUED ok"
    END IF
END FUNCTION
"#,
    );
}

#[test]
fn call_result_with_interface_typed_program_class_stops_with_type_mismatch() {
    assert_stops_type_mismatch(
        "ffi-program-value-call-interface",
        r#"IMPORT BNFfi AS C

CLASS Mine IMPLEMENTS C.Value
    PUBLIC FUNCTION CONSTRUCTOR()
    END FUNCTION
END CLASS

FUNCTION Start() AS VOID
    LET args AS C.Args = NEW C.Args()
    LET out AS C.Value = NEW Mine()
    LET r AS VOID OR Error = C.Call("@LIBRARY@", "test_side_effect_stdout", args, out)
    IF r IS Error THEN
        PRINT "CONTINUED", r.Code
    ELSE
        PRINT "CONTINUED ok"
    END IF
END FUNCTION
"#,
    );
}

#[test]
fn subclass_of_program_value_class_stops_with_type_mismatch() {
    assert_stops_type_mismatch(
        "ffi-program-value-subclass",
        r#"IMPORT BNFfi AS C

CLASS Base IMPLEMENTS C.Value
    PUBLIC FUNCTION CONSTRUCTOR()
    END FUNCTION
END CLASS

CLASS Sub EXTENDS Base
    PUBLIC FUNCTION CONSTRUCTOR()
        SUPER()
    END FUNCTION
END CLASS

FUNCTION Start() AS VOID
    LET args AS C.Args = NEW C.Args()
    args.Add(NEW Sub())
    PRINT "CONTINUED"
END FUNCTION
"#,
    );
}

#[test]
fn genuine_ffi_values_through_interface_still_work() {
    support::assert_program(
        "ffi-program-value-genuine-interface",
        r#"IMPORT BNFfi AS C

FUNCTION Start() AS VOID
    LET args AS C.Args = NEW C.Args()
    LET a AS C.Value = NEW C.Int32(19)
    LET b AS C.Value = NEW C.Int32(23)
    args.Add(a)
    args.Add(b)
    LET out AS C.Int32 = NEW C.Int32(0)
    LET result AS C.Value = out
    LET callResult AS VOID OR Error = C.Call("@LIBRARY@", "test_int32", args, result)
    PRINT callResult IS Error, out.Value()
END FUNCTION
"#,
        "FALSE 42\n",
    );
}

#[test]
fn read_string_above_16_mib_returns_invalid_argument() {
    support::assert_program(
        "ffi-read-string-oversized",
        r#"IMPORT BNFfi AS C

FUNCTION Start() AS VOID
    LET allocArgs AS C.Args = NEW C.Args()
    LET ptrResult AS C.HandleResult = NEW C.HandleResult()
    LET allocStatus AS VOID OR Error = C.Call("@LIBRARY@", "test_alloc_oversized_string", allocArgs, ptrResult)
    IF allocStatus IS Error THEN
        PRINT "alloc error", allocStatus.Code
        RETURN
    END IF
    LET maybeHandle AS C.Handle OR NULL = ptrResult.Value()
    IF maybeHandle IS C.Handle THEN
        LET text AS STRING OR Error = maybeHandle.ReadString()
        IF text IS Error THEN
            PRINT text.Code = C.INVALID_ARGUMENT, text.Code
        ELSE
            PRINT "unexpected ok"
        END IF
        LET freeArgs AS C.Args = NEW C.Args()
        freeArgs.Add(maybeHandle)
        LET voidResult AS C.Void = NEW C.Void()
        LET freeStatus AS VOID OR Error = C.Call("@LIBRARY@", "test_free_bytes", freeArgs, voidResult)
        PRINT freeStatus IS Error
    ELSE
        PRINT "null handle"
    END IF
END FUNCTION
"#,
        "TRUE 1\nFALSE\n",
    );
}
