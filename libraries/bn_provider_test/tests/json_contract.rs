// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::fmt::Write as _;
use std::fs;
use std::process::{Command, Output};

use bn_provider_test::{ScratchDir, assert_outputs, bn_rt_archive, bnc_bin, bni_bin};

const MODULE: &str = include_str!("../../../modules/bn/BNJson.bn");

const HELPERS: &str = r"
IMPORT BNJson AS J

FUNCTION WriteCode(result AS VOID OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION ReadCode(result AS INT64 OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION ParseCode(text AS STRING) AS INTEGER
    LET result AS J.Json OR Error = J.Json.Parse(text)
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION
";

fn run_source_contract(label: &str, program: &str, expected: &str) {
    assert_outputs(label, source_outputs(label, program), expected);
}

#[expect(
    clippy::expect_used,
    reason = "fixture setup and process launch failures must fail the test"
)]
fn source_outputs(label: &str, program: &str) -> (Output, Output, Output) {
    let dir = ScratchDir::new(label);
    let module_dir = dir.join("modules");
    fs::create_dir(&module_dir).expect("create source module directory");
    fs::write(module_dir.join("BNJson.bn"), MODULE).expect("stage the actual source module");
    let source = dir.join("main.bn");
    // The import of a program goes before the functions of `HELPERS`.
    let program = program.trim_start();
    let (import, body) = match program.split_once('\n') {
        Some((line, rest)) if line.starts_with("IMPORT ") => (line, rest),
        _ => ("", program),
    };
    fs::write(&source, format!("{import}{HELPERS}\n{body}")).expect("write contract fixture");
    let interpreter = Command::new(bni_bin())
        .current_dir(dir.path())
        .env_remove("BN_LIBRARY_PATH")
        .args(["run", "--module-path"])
        .arg(&module_dir)
        .arg(&source)
        .output()
        .expect("run bni");
    let compile_and_run = |dynamic: bool| -> Output {
        let file = if dynamic { "dynamic" } else { "static" };
        let exe = dir.join(format!("{file}{}", std::env::consts::EXE_SUFFIX));
        let mut command = Command::new(bnc_bin());
        command
            .current_dir(dir.path())
            .env("BN_RT_LIB", bn_rt_archive())
            .env_remove("BN_LIBRARY_PATH")
            .arg("--module-path")
            .arg(&module_dir);
        if dynamic {
            command.arg("--dynamic-libraries");
        }
        let built = command
            .arg(&source)
            .arg("-o")
            .arg(&exe)
            .output()
            .expect("run bnc");
        assert!(
            built.status.success(),
            "{label} {file} build: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        Command::new(exe)
            .current_dir(dir.path())
            .env_remove("BN_LIBRARY_PATH")
            .output()
            .expect("run compiled fixture")
    };
    (interpreter, compile_and_run(false), compile_and_run(true))
}

#[test]
fn object_array_inspection_and_clone_preserve_values() {
    run_source_contract(
        "json-inspection-clone",
        r#"
FUNCTION Start() AS VOID
    LET obj AS J.Json = J.Json.Object()
    LET arr AS J.Json = J.Json.Array()
    PRINT J.Json.Kind(obj), J.Json.Kind(arr), J.Json.Length(obj), J.Json.Length(arr)
    PRINT WriteCode(J.Json.SetNull(obj, "present"))
    PRINT J.Json.Has(obj, "present"), J.Json.Has(obj, "missing"), J.Json.Has(arr, "present")
    PRINT WriteCode(J.Json.AppendInteger(arr, 7))
    LET copied AS J.Json OR Error = J.Json.Clone(arr)
    IF copied IS Error THEN
        PRINT copied.Code
        RETURN
    END IF
    PRINT J.Json.Kind(copied), J.Json.Length(copied), J.Json.GetIntegerAt(copied, 0)
    PRINT WriteCode(J.Json.SetIntegerAt(arr, 0, 9))
    PRINT J.Json.GetIntegerAt(copied, 0)
    LET scalar AS J.Json OR Error = J.Json.Parse("7")
    IF scalar IS J.Json THEN
        LET count AS INTEGER OR Error = J.Json.Length(scalar)
        IF count IS Error THEN
            PRINT count.Code = J.TYPE_MISMATCH
        END IF
    END IF
END FUNCTION
"#,
        "object array 0 0\n0\nTRUE FALSE FALSE\n0\narray 1 7\n0\n7\nTRUE\n",
    );
}

#[test]
fn rejected_moves_preserve_child_and_destination() {
    run_source_contract(
        "json-move-rejected",
        r#"
FUNCTION Start() AS VOID
    LET child AS J.Json = J.Json.Object()
    LET alias AS J.Json = child
    LET parent AS J.Json = J.Json.Array()
    PRINT WriteCode(J.Json.SetInteger(child, "id", 7))
    PRINT WriteCode(J.Json.SetJson(parent, "wrong", child)) = J.TYPE_MISMATCH
    PRINT WriteCode(J.Json.SetJsonAt(parent, 0, child)) = J.OUT_OF_RANGE
    PRINT WriteCode(J.Json.AppendJson(child, child)) = J.INVALID_ARGUMENT
    PRINT J.Json.GetInteger(alias, "id")
    PRINT J.Json.Length(parent)
END FUNCTION
"#,
        "0\nTRUE\nTRUE\nTRUE\n7\n0\n",
    );
}

#[test]
fn successful_moves_invalidate_every_child_alias() {
    for (operation, select) in [
        (
            "SetJson(parent, \"child\", child)",
            "GetJson(parent, \"child\")",
        ),
        ("SetJsonAt(items, 0, child)", "GetJsonAt(items, 0)"),
        ("AppendJson(items, child)", "GetJsonAt(items, 1)"),
    ] {
        let source = format!(
            r#"
FUNCTION Start() AS VOID
    LET child AS J.Json = J.Json.Object()
    LET alias AS J.Json = child
    LET parent AS J.Json = J.Json.Object()
    LET items AS J.Json = J.Json.Array()
    PRINT WriteCode(J.Json.AppendNull(items))
    PRINT WriteCode(J.Json.SetInteger(child, "id", 7))
    PRINT WriteCode(J.Json.{operation})
    LET inserted AS J.Json OR Error = J.Json.{select}
    IF inserted IS J.Json THEN
        PRINT J.Json.GetInteger(inserted, "id")
    END IF
    PRINT J.Json.Kind(alias)
END FUNCTION
"#
        );
        let (interpreter, static_native, dynamic_native) = source_outputs("json-move", &source);
        for (mode, output) in [
            ("bni", interpreter),
            ("static bnc", static_native),
            ("dynamic bnc", dynamic_native),
        ] {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success() && stderr.contains("USE_AFTER_RELEASE"),
                "{operation} {mode}: {stderr}"
            );
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
                "0\n0\n0\n7\n",
                "{operation} {mode}"
            );
        }
    }
}

