// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! End-to-end parity tests for `BNString` across `bni` (shared object),
//! static `bnc`, and `bnc --dynamic-libraries`.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::fs;
use std::path::Path;

use harness::{
    ScratchDir, assert_three_way_parity, bnstd_root, compile_bnc_dynamic, compile_bnc_static,
    ensure_bn_string_built, run_bni, run_executable, stage_dynamic_root,
};

fn assert_three_way_stop(name: &str, program: &str, stdout: &str, diagnostic: &str) {
    let (static_lib, shared_lib) = ensure_bn_string_built();
    let dir = ScratchDir::new(name);
    let source = dir.join("main.bn");
    assert!(fs::write(&source, program).is_ok(), "write program");
    let (config, _dest) = stage_dynamic_root(&dir, &shared_lib);

    let interpreted = run_bni(&source, dir.path(), &config);
    let static_exe = dir.join(format!("static{}", std::env::consts::EXE_SUFFIX));
    let static_dir = static_lib.parent().unwrap_or_else(|| Path::new("."));
    let static_build = compile_bnc_static(&source, &static_exe, static_dir);
    assert!(
        static_build.status.success(),
        "static compile: {}",
        String::from_utf8_lossy(&static_build.stderr)
    );
    let native = run_executable(&static_exe, dir.path(), None);
    let dynamic_exe = dir.join(format!("dynamic{}", std::env::consts::EXE_SUFFIX));
    let dynamic_build = compile_bnc_dynamic(&source, &dynamic_exe);
    assert!(
        dynamic_build.status.success(),
        "dynamic compile: {}",
        String::from_utf8_lossy(&dynamic_build.stderr)
    );
    let dynamic = run_executable(&dynamic_exe, dir.path(), Some(&config));
    for (mode, output) in [
        ("bni", interpreted),
        ("bnc static", native),
        ("bnc dynamic", dynamic),
    ] {
        assert!(!output.status.success(), "{mode} must stop");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            stdout,
            "{mode} prior output"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{mode} diagnostic: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn str_doc_1_bnstring_tour_example_matches_across_all_three_execution_modes() {
    let tour_path = bnstd_root().join("examples/bnstring_tour.bn");
    let tour_source = fs::read_to_string(&tour_path).unwrap_or_default();
    assert!(!tour_source.is_empty(), "read examples/bnstring_tour.bn");

    let expected = "\
Len= 18
Length= 18
IsEmpty(empty)= TRUE
IsEmpty(nonempty)= FALSE
ToLower=[  hello,world,bn  ]
ToUpper=[  HELLO,WORLD,BN  ]
Unicode ToLower= ação
Unicode ToUpper= AÇÃO
Unicode ToUpper eszett= STRASSE
S.ToLower= οδος
S.ToUpper= ÁGUA
CharAt(1)= ç
Concat= ação!
Contains world?  TRUE
IndexOf world= 8
Trimmed= hello,world,bn
ToNumber(42): INTEGER 42
ToNumber(3000000000): INT64 3000000000
ToNumber(10.0): FLOAT 10.0
ToNumber(-1.5e-2): FLOAT -0.015
ToNumber(padded): NA
Trim().ToNumber(): FLOAT 10.0
Tokens:
  [ hello ]
  [ world ]
  [ bn ]
After Reset first= hello
empty sep -> NULL (ok)
Pieces:
   0 [One rule. ]
   6 [le. Another rule. ]
   20 [le. The end.]
";
    assert_three_way_parity("tour", &tour_source, expected);
}

#[test]
fn to_number_module_and_instance_match_strict_literal_rules_on_all_modes() {
    let program = "\
IMPORT BNString AS S

FUNCTION Describe(v AS INTEGER OR INT64 OR FLOAT OR NA) AS STRING
    IF v IS INTEGER THEN
        RETURN \"INT32:\" + STR(v)
    END IF
    IF v IS INT64 THEN
        RETURN \"INT64:\" + STR(v)
    END IF
    IF v IS FLOAT THEN
        RETURN \"FLOAT:\" + STR(v)
    END IF
    RETURN \"NA\"
END FUNCTION

FUNCTION Start() AS VOID
    PRINT Describe(S.ToNumber(\"42\"))
    PRINT Describe(S.ToNumber(\"-2147483648\"))
    PRINT Describe(S.ToNumber(\"2147483648\"))
    PRINT Describe(S.ToNumber(\"9223372036854775807\"))
    PRINT Describe(S.ToNumber(\"10.0\"))
    PRINT Describe(S.ToNumber(\"-12.75\"))
    PRINT Describe(S.ToNumber(\"1e5\"))
    PRINT Describe(S.ToNumber(\"1.5E-3\"))
    PRINT Describe(S.ToNumber(\" 10.0 \"))
    PRINT Describe(S.ToNumber(\"12abc\"))
    PRINT Describe(S.ToNumber(\"3,14\"))
    PRINT Describe(S.ToNumber(\"NAN\"))
    PRINT Describe(S.ToNumber(\"INF\"))
    PRINT Describe(S.ToNumber(\"0x10\"))
    PRINT Describe(S.ToNumber(\".5\"))
    PRINT Describe(S.ToNumber(\"1.\"))
    PRINT Describe(S.ToNumber(\"9223372036854775808\"))
    PRINT Describe(S.ToNumber(\"1e309\"))
    PRINT Describe(S.ToNumber(\"\"))

    LET wrapped AS S.String = NEW S.String(\"  10.0  \")
    PRINT Describe(wrapped.ToNumber())
    PRINT Describe(wrapped.Trim().ToNumber())
    LET big AS S.String = NEW S.String(\"3000000000\")
    PRINT Describe(big.ToNumber())
END FUNCTION
";
    let expected = "\
INT32:42
INT32:-2147483648
INT64:2147483648
INT64:9223372036854775807
FLOAT:10.0
FLOAT:-12.75
FLOAT:100000.0
FLOAT:0.0015
NA
NA
NA
NA
NA
NA
NA
NA
NA
NA
NA
NA
FLOAT:10.0
INT64:3000000000
";
    assert_three_way_parity("to-number", program, expected);
}

#[test]
fn is_empty_matches_across_all_three_modes() {
    let program = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET empty AS S.String = NEW S.String(\"\")
    LET space AS S.String = NEW S.String(\" \")
    LET ascii AS S.String = NEW S.String(\"bn\")
    LET emoji AS S.String = NEW S.String(\"😀\")
    LET trimmed AS S.String = NEW S.String(\"   \").Trim()
    LET joined AS S.String = empty.Concat(\"\")
    LET nul AS STRING OR Error = CHAR(0)
    IF nul IS Error THEN
        STOP 1
    END IF
    LET nulStr AS S.String = NEW S.String(nul)
    PRINT empty.IsEmpty()
    PRINT space.IsEmpty()
    PRINT ascii.IsEmpty()
    PRINT emoji.IsEmpty()
    PRINT trimmed.IsEmpty()
    PRINT joined.IsEmpty()
    PRINT nulStr.IsEmpty()
END FUNCTION
";
    let expected = "\
TRUE
FALSE
FALSE
FALSE
TRUE
TRUE
FALSE
";
    assert_three_way_parity("is-empty", program, expected);
}

#[test]
fn string_tokenizer_survives_source_release_and_matches_all_modes() {
    let program = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET src AS S.String = NEW S.String(\"um,dois,três,\")
    LET tok AS S.Tokenizer OR NULL = src.Tokenizer(\",\")
    LET emptyTok AS S.Tokenizer OR NULL = src.Tokenizer(\"\")
    PRINT emptyTok IS NULL
    RELEASE src
    IF tok IS S.Tokenizer THEN
        WHILE TRUE
            LET item AS STRING OR EOF = tok.Next()
            IF item IS STRING THEN
                PRINT \"[\" + item + \"]\"
            ELSE
                EXIT WHILE
            END IF
        END WHILE
        tok.Reset()
        LET again AS STRING OR EOF = tok.Next()
        IF again IS STRING THEN
            PRINT \"again:\" + again
        END IF
    END IF
END FUNCTION
";
    let expected = "\
TRUE
[um]
[dois]
[três]
[]
again:um
";
    assert_three_way_parity("zero-copy-tok", program, expected);
}

#[test]
fn unicode_embedded_nul_trim_tokenizer_edge_cases_and_arc_release_match() {
    let program = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET nul AS STRING OR Error = CHAR(0)
    IF nul IS Error THEN
        STOP 1
    END IF
    LET withNul AS S.String = NEW S.String(\"a\" + nul + \"b\")
    PRINT withNul.Len(), withNul.Contains(nul), LEN(withNul.ToString())
    LET idxNul AS INTEGER OR NA = withNul.IndexOf(nul)
    IF idxNul IS INTEGER THEN
        PRINT \"nul_idx\", idxNul
    END IF
    PRINT withNul.CharAt(1) = nul, withNul.CharAt(2)

    LET nbsp AS STRING OR Error = CHAR(160)
    IF nbsp IS Error THEN
        STOP 1
    END IF
    LET trimTest AS S.String = NEW S.String(\" \" + nbsp + \"ok\" + nbsp + \" \")
    PRINT trimTest.Trim().Len()

    LET tok AS S.Tokenizer OR NULL = S.Tokenizer.New(\"a,b,\", \",\")
    IF tok IS S.Tokenizer THEN
        REPEAT
            LET part AS STRING OR EOF = tok.Next()
            IF part IS STRING THEN
                PRINT \"[\" + part + \"]\"
            ELSE
                EXIT REPEAT
            END IF
        UNTIL FALSE
        END REPEAT
        tok.Reset()
        LET first AS STRING OR EOF = tok.Next()
        IF first IS STRING THEN
            PRINT \"reset:\" + first
        END IF
    END IF

    LET directEmpty AS S.Tokenizer = NEW S.Tokenizer(\"abc\", \"\")
    LET emptyNext AS STRING OR EOF = directEmpty.Next()
    PRINT \"empty_sep_eof\", emptyNext IS EOF

    LET owned AS S.String = NEW S.String(\"arc\")
    LET weakRef AS WEAK S.String OR NULL = owned
    PRINT weakRef IS NULL, owned IS S.String
    RELEASE owned
    PRINT weakRef IS NULL
END FUNCTION
";
    let expected = "\
3 TRUE 3
nul_idx 1
TRUE b
4
[a]
[b]
[]
reset:a
empty_sep_eof TRUE
FALSE TRUE
TRUE
";
    assert_three_way_parity("edge-cases-arc", program, expected);
}

#[test]
fn exceeding_host_string_max_bytes_stops_with_allocation_too_large_on_all_modes() {
    // 1024 bytes doubled 14 times = 16 MiB (16_777_216 bytes); one more Concat
    // crosses HOST_STRING_MAX_BYTES and must stop cleanly with ALLOCATION_TOO_LARGE.
    let program = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET chunk AS STRING = \"aaaaaaaaaaaaaaaa\"
    LET i AS INTEGER = 0
    WHILE i < 10
        chunk = chunk + chunk
        i = i + 1
    END WHILE
    LET s AS S.String = NEW S.String(chunk)
    LET j AS INTEGER = 0
    WHILE j < 10
        s = s.Concat(s.ToString())
        j = j + 1
    END WHILE
    PRINT \"before-limit\", s.Len()
    LET boom AS S.String = s.Concat(\"x\")
    PRINT boom.Len()
END FUNCTION
";
    assert_three_way_stop(
        "limit-stop",
        program,
        "before-limit 16777216\n",
        "ALLOCATION_TOO_LARGE",
    );
}

#[test]
fn str_construct_2_oversized_constructor_stops_on_all_modes() {
    let program = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET text AS STRING = \"aaaaaaaaaaaaaaaa\"
    LET i AS INTEGER = 0
    WHILE i < 20
        text = text + text
        i = i + 1
    END WHILE
    LET at_limit AS S.String = NEW S.String(text)
    PRINT \"at-limit\", at_limit.Len(), LEN(at_limit.ToString())
    PRINT \"before-constructor\"
    LET value AS S.String = NEW S.String(text + \"x\")
    PRINT value.Len()
END FUNCTION
";
    assert_three_way_stop(
        "constructor-limit",
        program,
        "at-limit 16777216 16777216\nbefore-constructor\n",
        "ALLOCATION_TOO_LARGE",
    );
}

#[test]
fn unicode_case_expansion_stops_at_the_host_limit_on_all_modes() {
    for (label, scalar, method) in [
        ("lowercase-limit", 'İ', "ToLower"),
        ("uppercase-limit", 'ΐ', "ToUpper"),
    ] {
        // Both seed scalars occupy two UTF-8 bytes and their mappings expand.
        let seed = scalar.to_string().repeat(16);
        let program = format!(
            "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET text AS STRING = \"{seed}\"
    LET i AS INTEGER = 0
    WHILE i < 19
        text = text + text
        i = i + 1
    END WHILE
    LET value AS S.String = NEW S.String(text)
    PRINT \"before-case\", value.Len()
    LET converted AS S.String = value.{method}()
    PRINT converted.Len()
END FUNCTION
"
        );
        assert_three_way_stop(
            label,
            &program,
            "before-case 8388608\n",
            "ALLOCATION_TOO_LARGE",
        );
    }
}

#[test]
fn str_case_3_module_and_instance_case_mapping_match_on_all_modes() {
    let program = "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    PRINT S.ToLower(\"ÁGUA ΟΔΟΣ\")
    PRINT S.ToUpper(\"straße\")
    PRINT LEN(S.ToLower(\"İ\"))
    PRINT S.ToLower(\"\")
    PRINT S.ToUpper(\"bn 0.7\")
    LET s AS S.String = NEW S.String(\"Ação ΟΣ\")
    PRINT s.ToLower().ToString()
    PRINT s.ToUpper().ToString()
    PRINT s.ToUpper().Len()
END FUNCTION
";
    let expected = "água οδος\nSTRASSE\n2\n\nBN 0.7\nação ος\nAÇÃO ΟΣ\n7\n";
    assert_three_way_parity("str-case-3-mapping", program, expected);
}

#[test]
fn str_case_3_module_case_mapping_stops_at_the_host_limit_on_all_modes() {
    for (label, scalar, function) in [
        ("module-lowercase-limit", 'İ', "ToLower"),
        ("module-uppercase-limit", 'ΐ', "ToUpper"),
    ] {
        // Both seed scalars occupy two UTF-8 bytes and their mappings expand.
        let seed = scalar.to_string().repeat(16);
        let program = format!(
            "\
IMPORT BNString AS S

FUNCTION Start() AS VOID
    LET text AS STRING = \"{seed}\"
    LET i AS INTEGER = 0
    WHILE i < 19
        text = text + text
        i = i + 1
    END WHILE
    PRINT \"before-case\", LEN(text)
    LET converted AS STRING = S.{function}(text)
    PRINT LEN(converted)
END FUNCTION
"
        );
        assert_three_way_stop(
            label,
            &program,
            "before-case 8388608\n",
            "ALLOCATION_TOO_LARGE",
        );
    }
}

#[test]
fn str_case_3_former_method_names_do_not_resolve() {
    let (_static_lib, shared_lib) = ensure_bn_string_built();
    for method in ["LowCaps", "HiCaps"] {
        let dir = ScratchDir::new(&format!("str-case-3-{method}"));
        let source = dir.join("main.bn");
        let program = format!(
            "IMPORT BNString AS S\n\nFUNCTION Start() AS VOID\n    LET s AS S.String = NEW S.String(\"Ab\")\n    PRINT s.{method}().ToString()\nEND FUNCTION\n"
        );
        assert!(fs::write(&source, program).is_ok(), "write program");
        let (config, _dest) = stage_dynamic_root(&dir, &shared_lib);
        let output = run_bni(&source, dir.path(), &config);
        assert!(!output.status.success(), "{method} must not resolve");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(method) && !stderr.contains("ALLOCATION_TOO_LARGE"),
            "{method} diagnostic: {stderr}"
        );
    }
}
