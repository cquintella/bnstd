// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNMath` scalar floating functions accept `FLOAT32` (returning `FLOAT32`
//! for unary and all-`FLOAT32` calls, and `FLOAT` for mixed `FLOAT32`/`FLOAT`
//! calls), round `FMA` once in `FLOAT32`, keep rejecting integers (D-9), and
//! accept `FLOAT32` vectors in every function that takes any numeric vector.

use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

use bn_provider_test::{
    Provider, ScratchDir, assert_outputs, assert_refused_before_running, bnc_bin, bni_bin,
    bnstd_root,
};

const MATH: Provider = Provider::new("bn_math");

#[test]
fn every_exported_scalar_float_function_has_a_float32_typed_member() {
    let source =
        fs::read_to_string(bnstd_root().join("modules/bn/BNMath.bn")).expect("read BNMath.bn");
    let mut exported_scalar_floats = BTreeSet::new();
    let mut float32_members = BTreeSet::new();

    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("EXPORT FUNCTION ")
            && let Some((name, after_name)) = rest.split_once('(')
            && let Some((params, ret)) = after_name.split_once(')')
        {
            let ret = ret.trim();
            if ret != "AS FLOAT" {
                continue;
            }
            let param_types: Vec<&str> = params
                .split(',')
                .filter_map(|p| p.split_once(" AS ").map(|(_, t)| t.trim()))
                .collect();
            if !param_types.is_empty()
                && param_types[0] == "FLOAT"
                && param_types
                    .iter()
                    .all(|t| matches!(*t, "FLOAT" | "INTEGER"))
            {
                exported_scalar_floats.insert(name.trim().to_owned());
            }
        } else if let Some(rest) = trimmed.strip_prefix("FUNCTION ")
            && let Some((name, _)) = rest.split_once('(')
            && let Some(public) = name.trim().strip_suffix("_FLOAT32")
        {
            float32_members.insert(public.to_owned());
        }
    }

    assert!(
        !exported_scalar_floats.is_empty(),
        "parsed exported scalar FLOAT functions from BNMath.bn"
    );
    let missing: Vec<_> = exported_scalar_floats
        .difference(&float32_members)
        .cloned()
        .collect();
    assert!(
        missing.is_empty(),
        "BNMath.bn is missing _FLOAT32 typed members for: {missing:?}"
    );
}