#[test]
fn typed_object_and_array_operations_preserve_values_and_report_errors() {
    run_source_contract(
        "json-dom-types",
        r#"
FUNCTION Start() AS VOID
    LET obj AS J.Json = J.Json.Object()
    LET arr AS J.Json = J.Json.Array()
    PRINT J.Json.Kind(obj), J.Json.Kind(arr), J.Json.Length(obj), J.Json.Length(arr)
    PRINT WriteCode(J.Json.SetString(obj, "name", "pardal"))
    PRINT WriteCode(J.Json.SetInteger(obj, "n", 2147483648))
    PRINT WriteCode(J.Json.SetFloat(obj, "f", 1.5))
    PRINT WriteCode(J.Json.SetBoolean(obj, "flag", TRUE))
    PRINT WriteCode(J.Json.SetNull(obj, "nothing"))
    PRINT J.Json.GetString(obj, "name"), J.Json.GetInteger(obj, "n"), J.Json.GetFloat(obj, "f"), J.Json.GetBoolean(obj, "flag")
    PRINT J.Json.Has(obj, "nothing"), J.Json.Has(obj, "missing"), J.Json.Length(obj)
    PRINT ReadCode(J.Json.GetInteger(obj, "missing")) = J.NOT_FOUND
    PRINT ReadCode(J.Json.GetInteger(obj, "name")) = J.TYPE_MISMATCH
    PRINT WriteCode(J.Json.SetInteger(arr, "n", 0)) = J.TYPE_MISMATCH
    PRINT WriteCode(J.Json.AppendInteger(obj, 0)) = J.TYPE_MISMATCH
    PRINT WriteCode(J.Json.AppendString(arr, "first"))
    PRINT WriteCode(J.Json.AppendInteger(arr, -2147483649))
    PRINT WriteCode(J.Json.AppendFloat(arr, 2.5))
    PRINT WriteCode(J.Json.AppendBoolean(arr, FALSE))
    PRINT WriteCode(J.Json.AppendNull(arr))
    PRINT J.Json.GetStringAt(arr, 0), J.Json.GetIntegerAt(arr, 1), J.Json.GetFloatAt(arr, 2), J.Json.GetBooleanAt(arr, 3)
    PRINT J.Json.Length(arr)
    PRINT ReadCode(J.Json.GetIntegerAt(arr, -1)) = J.OUT_OF_RANGE
    PRINT ReadCode(J.Json.GetIntegerAt(arr, 5)) = J.OUT_OF_RANGE
    PRINT WriteCode(J.Json.SetStringAt(arr, 5, "outside")) = J.OUT_OF_RANGE
    PRINT WriteCode(J.Json.SetStringAt(arr, 0, "second"))
    PRINT WriteCode(J.Json.SetIntegerAt(arr, 1, 2147483649))
    PRINT WriteCode(J.Json.SetFloatAt(arr, 2, 3.5))
    PRINT WriteCode(J.Json.SetBooleanAt(arr, 3, TRUE))
    PRINT WriteCode(J.Json.SetNullAt(arr, 4))
    PRINT J.Json.GetStringAt(arr, 0), J.Json.GetIntegerAt(arr, 1), J.Json.GetFloatAt(arr, 2), J.Json.GetBooleanAt(arr, 3)
END FUNCTION
"#,
        "object array 0 0\n0\n0\n0\n0\n0\npardal 2147483648 1.5 TRUE\nTRUE FALSE 5\nTRUE\nTRUE\nTRUE\nTRUE\n0\n0\n0\n0\n0\nfirst -2147483649 2.5 FALSE\n5\nTRUE\nTRUE\nTRUE\n0\n0\n0\n0\n0\nsecond 2147483649 3.5 TRUE\n",
    );
}

