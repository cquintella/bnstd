// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(dead_code, unreachable_pub)]

#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/mod.rs"]
mod support;

use std::fs;
use std::process::Command;
use std::time::Duration;
use support::{TestDir, bnc, bni};

const PROCESS_TIMEOUT: Duration = Duration::from_secs(30);

fn run_bni(source: &str) -> (i32, String) {
    let dir = TestDir::new("math-exec").expect("test dir");
    let file = dir.join("main.bn");
    fs::write(&file, source).expect("write source");
    let output = bni()
        .args(["run", file.to_str().expect("path")])
        .output()
        .expect("run bni");
    if output.status.code() != Some(0) {
        eprintln!("bni stderr: {}", String::from_utf8_lossy(&output.stderr));
    }
    (
        output.status.code().unwrap_or(1),
        String::from_utf8_lossy(&output.stdout).to_string(),
    )
}

fn assert_dual_match(source: &str, expected_stdout: &str) {
    let dir = TestDir::new("math-dual").expect("test dir");
    let file = dir.join("main.bn");
    fs::write(&file, source).expect("write source");

    // 1. Run in bni
    let interp = bni()
        .args(["run", file.to_str().expect("path")])
        .output()
        .expect("run bni");
    assert_eq!(
        interp.status.code(),
        Some(0),
        "bni failed: {}",
        String::from_utf8_lossy(&interp.stderr)
    );
    let interp_out = String::from_utf8_lossy(&interp.stdout);
    assert_eq!(interp_out, expected_stdout, "bni output mismatch");

    // 2. Run in bnc
    let artifact = dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let built = bnc()
        .arg(&file)
        .arg("-o")
        .arg(&artifact)
        .output()
        .expect("run bnc");
    assert_eq!(
        built.status.code(),
        Some(0),
        "bnc build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let native = Command::new(&artifact)
        .output()
        .expect("run compiled artifact");
    assert_eq!(
        native.status.code(),
        Some(0),
        "compiled artifact exited non-zero"
    );
    let native_out = String::from_utf8_lossy(&native.stdout);
    assert_eq!(native_out, expected_stdout, "bnc native output mismatch");
}

#[test]
fn bnmath_conversion_constants_and_statistics() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET values AS INTEGER[4] = [1, 2, 2, 5]
    PRINT VAL(" 3.14"), Math.Limits.MAX_INTEGER, Math.MEAN(values), Math.MEDIAN(values), Math.MODE(values), Math.RANGE(values)
END FUNCTION
"#;
    let (code, output) = run_bni(source);
    assert_eq!(code, 0);
    assert_eq!(output, "3.14 2147483647 2.5 2.0 2.0 4.0\n");
}

#[test]
fn bnmath_vector_min_max_and_mode() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET int_vals AS INTEGER[4] = [10, -5, 20, 3]
    PRINT Math.MIN(int_vals), Math.MAX(int_vals)
    LET tie_vals AS FLOAT[4] = [1.0, 1.0, 2.0, 2.0]
    PRINT Math.MODE(tie_vals)
    LET empty_vals AS FLOAT[0] = []
    PRINT Math.MODE(empty_vals)
END FUNCTION
"#;
    let (code, output) = run_bni(source);
    assert_eq!(code, 0);
    assert_eq!(output, "-5 20\nNA\nNA\n");
}

#[test]
fn bnmath_pure_bn_divisors_gcd_and_lcm() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    PRINT Math.Gcd(12, 18), Math.Gcd(-12, 18), Math.Gcd(12, -18), Math.Gcd(-12, -18)
    PRINT Math.Gcd(17, 19), Math.Gcd(0, 5), Math.Gcd(5, 0), Math.Gcd(0, 0)
    PRINT Math.Lcm(12, 18), Math.Lcm(-12, 18), Math.Lcm(17, 19), Math.Lcm(0, 5), Math.Lcm(5, 0)
END FUNCTION
"#;
    let (code, output) = run_bni(source);
    assert_eq!(code, 0);
    assert_eq!(output, "6 6 6 6\n1 5 5 0\n36 36 323 0 0\n");
}

