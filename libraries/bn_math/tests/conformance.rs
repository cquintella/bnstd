// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bnmath.md` conformance programs on the three execution modes (`bni`,
//! static `bnc`, `bnc --dynamic-libraries`): every numeric type of the
//! polymorphic members, IEEE 754 edges, promotion and its refusals, the
//! pure-BN members, and every declared stop at its call site.

#[allow(dead_code, reason = "shared integration harness")]
mod harness;

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::process::{Command, Output, Stdio};

use harness::{
    ScratchDir, assert_three_way_parity, bnc_bin, bni_bin, bnstd_root, ensure_bn_math_built,
    run_three_modes, stage_dynamic_root,
};

#[test]
fn conversion_constants_and_statistics() {
    assert_three_way_parity(
        "conf-stats",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET values AS INTEGER[4] = [1, 2, 2, 5]
    PRINT VAL(\" 3.14\"), Math.Limits.MAX_INTEGER, Math.MEAN(values), Math.MEDIAN(values), Math.MODE(values), Math.RANGE(values)
END FUNCTION
",
        "3.14 2147483647 2.5 2.0 2.0 4.0\n",
    );
}

#[test]
fn vector_min_max_and_mode_na() {
    assert_three_way_parity(
        "conf-mode",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET int_vals AS INTEGER[4] = [10, -5, 20, 3]
    PRINT Math.MIN(int_vals), Math.MAX(int_vals)
    LET tie_vals AS FLOAT[4] = [1.0, 1.0, 2.0, 2.0]
    PRINT Math.MODE(tie_vals)
    LET empty_vals AS FLOAT[0] = []
    PRINT Math.MODE(empty_vals)
END FUNCTION
",
        "-5 20\nNA\nNA\n",
    );
}

#[test]
fn pure_bn_divisors_gcd_and_lcm() {
    assert_three_way_parity(
        "conf-gcd",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    PRINT Math.Gcd(12, 18), Math.Gcd(-12, 18), Math.Gcd(12, -18), Math.Gcd(-12, -18)
    PRINT Math.Gcd(17, 19), Math.Gcd(0, 5), Math.Gcd(5, 0), Math.Gcd(0, 0)
    PRINT Math.Lcm(12, 18), Math.Lcm(-12, 18), Math.Lcm(17, 19), Math.Lcm(0, 5), Math.Lcm(5, 0)
END FUNCTION
",
        "6 6 6 6\n1 5 5 0\n36 36 323 0 0\n",
    );
}

#[test]
fn pure_bn_angles() {
    assert_three_way_parity(
        "conf-angles",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    PRINT Math.Pi
    PRINT Math.DegreeToRad(180.0), Math.DegreeToRad(90.0)
    PRINT Math.RadToDegree(Math.Pi), Math.RadToDegree(0.0)
END FUNCTION
",
        "3.141592653589793\n3.141592653589793 1.5707963267948966\n180.0 0.0\n",
    );
}

#[test]
fn algebraic_reductions_and_dot() {
    assert_three_way_parity(
        "conf-algebra",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET vals AS FLOAT[4] = [1.0, 2.0, 3.0, 4.0]
    PRINT Math.Sum(vals), Math.Product(vals)
    LET x AS FLOAT[3] = [1.0, 2.0, 3.0]
    LET y AS FLOAT[3] = [4.0, 5.0, 6.0]
    PRINT Math.Dot(x, y)
END FUNCTION
",
        "10.0 24.0\n32.0\n",
    );
}

#[test]
fn scalars_and_rounding() {
    assert_three_way_parity(
        "conf-scalars",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    PRINT Math.ABS(-42.5), Math.SIGN(-10.0), Math.SIGN(10.0), Math.SIGN(0.0)
    PRINT Math.FLOOR(3.7), Math.CEIL(3.2), Math.TRUNC(3.7), Math.ROUND(3.55, 1)
    PRINT Math.SQRT(16.0), Math.HYPOT(3.0, 4.0), Math.POW(2.0, 3.0)
END FUNCTION
",
        "42.5 -1.0 1.0 0.0\n3.0 4.0 3.0 3.6\n4.0 5.0 8.0\n",
    );
}

#[test]
fn student_t_and_temporal() {
    assert_three_way_parity(
        "conf-student",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    PRINT Math.StudentT(0.0, 5.0)
    PRINT Math.TOHOUR((3600000 * 5) AS TIMESTAMP)
    PRINT Math.TOWEEKDAY(0 AS TIMESTAMP)
END FUNCTION
",
        "0.5\n5\n4\n",
    );
}

/// One `BNMath` member whose contract stops the program: the declarations
/// that set it up, the call, and the run-time diagnostic.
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
        name: "max-of-empty-uint64",
        declarations: &["LET v AS UINT64[0] = []"],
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
    Stop {
        name: "gcd-body-overflow",
        declarations: &["LET low AS INT64 = -9223372036854775807 - 1"],
        call: "Math.Gcd(low, 0)",
        code: "NUMERIC_OVERFLOW",
    },
];