#[test]
fn text_limits_count_utf8_bytes_on_input_and_output() {
    run_source_contract(
        "json-byte-limit",
        r#"
FUNCTION CheckOutput(value AS STRING OR Error) AS VOID
    IF value IS Error THEN
        PRINT value.Domain, value.Code = J.LIMIT
    ELSE
        PRINT SIZEOF(value)
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET block AS STRING = "éé"
    LET payload AS STRING = ""
    WHILE SIZEOF(block) < 8388608
        payload = payload + block
        block = block + block
    END WHILE
    LET exact AS STRING = "[\"" + payload + "\"]"
    PRINT SIZEOF(exact), ParseCode(exact)
    PRINT ParseCode(exact + " ") = J.PARSE_FAILED
    LET arr AS J.Json = J.Json.Array()
    PRINT WriteCode(J.Json.AppendString(arr, payload))
    CheckOutput(J.Json.Stringify(arr))
    PRINT WriteCode(J.Json.SetStringAt(arr, 0, payload + "x"))
    CheckOutput(J.Json.Stringify(arr))
END FUNCTION
"#,
        "8388608 0\nTRUE\n0\n8388608\n0\nBNJson TRUE\n",
    );
}

#[test]
fn parse_errors_preserve_domain_and_distinguish_positions() {
    run_source_contract(
        "json-error-report",
        r#"
FUNCTION Start() AS VOID
    LET first AS J.Json OR Error = J.Json.Parse("[?]")
    LET later AS J.Json OR Error = J.Json.Parse("[  ?]")
    IF first IS Error THEN
        PRINT first.Domain, first.Code = J.PARSE_FAILED, first.Operation
        IF later IS Error THEN
            PRINT LEN(first.Message) > 0, LEN(first.Cause) > 0, first.Cause <> later.Cause
        END IF
    END IF
END FUNCTION
"#,
        "BNJson TRUE BNJson.Json.Parse\nTRUE TRUE TRUE\n",
    );
}