#[test]
fn bnmath_pure_bn_angles_dual_parity() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    PRINT Math.Pi
    PRINT Math.DegreeToRad(180.0), Math.DegreeToRad(90.0)
    PRINT Math.RadToDegree(Math.Pi), Math.RadToDegree(0.0)
END FUNCTION
"#;
    let expected = "3.141592653589793\n3.141592653589793 1.5707963267948966\n180.0 0.0\n";
    assert_dual_match(source, expected);
}

#[test]
fn bnmath_algebraic_reductions_dual_parity() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET vals AS FLOAT[4] = [1.0, 2.0, 3.0, 4.0]
    PRINT Math.Sum(vals), Math.Product(vals)
END FUNCTION
"#;
    let expected = "10.0 24.0\n";
    assert_dual_match(source, expected);
}

#[test]
fn bnmath_scalars_and_rounding() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    PRINT Math.ABS(-42.5), Math.SIGN(-10.0), Math.SIGN(10.0), Math.SIGN(0.0)
    PRINT Math.FLOOR(3.7), Math.CEIL(3.2), Math.TRUNC(3.7), Math.ROUND(3.55, 1)
    PRINT Math.SQRT(16.0), Math.HYPOT(3.0, 4.0), Math.POW(2.0, 3.0)
END FUNCTION
"#;
    let expected = "42.5 -1.0 1.0 0.0\n3.0 4.0 3.0 3.6\n4.0 5.0 8.0\n";
    assert_dual_match(source, expected);
}

#[test]
fn bnmath_vector_association_dual_parity() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET x AS FLOAT[3] = [1.0, 2.0, 3.0]
    LET y AS FLOAT[3] = [4.0, 5.0, 6.0]
    PRINT Math.Dot(x, y)
END FUNCTION
"#;
    let expected = "32.0\n";
    assert_dual_match(source, expected);
}

#[test]
fn bnmath_student_t_and_temporal() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    PRINT Math.StudentT(0.0, 5.0)
    PRINT Math.TOHOUR((3600000 * 5) AS TIMESTAMP)
    PRINT Math.TOWEEKDAY(0 AS TIMESTAMP)
END FUNCTION
"#;
    let (code, output) = run_bni(source);
    assert_eq!(code, 0);
    assert_eq!(output, "0.5\n5\n4\n");
}

/// One BNMath member whose contract stops the program (DEC-63): the
/// declarations that set it up, the call, and the run-time diagnostic.
struct Stop {
    name: &'static str,
    declarations: &'static [&'static str],
    call: &'static str,
    code: &'static str,
}

const STOPS: &[Stop] = &[
    Stop {
        name: "abs-of-min-int8",
        declarations: &["LET v AS INT8 = -127 - 1"],
        call: "Math.ABS(v)",
        code: "NUMERIC_OVERFLOW",
    },
    Stop {
        name: "abs-of-min-int16",
        declarations: &["LET v AS INT16 = -32767 - 1"],
        call: "Math.ABS(v)",
        code: "NUMERIC_OVERFLOW",
    },
    Stop {
        name: "abs-of-min-integer",
        declarations: &["LET v AS INTEGER = -2147483647 - 1"],
        call: "Math.ABS(v)",
        code: "NUMERIC_OVERFLOW",
    },
    Stop {
        name: "abs-of-min-int64",
        declarations: &["LET v AS INT64 = -9223372036854775807 - 1"],
        call: "Math.ABS(v)",
        code: "NUMERIC_OVERFLOW",
    },
    Stop {
        name: "min-of-empty-float",
        declarations: &["LET v AS FLOAT[0] = []"],
        call: "Math.MIN(v)",
        code: "INDEX_OUT_OF_BOUNDS",
    },
    Stop {
        name: "max-of-empty-integer",
        declarations: &["LET v AS INTEGER[0] = []"],
        call: "Math.MAX(v)",
        code: "INDEX_OUT_OF_BOUNDS",
    },
    Stop {
        name: "dot-length-mismatch",
        declarations: &[
            "LET a AS FLOAT[2] = [1.0, 2.0]",
            "LET b AS FLOAT[3] = [1.0, 2.0, 3.0]",
        ],
        call: "Math.Dot(a, b)",
        code: "VECTOR_LENGTH_MISMATCH",
    },
    Stop {
        name: "covariance-length-mismatch",
        declarations: &[
            "LET a AS FLOAT[2] = [1.0, 2.0]",
            "LET b AS FLOAT[3] = [1.0, 2.0, 3.0]",
        ],
        call: "Math.Covariance(a, b)",
        code: "VECTOR_LENGTH_MISMATCH",
    },
    Stop {
        name: "correlation-length-mismatch",
        declarations: &[
            "LET a AS FLOAT[2] = [1.0, 2.0]",
            "LET b AS FLOAT[3] = [1.0, 2.0, 3.0]",
        ],
        call: "Math.Correlation(a, b)",
        code: "VECTOR_LENGTH_MISMATCH",
    },
    Stop {
        name: "todate-out-of-civil-range",
        declarations: &["LET t AS TIMESTAMP = 9223372036854775807 AS TIMESTAMP"],
        call: "Math.TODATE(t)",
        code: "FORMAT_OUT_OF_RANGE",
    },
    Stop {
        name: "totime-before-year-one",
        declarations: &["LET t AS TIMESTAMP = (-9223372036854775807 - 1) AS TIMESTAMP"],
        call: "Math.TOTIME(t)",
        code: "FORMAT_OUT_OF_RANGE",
    },
];