#[test]
fn scalar_float32_and_mixed_float_functions_work_in_the_three_modes() {
    let label = "math-float32-scalars";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    let program = r"IMPORT BNMath AS Math

FUNCTION Start() AS VOID
    LET a AS FLOAT32 = 1.5
    LET b AS FLOAT32 = 2.0
    LET c AS FLOAT32 = 0.25
    LET half AS FLOAT32 = 0.5
    LET zero AS FLOAT = 0.0
    LET big AS FLOAT = 4.0

    // Unary FLOAT32 -> FLOAT32
    LET rAbs AS FLOAT32 = Math.ABS(-a)
    LET rSign AS FLOAT32 = Math.SIGN(-a)
    LET rFloor AS FLOAT32 = Math.FLOOR(a)
    LET rCeil AS FLOAT32 = Math.CEIL(a)
    LET rTrunc AS FLOAT32 = Math.TRUNC(-a)
    LET rRound AS FLOAT32 = Math.ROUND(1.25 AS FLOAT32, 1)
    LET rExp AS FLOAT32 = Math.EXP(0.0 AS FLOAT32)
    LET rLog AS FLOAT32 = Math.LOG(1.0 AS FLOAT32)
    LET rLog10 AS FLOAT32 = Math.LOG10(100.0 AS FLOAT32)
    LET rLog2 AS FLOAT32 = Math.LOG2(8.0 AS FLOAT32)
    LET rSin AS FLOAT32 = Math.SIN(0.0 AS FLOAT32)
    LET rCos AS FLOAT32 = Math.COS(0.0 AS FLOAT32)
    LET rTan AS FLOAT32 = Math.TAN(0.0 AS FLOAT32)
    LET rAsin AS FLOAT32 = Math.ASIN(0.0 AS FLOAT32)
    LET rAcos AS FLOAT32 = Math.ACOS(1.0 AS FLOAT32)
    LET rAtan AS FLOAT32 = Math.ATAN(0.0 AS FLOAT32)
    LET rSqrt AS FLOAT32 = Math.SQRT(9.0 AS FLOAT32)
    LET rDeg AS FLOAT32 = Math.DegreeToRad(0.0 AS FLOAT32)
    LET rRad AS FLOAT32 = Math.RadToDegree(0.0 AS FLOAT32)
    LET rTanh AS FLOAT32 = Math.Tanh(0.0 AS FLOAT32)
    LET rSig AS FLOAT32 = Math.Sigmoid(0.0 AS FLOAT32)
    LET rErf AS FLOAT32 = Math.Erf(0.0 AS FLOAT32)
    LET rGelu AS FLOAT32 = Math.Gelu(0.0 AS FLOAT32)

    PRINT rAbs, rSign, rFloor, rCeil, rTrunc, rRound
    PRINT rExp, rLog, rLog10, rLog2, rSin, rCos, rTan
    PRINT rAsin, rAcos, rAtan, rSqrt, rDeg, rRad
    PRINT rTanh, rSig, rErf, rGelu

    // Binary & ternary FLOAT32 -> FLOAT32
    LET rMin AS FLOAT32 = Math.MIN(a, b)
    LET rMax AS FLOAT32 = Math.MAX(a, b)
    LET rPow AS FLOAT32 = Math.POW(b, 3.0 AS FLOAT32)
    LET rAtan2 AS FLOAT32 = Math.ATAN2(0.0 AS FLOAT32, 1.0 AS FLOAT32)
    LET rHypot AS FLOAT32 = Math.HYPOT(3.0 AS FLOAT32, 4.0 AS FLOAT32)
    LET rFma AS FLOAT32 = Math.FMA(a, b, c)
    LET rSt AS FLOAT32 = Math.StudentT(0.0 AS FLOAT32, 10.0 AS FLOAT32)
    LET rStP AS FLOAT32 = Math.StudentTPvalue(0.0 AS FLOAT32, 10.0 AS FLOAT32)
    LET rStQ AS FLOAT32 = Math.StudentTQuantile(half, 10.0 AS FLOAT32)

    PRINT rMin, rMax, rPow, rAtan2, rHypot, rFma
    PRINT rSt, rStP, rStQ

    // Float literal beside FLOAT32 adopts FLOAT32 (0.7.md)
    LET rAtan2Lit AS FLOAT32 = Math.ATAN2(0.0, b)

    // Mixed FLOAT32 and FLOAT -> FLOAT (both orders)
    LET mPow1 AS FLOAT = Math.POW(b, big)
    LET mPow2 AS FLOAT = Math.POW(big, b)
    LET mAtan1 AS FLOAT = Math.ATAN2(0.0 AS FLOAT32, big)
    LET mAtan2 AS FLOAT = Math.ATAN2(zero, b)
    LET mHyp1 AS FLOAT = Math.HYPOT(3.0 AS FLOAT32, big)
    LET mHyp2 AS FLOAT = Math.HYPOT(big, 3.0 AS FLOAT32)
    LET mFma1 AS FLOAT = Math.FMA(a, big, c)
    LET mFma2 AS FLOAT = Math.FMA(big, a, b)
    LET mFma3 AS FLOAT = Math.FMA(a, b, big)
    LET mSt1 AS FLOAT = Math.StudentT(0.0 AS FLOAT32, big)
    LET mSt2 AS FLOAT = Math.StudentT(zero, b)
    LET mStP1 AS FLOAT = Math.StudentTPvalue(0.0 AS FLOAT32, big)
    LET mStQ1 AS FLOAT = Math.StudentTQuantile(half, big)

    PRINT rAtan2Lit, mPow1, mPow2, mAtan1, mAtan2, mHyp1, mHyp2
    PRINT mFma1, mFma2, mFma3, mSt1, mSt2, mStP1, mStQ1
END FUNCTION
";
    fs::write(&main, program).expect("write main.bn");
    let expected = "\
1.5 -1.0 1.0 2.0 -1.0 1.2
1.0 0.0 2.0 3.0 0.0 1.0 0.0
0.0 0.0 0.0 3.0 0.0 0.0
0.0 0.5 0.0 0.0
1.5 2.0 8.0 0.0 5.0 3.25
0.5 1.0 0.0
0.0 16.0 16.0 0.0 0.0 5.0 5.0
6.25 8.0 7.0 0.5 0.5 1.0 0.0
";
    assert_outputs(label, MATH.run_three_modes_in(&dir, label, &main), expected);
}