#[test]
fn nested_reads_and_clone_isolate_changes_and_keep_integer_precision() {
    run_source_contract(
        "json-snapshot-reads",
        r#"
FUNCTION Start() AS VOID
    LET doc AS J.Json OR Error = J.Json.Parse("{\"a\":[{\"n\":9007199254740993}]}")
    IF doc IS Error THEN
        RETURN
    END IF
    LET copy AS J.Json OR Error = J.Json.Clone(doc)
    IF copy IS Error THEN
        RETURN
    END IF
    LET arr AS J.Json OR Error = J.Json.GetJson(copy, "a")
    IF arr IS Error THEN
        RETURN
    END IF
    LET item AS J.Json OR Error = J.Json.GetJsonAt(arr, 0)
    IF item IS Error THEN
        RETURN
    END IF
    PRINT J.Json.GetInteger(item, "n")
    PRINT WriteCode(J.Json.SetInteger(item, "n", 42))
    PRINT J.Json.Stringify(arr)
    PRINT WriteCode(J.Json.SetNullAt(arr, 0))
    PRINT J.Json.Stringify(copy)
    PRINT WriteCode(J.Json.SetNull(copy, "a"))
    PRINT J.Json.Stringify(doc)
END FUNCTION
"#,
        "9007199254740993\n0\n[{\"n\":9007199254740993}]\n0\n{\"a\":[{\"n\":9007199254740993}]}\n0\n{\"a\":[{\"n\":9007199254740993}]}\n",
    );
}

#[test]
fn parses_exactly_one_value_and_enforces_container_depth() {
    let depth_64 = format!("{}null{}", "[".repeat(64), "]".repeat(64));
    let depth_65 = format!("{}null{}", "[".repeat(65), "]".repeat(65));
    let program = format!(
        r#"
FUNCTION Start() AS VOID
    LET tab AS STRING OR Error = CHAR(9)
    LET cr AS STRING OR Error = CHAR(13)
    LET lf AS STRING OR Error = CHAR(10)
    IF tab IS STRING AND cr IS STRING AND lf IS STRING THEN
        PRINT ParseCode(" " + tab + cr + lf + "[] ") = 0
    END IF
    PRINT ParseCode("true false") = J.PARSE_FAILED
    PRINT ParseCode("01") = J.PARSE_FAILED
    PRINT ParseCode("1e9999") = J.PARSE_FAILED
    PRINT ParseCode("{{\"x\":1,\"x\":2}}") = J.PARSE_FAILED
    PRINT ParseCode("\"\\uD800\"") = J.PARSE_FAILED
    PRINT ParseCode("\"\\uD83D\\uDE00\"") = 0
    PRINT ParseCode("{depth_64}") = 0
    PRINT ParseCode("{depth_65}") = J.PARSE_FAILED
END FUNCTION
"#
    );
    run_source_contract(
        "json-parse-depth",
        &program,
        "TRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\n",
    );
}

#[test]
fn duplicate_keys_are_rejected_after_escape_decoding() {
    run_source_contract(
        "json-decoded-duplicate-keys",
        r#"
FUNCTION Start() AS VOID
    PRINT ParseCode("{\"a\":1,\"\\u0061\":2}") = J.PARSE_FAILED
    PRINT ParseCode("{\"a\":1,\"nested\":{\"a\":2}}") = 0
END FUNCTION
"#,
        "TRUE\nTRUE\n",
    );
}

#[test]
fn numeric_projections_are_exact() {
    run_source_contract(
        "json-projections",
        r#"
FUNCTION FloatCode(result AS FLOAT OR Error) AS INTEGER
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION Start() AS VOID
    LET obj AS J.Json = J.Json.Object()
    LET arr AS J.Json = J.Json.Array()
    PRINT WriteCode(J.Json.SetInteger(obj, "n", 9007199254740993))
    PRINT FloatCode(J.Json.GetFloat(obj, "n")) = J.TYPE_MISMATCH
    PRINT WriteCode(J.Json.AppendInteger(arr, 9007199254740994))
    PRINT FloatCode(J.Json.GetFloatAt(arr, 0))
    PRINT WriteCode(J.Json.SetFloatAt(arr, 0, 1.0))
    PRINT ReadCode(J.Json.GetIntegerAt(arr, 0)) = J.TYPE_MISMATCH
    PRINT WriteCode(J.Json.AppendFloat(arr, INF)) = J.INVALID_ARGUMENT
    PRINT WriteCode(J.Json.SetFloat(obj, "n", NAN)) = J.INVALID_ARGUMENT
    PRINT J.Json.GetInteger(obj, "n"), J.Json.Length(arr)
END FUNCTION
"#,
        "0\nTRUE\n0\n0\n0\nTRUE\nTRUE\nTRUE\n9007199254740993 1\n",
    );
}