/// The program of `stop` and the `line:column` of its call: line 4 is the
/// first declaration, then `PRINT "before"`, then `PRINT <call>` (column 11).
fn stop_program(stop: &Stop) -> (String, String) {
    let mut source = String::from("IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n");
    for declaration in stop.declarations {
        source.push_str(&format!("    {declaration}\n"));
    }
    source.push_str(&format!(
        "    PRINT \"before\"\n    PRINT {}\n    PRINT \"after\"\nEND FUNCTION\n",
        stop.call
    ));
    let line = 5 + stop.declarations.len();
    (source, format!("main.bn:{line}:11"))
}

/// (exit code, stdout, stderr) of `bni run` and of the `bnc` artifact.
fn stop_outcomes(directory: &TestDir) -> [(&'static str, Option<i32>, String, String); 2] {
    let file = directory.join("main.bn");
    let interpreted = bni()
        .args(["run", file.to_str().expect("path")])
        .output()
        .expect("run bni");
    let artifact = directory.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let built = bnc()
        .arg(&file)
        .arg("-o")
        .arg(&artifact)
        .output()
        .expect("run bnc");
    // A refused build is the `bnc` outcome, so every stop is reported.
    let compiled = if built.status.success() {
        Command::new(&artifact)
            .current_dir(directory.path())
            .output()
            .expect("run compiled artifact")
    } else {
        built
    };
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).to_string();
    [
        (
            "bni",
            interpreted.status.code(),
            text(&interpreted.stdout),
            text(&interpreted.stderr),
        ),
        (
            "bnc",
            compiled.status.code(),
            text(&compiled.stdout),
            text(&compiled.stderr),
        ),
    ]
}