/// The program of `stop` and the `line:column` of its call: line 4 is the
/// first declaration, then `PRINT "before"`, then `PRINT <call>` (column 11).
fn stop_program(stop: &Stop) -> (String, String) {
    let mut source = String::from("IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n");
    for declaration in stop.declarations {
        source.push_str("    ");
        source.push_str(declaration);
        source.push('\n');
    }
    source.push_str("    PRINT \"before\"\n    PRINT ");
    source.push_str(stop.call);
    source.push_str("\n    PRINT \"after\"\nEND FUNCTION\n");
    let line = 5 + stop.declarations.len();
    (source, format!("main.bn:{line}:11"))
}

/// Every stop exits 1 in each mode with the output printed before it intact
/// and nothing after it, names its diagnostic and the program's call site
/// (never a `BNMath.bn` line), and prints the same diagnostic in each mode.
#[test]
fn every_stop_reports_its_call_site_in_all_three_modes() {
    let mut failures = Vec::new();
    for stop in STOPS {
        let dir = ScratchDir::new(&format!("conf-stop-{}", stop.name));
        let (source, site) = stop_program(stop);
        let file = dir.join("main.bn");
        assert!(fs::write(&file, source).is_ok(), "write main.bn");
        let (bni_out, static_out, dyn_out) = run_three_modes(stop.name, &file);
        let outcomes = [
            ("bni", bni_out),
            ("bnc static", static_out),
            ("bnc dynamic", dyn_out),
        ];
        let mut stderrs = Vec::new();
        for (mode, out) in &outcomes {
            let label = format!("{} on {mode}", stop.name);
            let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
            let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
            if out.status.code() != Some(1) {
                failures.push(format!(
                    "{label}: exit {:?}, stderr {stderr:?}",
                    out.status.code()
                ));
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
            if stderr.contains("BNMath.bn") {
                failures.push(format!("{label}: names a library line: {stderr:?}"));
            }
            stderrs.push(stderr);
        }
        if stderrs.iter().any(|stderr| *stderr != stderrs[0]) {
            failures.push(format!(
                "{}: the modes print different diagnostics:\n{}",
                stop.name,
                stderrs.join("\n---\n")
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A stop inside the library never ends the host: `bni eval --format json`
/// hosts the program in-process and still answers with its JSON result, the
/// diagnostic at the call and the output printed before it.
#[test]
fn a_stop_leaves_the_hosting_session_running() {
    let (_static_lib, shared_lib) = ensure_bn_math_built();
    let dir = ScratchDir::new("conf-eval");
    let (config, _dest) = stage_dynamic_root(&dir, &shared_lib);
    for stop in STOPS {
        let mut source = String::from("IMPORT BNMath AS Math\n");
        for declaration in stop.declarations {
            source.push_str(declaration);
            source.push('\n');
        }
        source.push_str("PRINT \"before\"\nPRINT ");
        source.push_str(stop.call);
        source.push('\n');
        let line = 3 + stop.declarations.len();
        let output = eval_json(&dir, &config, &source);
        let json = String::from_utf8_lossy(&output.stdout);
        for expected in [
            "\"ok\":false".to_owned(),
            "\"stdout\":\"before\\n\"".to_owned(),
            format!("\"code\":\"{}\"", stop.code),
            format!("\"start\":{{\"column\":7,\"line\":{line},"),
        ] {
            assert!(
                json.contains(&expected),
                "{}: no {expected} in the host's answer {json:?}, stderr {:?}",
                stop.name,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

fn eval_json(dir: &ScratchDir, config: &std::path::Path, source: &str) -> Output {
    let spawned = Command::new(bni_bin())
        .current_dir(dir.path())
        .env("BN_HOST_CONFIG", config)
        .env_remove("BN_LIBRARY_PATH")
        .args(["eval", "--stdin", "--format", "json", "--module-path"])
        .arg(bnstd_root().join("modules/bn"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(mut child) = spawned else {
        unreachable!("spawn bni eval");
    };
    if let Some(mut input) = child.stdin.take() {
        assert!(
            input.write_all(source.as_bytes()).is_ok(),
            "write bni eval stdin"
        );
    }
    child
        .wait_with_output()
        .unwrap_or_else(|error| unreachable!("bni eval: {error}"))
}

/// One value of every numeric type, for the polymorphic `BNMath` forms
/// (`bnmath.md`, "Integer and general numeric functions").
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

/// `ABS` and `SIGN` take any numeric type and return the same type.
#[test]
fn abs_and_sign_keep_every_numeric_type() {
    let mut source =
        format!("IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n{EVERY_NUMERIC_TYPE}");
    for name in [
        "b", "i8", "i16", "i32", "i64", "u16", "u32", "u64", "f32", "f64",
    ] {
        writeln!(
            source,
            "    PRINT Math.ABS({name}), TYPEOF(Math.ABS({name})), Math.SIGN({name}), TYPEOF(Math.SIGN({name}))"
        )
        .expect("write to a String");
    }
    source.push_str("END FUNCTION\n");
    assert_three_way_parity(
        "conf-abs-types",
        &source,
        "\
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
",
    );
}

/// `ABS(-INF)` is `INF`, `NAN` propagates, and `SIGN` keeps the sign of a
/// zero, for `FLOAT` and `FLOAT32`; tested with `IS`, not by text.
#[test]
fn abs_and_sign_follow_ieee_754() {
    assert_three_way_parity(
        "conf-ieee",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET minus_inf AS FLOAT = -INF
    LET nan AS FLOAT = NAN
    LET minus_zero AS FLOAT = -0.0
    LET plus_zero AS FLOAT = 0.0
    LET nan32 AS FLOAT32 = NAN AS FLOAT32
    LET minus_zero32 AS FLOAT32 = -0.0 AS FLOAT32
    IF Math.ABS(minus_inf) IS INF THEN PRINT \"abs -inf: inf\" ELSE PRINT \"abs -inf: wrong\"
    IF Math.ABS(nan) IS NAN THEN PRINT \"abs nan: nan\" ELSE PRINT \"abs nan: wrong\"
    IF Math.SIGN(nan) IS NAN THEN PRINT \"sign nan: nan\" ELSE PRINT \"sign nan: wrong\"
    IF 1.0 / Math.SIGN(minus_zero) IS -INF THEN PRINT \"sign -0: -0\" ELSE PRINT \"sign -0: wrong\"
    IF 1.0 / Math.SIGN(plus_zero) IS INF THEN PRINT \"sign +0: +0\" ELSE PRINT \"sign +0: wrong\"
    IF Math.SIGN(nan32) IS NAN THEN PRINT \"sign nan32: nan\" ELSE PRINT \"sign nan32: wrong\"
    IF 1.0 / Math.SIGN(minus_zero32) IS -INF THEN PRINT \"sign -0 f32: -0\" ELSE PRINT \"sign -0 f32: wrong\"
END FUNCTION
",
        "\
abs -inf: inf
abs nan: nan
sign nan: nan
sign -0: -0
sign +0: +0
sign nan32: nan
sign -0 f32: -0
",
    );
}

/// Two-argument `MIN`/`MAX` use normal numeric promotion and return the
/// promoted type; `NAN` propagates and infinities compare in order.
#[test]
fn scalar_min_and_max_promote() {
    let source = format!(
        "IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n{EVERY_NUMERIC_TYPE}{}",
        "    PRINT i32, u32
    PRINT Math.MIN(i16, i64), TYPEOF(Math.MIN(i16, i64))
    PRINT Math.MAX(b, i8), TYPEOF(Math.MAX(b, i8))
    PRINT Math.MIN(u16, u64), TYPEOF(Math.MIN(u16, u64))
    PRINT Math.MAX(f32, f64), TYPEOF(Math.MAX(f32, f64))
    PRINT Math.MIN(2, 1.5), TYPEOF(Math.MIN(2, 1.5))
    PRINT Math.MIN(3, 9), TYPEOF(Math.MIN(3, 9))
    LET nan AS FLOAT = NAN
    LET one AS FLOAT = 1.0
    LET minus_inf AS FLOAT = -INF
    LET plus_inf AS FLOAT = INF
    IF Math.MIN(nan, one) IS NAN THEN PRINT \"min nan: nan\" ELSE PRINT \"min nan: wrong\"
    IF Math.MAX(one, nan) IS NAN THEN PRINT \"max nan: nan\" ELSE PRINT \"max nan: wrong\"
    IF Math.MAX(minus_inf, plus_inf) IS INF THEN PRINT \"max inf: inf\" ELSE PRINT \"max inf: wrong\"
    IF Math.MIN(minus_inf, plus_inf) IS -INF THEN PRINT \"min inf: -inf\" ELSE PRINT \"min inf: wrong\"
END FUNCTION
"
    );
    assert_three_way_parity(
        "conf-promote",
        &source,
        "\
-70000 0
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
",
    );
}

/// One-argument `MIN`/`MAX` of a vector of every numeric element type return
/// the element type; `NAN` in the data propagates.
#[test]
fn vector_min_and_max_keep_every_element_type() {
    assert_three_way_parity(
        "conf-vector-types",
        "IMPORT BNMath AS Math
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
    IF Math.MIN(with_nan) IS NAN THEN PRINT \"min nan: nan\" ELSE PRINT \"min nan: wrong\"
    IF Math.MAX(with_nan) IS NAN THEN PRINT \"max nan: nan\" ELSE PRINT \"max nan: wrong\"
END FUNCTION
",
        "\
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
",
    );
}

/// A `UINT64` above `2^63` crosses to a typed member as its bits: `ABS`,
/// `SIGN`, the promoted `MIN`/`MAX` and the vector forms keep the exact value.
#[test]
fn uint64_above_two_to_the_63_keeps_its_value() {
    assert_three_way_parity(
        "conf-uint64",
        "IMPORT BNMath AS Math
FUNCTION Start() AS VOID
    LET big AS UINT64 = 18446744073709551615
    LET mid AS UINT64 = 9223372036854775808
    LET small AS UINT64 = 5
    LET c AS BYTE = 200
    PRINT Math.ABS(big), TYPEOF(Math.ABS(big))
    PRINT Math.SIGN(big)
    PRINT Math.MIN(big, small), Math.MAX(mid, small)
    PRINT Math.MIN(c, big), TYPEOF(Math.MIN(c, big))
    LET wide AS UINT64[3] = [9223372036854775808, 18446744073709551615, 1]
    PRINT Math.MIN(wide), Math.MAX(wide)
END FUNCTION
",
        "\
18446744073709551615 UINT64
1
5 9223372036854775808
200 UINT64
1 18446744073709551615
",
    );
}

/// `bni check` and `bnc` of `source` both refuse it with `TYPE_MISMATCH`
/// before it runs, and `bnc` writes no artifact.
fn assert_refused_before_running(label: &str, source: &str) {
    let dir = ScratchDir::new(label);
    let file = dir.join("main.bn");
    assert!(fs::write(&file, source).is_ok(), "write main.bn");
    let modules = bnstd_root().join("modules/bn");
    let checked = Command::new(bni_bin())
        .arg("check")
        .arg("--module-path")
        .arg(&modules)
        .arg(&file)
        .output()
        .unwrap_or_else(|error| unreachable!("bni check: {error}"));
    let artifact = dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let built = Command::new(bnc_bin())
        .arg("--module-path")
        .arg(&modules)
        .arg(&file)
        .arg("-o")
        .arg(&artifact)
        .output()
        .unwrap_or_else(|error| unreachable!("bnc: {error}"));
    for (tool, output) in [("bni check", &checked), ("bnc", &built)] {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{label} {tool}: {stderr}");
        assert!(stderr.contains("TYPE_MISMATCH"), "{label} {tool}: {stderr}");
    }
    assert!(!artifact.exists(), "{label}: bnc wrote no artifact");
}

/// A signed and an unsigned operand have no promoted type.
#[test]
fn scalar_min_of_a_signed_and_an_unsigned_operand_is_refused() {
    assert_refused_before_running(
        "conf-min-mismatch",
        "IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n    LET i16 AS INT16 = -3\n    LET u16 AS UINT16 = 3\n    PRINT Math.MIN(i16, u16)\nEND FUNCTION\n",
    );
}

/// A float literal past `FLOAT32` beside a `FLOAT32` argument of `MIN` or
/// `MAX` takes `FLOAT32`: a compile-time `TYPE_MISMATCH`, not a run-time
/// `NUMERIC_OVERFLOW`.
#[test]
fn min_max_settle_a_float32_literal_past_its_range() {
    let large = format!("1{}.0", "0".repeat(39));
    for (label, call) in [
        ("conf-f32-min", format!("Math.MIN(z, {large})")),
        ("conf-f32-max", format!("Math.MAX(-{large}, z)")),
    ] {
        assert_refused_before_running(
            label,
            &format!(
                "IMPORT BNMath AS Math\nFUNCTION Start() AS VOID\n    LET z AS FLOAT32 = 1.0\n    PRINT {call}\nEND FUNCTION\n"
            ),
        );
    }
}