#[test]
fn integer_tokens_must_fit_signed_storage() {
    run_source_contract(
        "json-integer-range",
        r#"
FUNCTION Start() AS VOID
    PRINT ParseCode("-9223372036854775809") = J.PARSE_FAILED
    PRINT ParseCode("9223372036854775808") = J.PARSE_FAILED
    LET doc AS J.Json OR Error = J.Json.Parse("[-9223372036854775808,9223372036854775807,1e0]")
    IF doc IS J.Json THEN
        PRINT J.Json.GetIntegerAt(doc, 0), J.Json.GetIntegerAt(doc, 1)
        PRINT ReadCode(J.Json.GetIntegerAt(doc, 2)) = J.TYPE_MISMATCH
    END IF
END FUNCTION
"#,
        "TRUE\nTRUE\n-9223372036854775808 9223372036854775807\nTRUE\n",
    );
}

#[test]
fn document_budget_counts_shared_subtrees_and_rolls_back() {
    run_source_contract(
        "json-budget",
        r#"
FUNCTION Start() AS VOID
    LET block AS STRING = "é"
    LET payload AS STRING = ""
    WHILE SIZEOF(block) < 8388608
        payload = payload + block
        block = block + block
    END WHILE
    LET arr AS J.Json = J.Json.Array()
    LET child AS J.Json = J.Json.Array()
    PRINT WriteCode(J.Json.AppendString(child, payload))
    LET copy AS J.Json OR Error = J.Json.Clone(child)
    IF copy IS Error THEN
        RETURN
    END IF
    PRINT WriteCode(J.Json.AppendJson(arr, child))
    PRINT WriteCode(J.Json.AppendJson(arr, copy)) = J.LIMIT
    PRINT J.Json.Length(arr), J.Json.Length(copy)
    PRINT WriteCode(J.Json.AppendString(arr, payload))
    PRINT WriteCode(J.Json.AppendNull(arr)) = J.LIMIT
    PRINT WriteCode(J.Json.SetNullAt(arr, 1)), WriteCode(J.Json.AppendNull(arr))
END FUNCTION
"#,
        "0\n0\nTRUE\n1 1\n0\nTRUE\n0 0\n",
    );
}

#[test]
fn replacing_a_deep_value_releases_its_depth_and_preserves_snapshots() {
    run_source_contract(
        "json-depth-rollback",
        r#"
FUNCTION Start() AS VOID
    LET child AS J.Json = J.Json.Array()
    PRINT WriteCode(J.Json.AppendNull(child))
    FOR i = 2 TO 64
        LET parent AS J.Json = J.Json.Array()
        IF WriteCode(J.Json.AppendJson(parent, child)) <> 0 THEN
            PRINT i
            RETURN
        END IF
        child = parent
    END FOR
    LET obj AS J.Json = J.Json.Object()
    PRINT WriteCode(J.Json.SetInteger(obj, "n", 42))
    PRINT WriteCode(J.Json.SetJson(obj, "n", child)) = J.LIMIT
    PRINT J.Json.GetInteger(obj, "n"), J.Json.Length(child)
    LET snapshot AS J.Json OR Error = J.Json.Clone(child)
    IF snapshot IS Error THEN
        RETURN
    END IF
    PRINT WriteCode(J.Json.SetNullAt(child, 0))
    PRINT WriteCode(J.Json.SetJson(obj, "n", child))
    PRINT WriteCode(J.Json.SetJson(obj, "n", snapshot)) = J.LIMIT
    PRINT J.Json.Stringify(obj)
END FUNCTION
"#,
        "0\n0\nTRUE\n42 1\n0\n0\nTRUE\n{\"n\":[null]}\n",
    );
}

#[test]
fn float_and_unicode_round_trips_do_not_depend_on_key_order() {
    run_source_contract(
        "json-codec",
        r#"
FUNCTION Start() AS VOID
    LET doc AS J.Json OR Error = J.Json.Parse("{\"z\":1.25e+2,\"k\":\"\\uD83D\\uDE00\\n\",\"a\":-1e-3,\"m\":true}")
    IF doc IS Error THEN
        PRINT doc
        RETURN
    END IF
    LET text AS STRING OR Error = J.Json.Stringify(doc)
    IF text IS Error THEN
        RETURN
    END IF
    LET copy AS J.Json OR Error = J.Json.Parse(text)
    IF copy IS Error THEN
        RETURN
    END IF
    PRINT J.Json.Length(copy), J.Json.GetFloat(copy, "z"), J.Json.GetFloat(copy, "a")
    PRINT J.Json.GetBoolean(copy, "m"), J.Json.GetString(copy, "k")
    PRINT ReadCode(J.Json.GetInteger(copy, "z")) = J.TYPE_MISMATCH
    PRINT ParseCode("1.") = J.PARSE_FAILED, ParseCode("1e+") = J.PARSE_FAILED
END FUNCTION
"#,
        "4 125.0 -0.001\nTRUE 😀\n\nTRUE\nTRUE TRUE\n",
    );
}