/// STOP-1 step 2 (DEC-63): every BNMath stop prints its run-time diagnostic
/// at the program's call site and exits 1 on both backends, with the output
/// printed before it intact and nothing after it.
#[test]
fn every_bnmath_stop_reports_its_call_site_on_both_backends() {
    let mut failures = Vec::new();
    for stop in STOPS {
        let directory = TestDir::new(&format!("math-stop-{}", stop.name)).expect("test dir");
        let (source, site) = stop_program(stop);
        fs::write(directory.join("main.bn"), source).expect("write source");
        let outcomes = stop_outcomes(&directory);
        for (backend, code, stdout, stderr) in &outcomes {
            let label = format!("{} on {backend}", stop.name);
            if *code != Some(1) {
                failures.push(format!("{label}: exit {code:?}, stderr {stderr:?}"));
            }
            if stdout != "before\n" {
                failures.push(format!("{label}: stdout {stdout:?}"));
            }
            if !stderr.contains(&format!("error[{}]", stop.code)) {
                failures.push(format!("{label}: no error[{}] in {stderr:?}", stop.code));
            }
            if !stderr.contains(&site) {
                failures.push(format!("{label}: no call site {site} in {stderr:?}"));
            }
        }
        if outcomes[0].3 != outcomes[1].3 {
            failures.push(format!(
                "{}: bni and bnc print different diagnostics:\n{}\n---\n{}",
                stop.name, outcomes[0].3, outcomes[1].3
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// STOP-1 step 2 (DEC-63; `docs` 9.7): a stop inside a library never ends
/// the host. `bni eval --format json` hosts the program in-process; after a
/// stop it still answers with its JSON result: the diagnostic at the call,
/// the output printed before it.
#[test]
fn a_bnmath_stop_leaves_the_hosting_session_running() {
    for stop in STOPS {
        let mut source = String::from("IMPORT BNMath AS Math\n");
        for declaration in stop.declarations {
            source.push_str(&format!("{declaration}\n"));
        }
        source.push_str(&format!("PRINT \"before\"\nPRINT {}\n", stop.call));
        let line = 3 + stop.declarations.len();
        let mut child = bni()
            .args(["eval", "--stdin", "--format", "json"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn bni eval");
        {
            use std::io::Write as _;
            let mut input = child.stdin.take().expect("stdin");
            input.write_all(source.as_bytes()).expect("write stdin");
        }
        let output = child.wait_with_output().expect("bni eval");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let result: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
            panic!(
                "{}: the host answered no JSON result ({error}); stdout {stdout:?}, stderr {:?}",
                stop.name,
                String::from_utf8_lossy(&output.stderr)
            )
        });
        assert_eq!(result["ok"], false, "{}: {result}", stop.name);
        assert_eq!(result["stdout"], "before\n", "{}: {result}", stop.name);
        let diagnostic = &result["diagnostics"][0];
        assert_eq!(diagnostic["code"], stop.code, "{}: {result}", stop.name);
        assert_eq!(
            diagnostic["labels"][0]["start"]["line"], line,
            "{}: {result}",
            stop.name
        );
        assert_eq!(
            diagnostic["labels"][0]["start"]["column"], 7,
            "{}: {result}",
            stop.name
        );
    }
}

/// One value of every numeric type, for the polymorphic `BNMath` forms
/// (bnmath.md, "Integer and general numeric functions").
const EVERY_NUMERIC_TYPE: &str = "    LET b AS BYTE = 7
    LET i8 AS INT8 = -7
    LET i16 AS INT16 = -300
    LET i32 AS INTEGER = -70000
    LET i64 AS INT64 = -5000000000
    LET u16 AS UINT16 = 9
    LET u32 AS UINT32 = 0
    LET u64 AS UINT64 = 12
    LET f32 AS FLOAT32 = -2.5
    LET f64 AS FLOAT = -4.25
";

/// STOP-1 step 2 (guardian verdict 2026-11-19): `ABS` and `SIGN` take any
/// numeric type and return the same type, on both backends.
#[test]
fn abs_and_sign_keep_every_numeric_type_on_both_backends() {
    let mut source =
        format!("IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n{EVERY_NUMERIC_TYPE}");
    for name in [
        "b", "i8", "i16", "i32", "i64", "u16", "u32", "u64", "f32", "f64",
    ] {
        source.push_str(&format!(
            "    PRINT Math.ABS({name}), TYPEOF(Math.ABS({name})), Math.SIGN({name}), TYPEOF(Math.SIGN({name}))\n"
        ));
    }
    source.push_str("END FUNCTION\n");
    let expected = "\
7 BYTE 1 BYTE
7 INT8 -1 INT8
300 INT16 -1 INT16
70000 INT32 -1 INT32
5000000000 INT64 -1 INT64
9 UINT16 1 UINT16
0 UINT32 0 UINT32
12 UINT64 1 UINT64
2.5 FLOAT32 -1.0 FLOAT32
4.25 FLOAT64 -1.0 FLOAT64
";
    assert_dual_match(&source, expected);
}

/// `ABS(-INF)` is `INF`, `NAN` propagates, and `SIGN` keeps the sign of a
/// zero (bnmath.md), for `FLOAT` and `FLOAT32`; tested with `IS`, not by text.
#[test]
fn abs_and_sign_follow_ieee_754_on_both_backends() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET minus_inf AS FLOAT = -INF
    LET nan AS FLOAT = NAN
    LET minus_zero AS FLOAT = -0.0
    LET plus_zero AS FLOAT = 0.0
    LET nan32 AS FLOAT32 = NAN AS FLOAT32
    LET minus_zero32 AS FLOAT32 = -0.0 AS FLOAT32
    IF Math.ABS(minus_inf) IS INF THEN PRINT "abs -inf: inf" ELSE PRINT "abs -inf: wrong"
    IF Math.ABS(nan) IS NAN THEN PRINT "abs nan: nan" ELSE PRINT "abs nan: wrong"
    IF Math.SIGN(nan) IS NAN THEN PRINT "sign nan: nan" ELSE PRINT "sign nan: wrong"
    IF 1.0 / Math.SIGN(minus_zero) IS -INF THEN PRINT "sign -0: -0" ELSE PRINT "sign -0: wrong"
    IF 1.0 / Math.SIGN(plus_zero) IS INF THEN PRINT "sign +0: +0" ELSE PRINT "sign +0: wrong"
    IF Math.SIGN(nan32) IS NAN THEN PRINT "sign nan32: nan" ELSE PRINT "sign nan32: wrong"
    IF 1.0 / Math.SIGN(minus_zero32) IS -INF THEN PRINT "sign -0 f32: -0" ELSE PRINT "sign -0 f32: wrong"
END FUNCTION
"#;
    let expected = "\
abs -inf: inf
abs nan: nan
sign nan: nan
sign -0: -0
sign +0: +0
sign nan32: nan
sign -0 f32: -0
";
    assert_dual_match(source, expected);
}

/// Two-argument `MIN`/`MAX` use normal numeric promotion (0.6.md, "Numeric
/// operands") and return the promoted type; `NAN` propagates and infinities
/// compare in order.
#[test]
fn scalar_min_and_max_promote_on_both_backends() {
    let source = format!(
        "IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n{EVERY_NUMERIC_TYPE}{}",
        r#"    PRINT Math.MIN(i16, i64), TYPEOF(Math.MIN(i16, i64))
    PRINT Math.MAX(b, i8), TYPEOF(Math.MAX(b, i8))
    PRINT Math.MIN(u16, u64), TYPEOF(Math.MIN(u16, u64))
    PRINT Math.MAX(f32, f64), TYPEOF(Math.MAX(f32, f64))
    PRINT Math.MIN(2, 1.5), TYPEOF(Math.MIN(2, 1.5))
    PRINT Math.MIN(3, 9), TYPEOF(Math.MIN(3, 9))
    LET nan AS FLOAT = NAN
    LET one AS FLOAT = 1.0
    LET minus_inf AS FLOAT = -INF
    LET plus_inf AS FLOAT = INF
    IF Math.MIN(nan, one) IS NAN THEN PRINT "min nan: nan" ELSE PRINT "min nan: wrong"
    IF Math.MAX(one, nan) IS NAN THEN PRINT "max nan: nan" ELSE PRINT "max nan: wrong"
    IF Math.MAX(minus_inf, plus_inf) IS INF THEN PRINT "max inf: inf" ELSE PRINT "max inf: wrong"
    IF Math.MIN(minus_inf, plus_inf) IS -INF THEN PRINT "min inf: -inf" ELSE PRINT "min inf: wrong"
END FUNCTION
"#
    );
    let expected = "\
-5000000000 INT64
7 INT16
9 UINT64
-2.5 FLOAT64
1.5 FLOAT64
3 INT32
min nan: nan
max nan: nan
max inf: inf
min inf: -inf
";
    assert_dual_match(&source, expected);
}

/// A signed and an unsigned operand have no promoted type: `TYPE_MISMATCH`
/// before the program runs, on both backends.
#[test]
fn scalar_min_of_a_signed_and_an_unsigned_operand_is_refused_on_both_backends() {
    let dir = TestDir::new("math-min-mismatch").expect("test dir");
    let file = dir.join("main.bn");
    fs::write(
        &file,
        "IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n    LET i16 AS INT16 = -3\n    LET u16 AS UINT16 = 3\n    PRINT Math.MIN(i16, u16)\nEND FUNCTION\n",
    )
    .expect("write source");
    let checked = bni()
        .args(["check", file.to_str().expect("path")])
        .output()
        .expect("run bni check");
    let artifact = dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let built = bnc()
        .arg(&file)
        .arg("-o")
        .arg(&artifact)
        .output()
        .expect("run bnc");
    for (backend, output) in [("bni", &checked), ("bnc", &built)] {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{backend}: {stderr}");
        assert!(stderr.contains("TYPE_MISMATCH"), "{backend}: {stderr}");
    }
    assert!(!artifact.exists(), "bnc wrote no artifact");
}

/// One-argument `MIN`/`MAX` of a vector of every numeric element type return
/// the element type; `NAN` in the data propagates (bnmath.md, "Descriptive
/// statistics"). The empty vector is in `every_bnmath_stop_...`.
#[test]
fn vector_min_and_max_keep_every_element_type_on_both_backends() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET vb AS BYTE[3] = [9, 2, 5]
    LET v8 AS INT8[3] = [-3, 5, 1]
    LET v16 AS INT16[3] = [-300, 200, 7]
    LET v32 AS INTEGER[3] = [10, -5, 20]
    LET v64 AS INT64[3] = [-5000000000, 4, 6000000000]
    LET vu16 AS UINT16[3] = [9, 1, 60000]
    LET vu32 AS UINT32[3] = [7, 4000000000, 3]
    LET vu64 AS UINT64[3] = [12, 0, 5]
    LET vf32 AS FLOAT32[3] = [-2.5 AS FLOAT32, 0.5 AS FLOAT32, 1.5 AS FLOAT32]
    LET vf64 AS FLOAT[3] = [-4.25, 8.5, 0.0]
    PRINT Math.MIN(vb), Math.MAX(vb), TYPEOF(Math.MIN(vb))
    PRINT Math.MIN(v8), Math.MAX(v8), TYPEOF(Math.MIN(v8))
    PRINT Math.MIN(v16), Math.MAX(v16), TYPEOF(Math.MIN(v16))
    PRINT Math.MIN(v32), Math.MAX(v32), TYPEOF(Math.MIN(v32))
    PRINT Math.MIN(v64), Math.MAX(v64), TYPEOF(Math.MIN(v64))
    PRINT Math.MIN(vu16), Math.MAX(vu16), TYPEOF(Math.MIN(vu16))
    PRINT Math.MIN(vu32), Math.MAX(vu32), TYPEOF(Math.MIN(vu32))
    PRINT Math.MIN(vu64), Math.MAX(vu64), TYPEOF(Math.MIN(vu64))
    PRINT Math.MIN(vf32), Math.MAX(vf32), TYPEOF(Math.MIN(vf32))
    PRINT Math.MIN(vf64), Math.MAX(vf64), TYPEOF(Math.MIN(vf64))
    LET with_nan AS FLOAT[2] = [1.0, NAN]
    IF Math.MIN(with_nan) IS NAN THEN PRINT "min nan: nan" ELSE PRINT "min nan: wrong"
    IF Math.MAX(with_nan) IS NAN THEN PRINT "max nan: nan" ELSE PRINT "max nan: wrong"
END FUNCTION
"#;
    let expected = "\
2 9 BYTE
-3 5 INT8
-300 200 INT16
-5 20 INT32
-5000000000 6000000000 INT64
1 60000 UINT16
3 4000000000 UINT32
0 12 UINT64
-2.5 1.5 FLOAT32
-4.25 8.5 FLOAT64
min nan: nan
max nan: nan
";
    assert_dual_match(source, expected);
}

/// A `UINT64` above `2^63` crosses to a typed member as its bits on both
/// backends: `ABS`, `SIGN` and the promoted `MIN`/`MAX` keep the exact value
/// (bnmath.md, "Integer and general numeric functions").
#[test]
fn uint64_above_two_to_the_63_keeps_its_value_on_both_backends() {
    let source = r#"IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET big AS UINT64 = 18446744073709551615
    LET mid AS UINT64 = 9223372036854775808
    LET small AS UINT64 = 5
    LET c AS BYTE = 200
    PRINT Math.ABS(big), TYPEOF(Math.ABS(big))
    PRINT Math.SIGN(big)
    PRINT Math.MIN(big, small), Math.MAX(mid, small)
    PRINT Math.MIN(c, big), TYPEOF(Math.MIN(c, big))
END FUNCTION
"#;
    let expected = "\
18446744073709551615 UINT64
1
5 9223372036854775808
200 UINT64
";
    assert_dual_match(source, expected);
}

/// A float literal past `FLOAT32` beside a `FLOAT32` argument of `MIN` or
/// `MAX` takes `FLOAT32`, so it is a compile-time `TYPE_MISMATCH` on both
/// backends, not a run-time `NUMERIC_OVERFLOW` (0.6.md, "Floating-point
/// literals out of range").
#[test]
fn bnmath_min_max_settle_a_float32_literal_past_its_range() {
    let large = format!("1{}.0", "0".repeat(39));
    for call in [
        format!("Math.MIN(z, {large})"),
        format!("Math.MAX(-{large}, z)"),
    ] {
        let dir = TestDir::new("math-float32-literal").expect("test dir");
        let file = dir.join("main.bn");
        let source = format!(
            "IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n    LET z AS FLOAT32 = 1.0\n    PRINT {call}\nEND FUNCTION\n"
        );
        fs::write(&file, source).expect("write source");
        let checked = bni()
            .args(["check", file.to_str().expect("path")])
            .output()
            .expect("run bni");
        let stderr = String::from_utf8_lossy(&checked.stderr);
        assert!(
            stderr.contains("TYPE_MISMATCH"),
            "bni check {call}: {stderr}"
        );
        let artifact = dir.join("main");
        let built = bnc()
            .args([
                file.to_str().expect("path"),
                "-o",
                artifact.to_str().expect("path"),
            ])
            .output()
            .expect("run bnc");
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(stderr.contains("TYPE_MISMATCH"), "bnc {call}: {stderr}");
    }
}

/// A run-time stop inside a library member written in BN is reported at the
/// program's call, on both backends (error.md; BDFL decision, 2026-11-26).
#[test]
fn a_stop_inside_a_bn_library_body_is_reported_at_the_call() {
    let dir = TestDir::new("math-body-stop").expect("test dir");
    let file = dir.join("main.bn");
    let source = "IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n    LET low AS INT64 = -9223372036854775807 - 1\n    PRINT \"before\"\n    PRINT Math.Gcd(low, 0)\nEND FUNCTION\n";
    fs::write(&file, source).expect("write source");
    let interpreted = bni()
        .args(["run", file.to_str().expect("path")])
        .output()
        .expect("run bni");
    let artifact = dir.join("main");
    let built = bnc()
        .args([
            file.to_str().expect("path"),
            "-o",
            artifact.to_str().expect("path"),
        ])
        .output()
        .expect("run bnc");
    assert!(
        built.status.success(),
        "bnc: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let compiled = Command::new(&artifact).output().expect("run artifact");
    for (backend, output) in [("bni", interpreted), ("bnc", compiled)] {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "before\n",
            "{backend}"
        );
        assert!(stderr.contains("NUMERIC_OVERFLOW"), "{backend}: {stderr}");
        assert!(
            stderr.contains("main.bn:5:"),
            "{backend} reports at the call: {stderr}"
        );
        assert!(
            !stderr.contains("BNMath.bn"),
            "{backend} names no library line: {stderr}"
        );
    }
}

/// A library written in BN only: `Apply` calls the program back, `Fail`
/// stops inside the library. It names the `bn_math` archive because a
/// binding needs one; no native member of it is used.
const PROBE_LIBRARY: &str = "EXPORT FUNCTION Apply(f AS FUNCTION(INTEGER) AS INTEGER) AS INTEGER\n    RETURN f(0)\nEND FUNCTION\n\nEXPORT FUNCTION Fail(z AS INTEGER) AS INTEGER\n    RETURN 1 DIV z\nEND FUNCTION\n";
const PROBE_BINDING: &str = "binding\t1\nabi\t0\narchive\tbn_math\n\nbody\tApply\nbody\tFail\n";

/// Runs `source` against the probe library on both backends and returns
/// each backend's stderr; stdout must be `a`.
fn probe_reports(name: &str, source: &str) -> Vec<(&'static str, String)> {
    let dir = TestDir::new(name).expect("test dir");
    let modules = dir.join("modules");
    fs::create_dir_all(&modules).expect("modules dir");
    fs::write(modules.join("BNProbe.bn"), PROBE_LIBRARY).expect("write library");
    fs::write(modules.join("BNProbe.binding"), PROBE_BINDING).expect("write binding");
    let file = dir.join("main.bn");
    fs::write(&file, source).expect("write source");
    let module_path = modules.to_str().expect("path");
    let interpreted = bni()
        .args([
            "run",
            "--module-path",
            module_path,
            file.to_str().expect("path"),
        ])
        .output()
        .expect("run bni");
    let artifact = dir.join("main");
    let built = bnc()
        .args([
            "--module-path",
            module_path,
            file.to_str().expect("path"),
            "-o",
        ])
        .arg(&artifact)
        .output()
        .expect("run bnc");
    assert!(
        built.status.success(),
        "bnc: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let compiled = Command::new(&artifact).output().expect("run artifact");
    [("bni", interpreted), ("bnc", compiled)]
        .into_iter()
        .map(|(backend, output)| {
            assert_eq!(String::from_utf8_lossy(&output.stdout), "a\n", "{backend}");
            (
                backend,
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        })
        .collect()
}

/// A stop in program code that a library body called back is reported where
/// it happened, not at the program's call into the library (error.md).
#[test]
fn a_stop_in_a_callback_from_a_library_body_is_reported_in_the_callback() {
    let source = "IMPORT BNProbe AS P\n\nFUNCTION Boom(z AS INTEGER) AS INTEGER\n    RETURN 10 DIV z\nEND FUNCTION\n\nFUNCTION Start() AS VOID\n    PRINT \"a\"\n    PRINT P.Apply(Boom)\nEND FUNCTION\n";
    for (backend, stderr) in probe_reports("probe-callback", source) {
        assert!(stderr.contains("DIVISION_BY_ZERO"), "{backend}: {stderr}");
        assert!(
            stderr.contains("main.bn:4:"),
            "{backend} reports in the callback: {stderr}"
        );
    }
}

/// A library body reached through a FUNCTION value reports its stop at the
/// program's call of that value (error.md).
#[test]
fn a_stop_in_a_library_body_called_through_a_function_value_is_reported_at_the_call() {
    let source = "IMPORT BNProbe AS P\n\nFUNCTION Start() AS VOID\n    LET g AS FUNCTION(INTEGER) AS INTEGER = P.Fail\n    PRINT \"a\"\n    PRINT g(0)\nEND FUNCTION\n";
    for (backend, stderr) in probe_reports("probe-value", source) {
        assert!(stderr.contains("DIVISION_BY_ZERO"), "{backend}: {stderr}");
        assert!(
            stderr.contains("main.bn:6:"),
            "{backend} reports at the call: {stderr}"
        );
        assert!(
            !stderr.contains("BNProbe.bn"),
            "{backend} names no library line: {stderr}"
        );
    }
}

/// A callback that calls a library body again: the stop is reported at the
/// callback's call into the library, the innermost program call (error.md).
#[test]
fn a_stop_in_a_library_body_the_callback_calls_is_reported_at_the_callback_call() {
    let source = "IMPORT BNProbe AS P\n\nFUNCTION Boom(z AS INTEGER) AS INTEGER\n    RETURN P.Fail(z)\nEND FUNCTION\n\nFUNCTION Start() AS VOID\n    PRINT \"a\"\n    PRINT P.Apply(Boom)\nEND FUNCTION\n";
    for (backend, stderr) in probe_reports("probe-nested", source) {
        assert!(stderr.contains("DIVISION_BY_ZERO"), "{backend}: {stderr}");
        assert!(
            stderr.contains("main.bn:4:"),
            "{backend} reports at the callback's call: {stderr}"
        );
    }
}