#[test]
fn fma_float32_rounds_once_not_twice() {
    // Witness: a = 2^-8 * (1 - 2^-15), b = 2^-8 * (1 + 2^-15), c = 256 + 2^-15.
    // Exact a*b + c = 256 + 2^-15 + 2^-16 - 2^-46, strictly below f32 halfway.
    // f64::mul_add rounds up to 256 + 2^-15 + 2^-16, then f32 ties-to-even up
    // to 256 + 2^-14 (double rounding). Single-rounded f32::mul_add gives c.
    let a = f32::from_bits(0x3b7f_ff00);
    let b = f32::from_bits(0x3b80_0080);
    let c = f32::from_bits(0x4380_0001);
    assert_eq!(
        a.mul_add(b, c).to_bits(),
        c.to_bits(),
        "single-rounded f32 fma equals c"
    );
    #[allow(
        clippy::cast_possible_truncation,
        reason = "proving double rounding differs"
    )]
    let double_rounded = f64::from(a).mul_add(f64::from(b), f64::from(c)) as f32;
    assert_ne!(
        double_rounded.to_bits(),
        c.to_bits(),
        "f64 fma then f32 cast double-rounds"
    );

    let label = "math-float32-fma-single-rounding";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    let program = format!(
        "IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n    LET a AS FLOAT32 = {a:.17}\n    LET b AS FLOAT32 = {b:.17}\n    LET c AS FLOAT32 = {c:.17}\n    LET r AS FLOAT32 = Math.FMA(a, b, c)\n    PRINT r = c\nEND FUNCTION\n"
    );
    fs::write(&main, program).expect("write main.bn");
    assert_outputs(label, MATH.run_three_modes_in(&dir, label, &main), "TRUE\n");
}

#[test]
fn integer_arguments_to_float_functions_stay_refused() {
    for (name, call) in [
        ("student_t_ints", "Math.StudentT(2, 10)"),
        ("student_t_mixed_int", "Math.StudentT(2.0 AS FLOAT32, 10)"),
        ("sqrt_int", "Math.SQRT(4)"),
        ("pow_ints", "Math.POW(2, 3)"),
        ("fma_ints", "Math.FMA(1, 2, 3)"),
        ("round_int_value", "Math.ROUND(5, 1)"),
    ] {
        let program = format!(
            "IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n    PRINT {call}\nEND FUNCTION\n"
        );
        assert_refused_before_running(
            &format!("math-float32-rejects-{name}"),
            &program,
            "TYPE_MISMATCH",
        );
    }
}

#[test]
fn float32_vectors_work_in_every_any_numeric_vector_function() {
    let label = "math-float32-vectors";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    let program = r"IMPORT BNMath AS Math

FUNCTION Start() AS VOID
    LET v AS FLOAT32[4] = [1.0, 2.0, 2.0, 3.0]
    LET w AS FLOAT32[4] = [2.0, 4.0, 4.0, 6.0]
    LET rMin AS FLOAT32 = Math.MIN(v)
    LET rMax AS FLOAT32 = Math.MAX(v)
    LET rMode AS FLOAT OR NA = Math.MODE(v)
    PRINT rMin, rMax
    PRINT Math.MEAN(v), Math.MEDIAN(v), Math.QUARTILE1(v), Math.QUARTILE3(v), rMode
    PRINT Math.RANGE(v), Math.Sum(v), Math.Product(v), Math.Dot(v, w)
    PRINT Math.PVariance(v), Math.PStdev(v), Math.VARIANCE(v) > 0.0, Math.STDEV(v) > 0.0
    PRINT Math.Skewness(v), Math.PSkewness(v), Math.Kurtosis(v) < 0.0, Math.PKurtosis(v) < 0.0
    PRINT Math.Quantile(v, 0.5), Math.Covariance(v, w) > 0.0, Math.Correlation(v, w) > 0.99
    PRINT Math.Norm(v) > 4.0, Math.CosineSimilarity(v, w) > 0.99, Math.EuclideanDistance(v, w) > 4.0
    PRINT Math.LogSumExp(v) > 3.0
END FUNCTION
";
    fs::write(&main, program).expect("write main.bn");
    let expected = "\
1.0 3.0
2.0 2.0 1.5 2.5 2.0
2.0 8.0 12.0 36.0
0.5 0.7071067811865476 TRUE TRUE
0.0 0.0 FALSE TRUE
2.0 TRUE TRUE
TRUE TRUE TRUE
TRUE
";
    assert_outputs(label, MATH.run_three_modes_in(&dir, label, &main), expected);
}