#[test]
fn dom_keeps_index_order_and_snapshots_after_flat_growth() {
    run_source_contract(
        "json-flat-growth",
        r#"
FUNCTION Start() AS VOID
    LET list AS J.Json = J.Json.Array()
    FOR i = 0 TO 4095
        IF WriteCode(J.Json.AppendInteger(list, i AS INT64)) <> 0 THEN
            PRINT "append failed", i
            RETURN
        END IF
    END FOR
    LET snapshot AS J.Json OR Error = J.Json.Clone(list)
    IF snapshot IS Error THEN
        RETURN
    END IF
    PRINT WriteCode(J.Json.SetNullAt(list, 2048))
    PRINT J.Json.Length(list), ReadCode(J.Json.GetIntegerAt(list, 2048)) = J.TYPE_MISMATCH
    LET total AS INT64 = 0
    FOR i = 0 TO 4095
        LET item AS INT64 OR Error = J.Json.GetIntegerAt(snapshot, i)
        IF item IS Error THEN
            RETURN
        END IF
        IF item <> i AS INT64 THEN
            PRINT "index mismatch", i, item
            RETURN
        END IF
        total = total + item
    END FOR
    PRINT total
END FUNCTION
"#,
        "0\n4096 TRUE\n8386560\n",
    );
}

#[test]
fn parse_validates_escape_boundaries_and_preserves_binary64_values() {
    run_source_contract(
        "json-number-and-escape-roundtrip",
        &r#"
FUNCTION Start() AS VOID
    PRINT ParseCode("\"\\uDC00\"") = J.PARSE_FAILED
    PRINT ParseCode("\"\\uD800\\u0041\"") = J.PARSE_FAILED
    PRINT ParseCode("\"\\x00\"") = J.PARSE_FAILED
    PRINT ParseCode("1e3080") = J.PARSE_FAILED
    LET doc AS J.Json OR Error = J.Json.Parse("[4.9406564584124654e-324,1.7976931348623157e308,\"\\u0000\"]")
    IF doc IS Error THEN
        PRINT doc
        RETURN
    END IF
    LET text AS STRING OR Error = J.Json.Stringify(doc)
    IF text IS Error THEN
        PRINT text
        RETURN
    END IF
    LET copy AS J.Json OR Error = J.Json.Parse(text)
    IF copy IS Error THEN
        PRINT copy
        RETURN
    END IF
    LET tiny AS FLOAT OR Error = J.Json.GetFloatAt(copy, 0)
    LET huge AS FLOAT OR Error = J.Json.GetFloatAt(copy, 1)
    LET nul AS STRING OR Error = J.Json.GetStringAt(copy, 2)
    IF tiny IS FLOAT AND huge IS FLOAT AND nul IS STRING THEN
        PRINT tiny = VAL("TINIEST"), huge = VAL("LARGEST"), SIZEOF(nul)
    END IF
END FUNCTION
"#
        .replace("TINIEST", &format!("0.{}5", "0".repeat(323)))
        .replace("LARGEST", &format!("17976931348623157{}", "0".repeat(292))),
        "TRUE\nTRUE\nTRUE\nTRUE\nTRUE TRUE 1\n",
    );
}

#[test]
fn stringify_caps_escape_expansion_at_the_byte_limit() {
    run_source_contract(
        "json-escaped-byte-limit",
        r#"
FUNCTION Start() AS VOID
    LET block AS STRING = "\"\\"
    LET payload AS STRING = ""
    WHILE SIZEOF(block) < 4194304
        payload = payload + block
        block = block + block
    END WHILE
    LET list AS J.Json = J.Json.Array()
    PRINT WriteCode(J.Json.AppendString(list, payload))
    LET text AS STRING OR Error = J.Json.Stringify(list)
    IF text IS STRING THEN
        PRINT SIZEOF(text)
    END IF
    PRINT WriteCode(J.Json.SetStringAt(list, 0, payload + "x"))
    LET over AS STRING OR Error = J.Json.Stringify(list)
    IF over IS Error THEN
        PRINT over.Code = J.LIMIT
    END IF
END FUNCTION
"#,
        "0\n8388608\n0\nTRUE\n",
    );
}