#[test]
fn invalid_later_argument_with_float32_first_blames_the_invalid_argument() {
    let modules = bnstd_root().join("modules/bn");
    for (name, call, must_contain, must_not_contain) in [
        (
            "round_string_digits",
            r#"Math.ROUND(1.25 AS FLOAT32, "bad")"#,
            &["TYPE_MISMATCH", "INT32", "STRING"][..],
            &["found FLOAT32"][..],
        ),
        (
            "round_overflow_digits",
            "Math.ROUND(1.25 AS FLOAT32, 3000000000)",
            &["TYPE_MISMATCH", "INT32", "3000000000"][..],
            &["found FLOAT32"][..],
        ),
        (
            "student_t_second_int",
            "Math.StudentT(2.0 AS FLOAT32, 10)",
            &["TYPE_MISMATCH", "FLOAT64", "10"][..],
            &["found FLOAT32"][..],
        ),
    ] {
        let label = format!("math-float32-diag-{name}");
        let dir = ScratchDir::new(&label);
        let main = dir.join("main.bn");
        let program = format!(
            "IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n    PRINT {call}\nEND FUNCTION\n"
        );
        fs::write(&main, program).expect("write main.bn");
        let artifact = dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
        let checked = Command::new(bni_bin())
            .args(["check", "--module-path"])
            .arg(&modules)
            .arg(&main)
            .output()
            .expect("bni check");
        let built = Command::new(bnc_bin())
            .arg("--module-path")
            .arg(&modules)
            .arg(&main)
            .arg("-o")
            .arg(&artifact)
            .output()
            .expect("bnc");
        for (tool, output) in [("bni check", &checked), ("bnc", &built)] {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{label} {tool}: {stderr}");
            for needle in must_contain {
                assert!(
                    stderr.contains(needle),
                    "{label} {tool} expected {needle:?} in:\n{stderr}"
                );
            }
            for forbidden in must_not_contain {
                assert!(
                    !stderr.contains(forbidden),
                    "{label} {tool} must not blame first FLOAT32 arg ({forbidden:?}):\n{stderr}"
                );
            }
        }
    }
}

#[test]
fn round_float32_preserves_ties_zero_sign_and_large_integers() {
    let label = "math-float32-round-edges";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    let program = r"IMPORT BNMath AS Math

FUNCTION Start() AS VOID
    LET twoHalf AS FLOAT32 = 2.5
    LET threeHalf AS FLOAT32 = 3.5
    LET large AS FLOAT32 = 100000000.0
    LET one AS FLOAT32 = 1.0
    LET negZero AS FLOAT32 = -0.0

    LET r1 AS FLOAT32 = Math.ROUND(twoHalf, 0)
    LET r2 AS FLOAT32 = Math.ROUND(threeHalf, 0)
    LET r3 AS FLOAT32 = Math.ROUND(large, 250)
    LET r4 AS FLOAT32 = Math.ROUND(one, 310)
    LET r5 AS FLOAT32 = Math.ROUND(negZero, 2)
    PRINT r1, r2, r3 = large, r4 = one, (1.0 / (r5 AS FLOAT)) = -INF
END FUNCTION
";
    fs::write(&main, program).expect("write main.bn");
    assert_outputs(
        label,
        MATH.run_three_modes_in(&dir, label, &main),
        "2.0 4.0 TRUE TRUE TRUE\n",
    );
}

#[test]
fn deeply_nested_float_calls_analyze_linearly() {
    let label = "math-float-deep-nesting";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    let mut expr = String::from("0.0");
    for _ in 0..35 {
        expr = format!("Math.SIN({expr})");
    }
    let program = format!(
        "IMPORT BNMath AS Math\n\nFUNCTION Start() AS VOID\n    PRINT {expr}\nEND FUNCTION\n"
    );
    fs::write(&main, program).expect("write main.bn");
    assert_outputs(label, MATH.run_three_modes_in(&dir, label, &main), "0.0\n");
}