#[test]
fn write_precedence_surrogates_non_finite_and_self_move() {
    run_source_contract(
        "json-audit-edges",
        r#"
FUNCTION Start() AS VOID
    LET obj AS J.Json = J.Json.Object()
    LET arr AS J.Json = J.Json.Array()
    LET notNumber AS FLOAT = 0.0 / 0.0
    LET posInf AS FLOAT = 1.0 / 0.0
    LET negInf AS FLOAT = -1.0 / 0.0

    // Target kind and bounds take precedence over non-finite float values.
    PRINT WriteCode(J.Json.SetFloat(arr, "k", notNumber)) = J.TYPE_MISMATCH
    PRINT WriteCode(J.Json.AppendFloat(obj, posInf)) = J.TYPE_MISMATCH
    PRINT WriteCode(J.Json.SetFloatAt(arr, 0, negInf)) = J.OUT_OF_RANGE
    PRINT WriteCode(J.Json.SetFloat(obj, "k", notNumber)) = J.INVALID_ARGUMENT
    PRINT WriteCode(J.Json.SetFloat(obj, "k", posInf)) = J.INVALID_ARGUMENT
    PRINT WriteCode(J.Json.SetFloat(obj, "k", negInf)) = J.INVALID_ARGUMENT
    PRINT WriteCode(J.Json.AppendFloat(arr, notNumber)) = J.INVALID_ARGUMENT
    PRINT WriteCode(J.Json.AppendFloat(arr, 1.0)) = 0
    PRINT WriteCode(J.Json.SetFloatAt(arr, 0, posInf)) = J.INVALID_ARGUMENT

    // Self-insertion fails with INVALID_ARGUMENT and keeps the handle usable.
    PRINT WriteCode(J.Json.SetJson(obj, "self", obj)) = J.INVALID_ARGUMENT
    PRINT WriteCode(J.Json.AppendJson(arr, arr)) = J.INVALID_ARGUMENT
    PRINT WriteCode(J.Json.SetJsonAt(arr, 0, arr)) = J.INVALID_ARGUMENT
    PRINT J.Json.Length(obj), J.Json.Length(arr)

    // Invalid UTF-16 surrogates, raw control characters, and float overflow fail cleanly.
    PRINT ParseCode("\"\\uD800\"") = J.PARSE_FAILED
    PRINT ParseCode("\"\\uDC00\"") = J.PARSE_FAILED
    PRINT ParseCode("\"\\uD800abc\"") = J.PARSE_FAILED
    PRINT ParseCode("\"\\uD800\\u0041\"") = J.PARSE_FAILED
    LET rawCtrl AS STRING OR Error = CHAR(7)
    IF rawCtrl IS STRING THEN
        PRINT ParseCode("\"" + rawCtrl + "\"") = J.PARSE_FAILED
    END IF
    PRINT ParseCode("1e309") = J.PARSE_FAILED

    // INT64 extremes round-trip through Parse and Stringify.
    LET bounds AS J.Json OR Error = J.Json.Parse("[-9223372036854775808,9223372036854775807]")
    IF bounds IS J.Json THEN
        PRINT J.Json.GetIntegerAt(bounds, 0), J.Json.GetIntegerAt(bounds, 1)
    END IF

    // Descriptive Error.Message is not just the raw method name.
    LET missing AS INT64 OR Error = J.Json.GetInteger(obj, "absent")
    IF missing IS Error THEN
        PRINT missing.Code = J.NOT_FOUND, missing.Message <> "GetInteger", LEN(missing.Message) > 0
    END IF
END FUNCTION
"#,
        "TRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\n0 1\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\nTRUE\n-9223372036854775808 9223372036854775807\nTRUE TRUE TRUE\n",
    );
}

/// Every place the point may take in the digits of a number, against the same
/// value written without an exponent.
#[test]
fn number_has_the_value_of_its_plain_decimal() {
    const NUMBERS: [&str; 16] = [
        "1.5e3",
        "123.456e-2",
        "123.456e-3",
        "123.456e-4",
        "0.00012e2",
        "12e1",
        "12e0",
        "1.25E+1",
        "-7.5e-1",
        "0.0e5",
        "1e-300",
        "-2.5e-322",
        "1e308",
        "98765432109876543210.5",
        "0.1",
        "1e-330",
    ];
    let plain = |number: &str| {
        let value = number.parse::<f64>().expect("a finite number").abs();
        let sign = if number.starts_with('-') { "-" } else { "" };
        format!("{sign}VAL(\"{value}\")")
    };
    let mut checks = String::new();
    let mut expected = String::new();
    for (index, number) in NUMBERS.iter().enumerate() {
        writeln!(checks, "    Check(doc, {index}, {})", plain(number)).expect("write to a String");
        writeln!(expected, "{index} TRUE").expect("write to a String");
    }
    run_source_contract(
        "json-number-values",
        &format!(
            r#"
FUNCTION Check(doc AS J.Json, index AS INTEGER, expected AS FLOAT) AS VOID
    LET value AS FLOAT OR Error = J.Json.GetFloatAt(doc, index)
    IF value IS FLOAT THEN
        PRINT index, value = expected
    ELSE
        PRINT index, "no float"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET doc AS J.Json OR Error = J.Json.Parse("[{}]")
    IF doc IS Error THEN
        PRINT doc
        RETURN
    END IF
{checks}END FUNCTION
"#,
            NUMBERS.join(",")
        ),
        &expected,
    );
}

/// The work for a number follows its text: a large exponent costs no more
/// than a few times a short number.
#[test]
fn number_cost_does_not_follow_its_exponent() {
    run_source_contract(
        "json-number-cost",
        r#"
IMPORT HOST.Clock AS Clock

FUNCTION Elapsed(part AS STRING) AS INT64
    LET text AS STRING = part
    FOR i = 1 TO 9
        text = text + "," + text
    END FOR
    LET began AS INT64 = Clock.Timer()
    LET doc AS J.Json OR Error = J.Json.Parse("[" + text + "]")
    LET ended AS INT64 = Clock.Timer()
    IF doc IS J.Json THEN
        PRINT J.Json.Length(doc)
    END IF
    RETURN ended - began
END FUNCTION

FUNCTION Start() AS VOID
    LET short AS INT64 = Elapsed("1e-001")
    LET small AS INT64 = Elapsed("1e-322")
    LET large AS INT64 = Elapsed("1e+308")
    IF small > short * 5 OR large > short * 5 THEN
        PRINT "the cost follows the exponent:", short, small, large
    END IF
END FUNCTION
"#,
        "512\n512\n512\n",
    );
}

/// The tree of an array read from text is made in one pass, and that of an
/// array written value by value grows: both hold the same and take the same
/// writes, at every small size.
#[test]
fn an_array_read_from_text_takes_writes_like_one_that_grew() {
    run_source_contract(
        "json-array-built-once",
        r#"
FUNCTION Same(size AS INTEGER) AS BOOLEAN
    LET grown AS J.Json = J.Json.Array()
    LET text AS STRING = ""
    FOR i = 0 TO size - 1
        J.Json.AppendInteger(grown, i AS INT64)
        IF i > 0 THEN
            text = text + ","
        END IF
        text = text + STR(i)
    END FOR
    LET built AS J.Json OR Error = J.Json.Parse("[" + text + "]")
    IF built IS Error THEN
        RETURN FALSE
    END IF
    LET before AS J.Json OR Error = J.Json.Clone(built)
    FOR i = 0 TO size - 1
        J.Json.SetIntegerAt(grown, i, (i * 10) AS INT64)
        J.Json.SetIntegerAt(built, i, (i * 10) AS INT64)
    END FOR
    FOR i = 1 TO 20
        J.Json.AppendInteger(grown, (-i) AS INT64)
        J.Json.AppendInteger(built, (-i) AS INT64)
    END FOR
    LET one AS STRING OR Error = J.Json.Stringify(grown)
    LET two AS STRING OR Error = J.Json.Stringify(built)
    IF one IS Error OR two IS Error OR before IS Error THEN
        RETURN FALSE
    END IF
    LET kept AS STRING OR Error = J.Json.Stringify(before)
    LET length AS INTEGER OR Error = J.Json.Length(built)
    IF kept IS Error OR length IS Error THEN
        RETURN FALSE
    END IF
    RETURN one = two AND kept = "[" + text + "]" AND length = size + 20
END FUNCTION

FUNCTION Start() AS VOID
    LET checked AS INTEGER = 0
    FOR size = 0 TO 40
        IF Same(size) THEN
            checked = checked + 1
        ELSE
            PRINT "differs at", size
        END IF
    END FOR
    PRINT checked
    PRINT ParseCode("[1,]") = J.PARSE_FAILED, ParseCode("[1") = J.PARSE_FAILED, ParseCode("[,1]") = J.PARSE_FAILED, ParseCode("[") = J.PARSE_FAILED
END FUNCTION
"#,
        "41\nTRUE TRUE TRUE TRUE\n",
    );
}
