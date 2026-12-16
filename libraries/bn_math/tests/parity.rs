// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! End-to-end 3-mode parity tests (`bni`, static `bnc`, `bnc --dynamic-libraries`)
//! for `BNMath` on ABI 0 (`binding 2`).

#[allow(dead_code, reason = "shared integration harness")]
mod harness;

use harness::{assert_three_way_parity, assert_three_way_stop, bnstd_root, run_three_modes};

#[test]
fn bnmath_scalars_typed_overloads_stats_and_temporal_match_across_three_modes() {
    let source = r"
IMPORT BNMath AS M

FUNCTION Start() AS VOID
    PRINT M.ABS(-4.5), M.MIN(3.0, 1.5), M.MAX(3.0, 1.5), M.SIGN(-7.0)
    PRINT M.FLOOR(2.9), M.CEIL(2.1), M.TRUNC(-2.9), M.ROUND(2.5, 0), M.ROUND(3.5, 0)
    PRINT M.SQRT(16.0), M.HYPOT(3.0, 4.0), M.FMA(2.0, 3.0, 4.0), M.POW(2.0, 5.0)
    PRINT M.Gcd(48, 18), M.Lcm(12, 18)

    LET i8v AS INT8 = -10
    LET i32v AS INTEGER = -42
    LET i64v AS INT64 = -10000000000
    LET u64v AS UINT64 = 18000000000000000000
    LET f32v AS FLOAT32 = -3.5
    PRINT M.ABS(i8v), M.SIGN(i8v), M.ABS(i32v), M.SIGN(i32v), M.MIN(i32v, 7), M.MAX(i32v, 7)
    PRINT M.ABS(i64v), M.ABS(u64v), M.SIGN(u64v), M.ABS(f32v)

    LET ints AS INTEGER[4] = [10, -3, 25, 4]
    LET bytes AS BYTE[3] = [5, 200, 12]
    LET floats AS FLOAT[4] = [1.0, 2.0, 2.0, 5.0]
    LET other AS FLOAT[4] = [2.0, 4.0, 4.0, 10.0]
    PRINT M.MIN(ints), M.MAX(ints), M.MIN(bytes), M.MAX(bytes)
    PRINT M.MEAN(floats), M.MEDIAN(floats), M.QUARTILE1(floats), M.QUARTILE3(floats)
    PRINT M.RANGE(floats), M.Sum(floats), M.Product(floats), M.Dot(floats, other)
    PRINT M.VARIANCE(floats), M.PVariance(floats), M.Quantile(floats, 0.5)
    PRINT M.Covariance(floats, other), M.Correlation(floats, other)

    LET m1 AS FLOAT OR NA = M.MODE(floats)
    LET unique AS FLOAT[2] = [1.0, 2.0]
    LET m2 AS FLOAT OR NA = M.MODE(unique)
    PRINT m1 IS FLOAT, m2 IS NA

    LET ts AS TIMESTAMP = 86400000 + 3600000 * 5
    LET d AS DATE = M.TODATE(ts)
    LET t AS TIME = M.TOTIME(ts)
    PRINT M.TOHOUR(ts), M.TOWEEKDAY(ts), M.TOTIMESTAMP(d, t) = ts
END FUNCTION
";
    let expected = "\
4.5 1.5 3.0 -1.0
2.0 3.0 -2.0 2.0 4.0
4.0 5.0 10.0 32.0
6 36
10 -1 42 -1 -42 7
10000000000 18000000000000000000 1 3.5
-3 25 5 200
2.5 2.0 1.5 3.5
4.0 10.0 20.0 68.0
3.0 2.25 2.0
6.0 1.0
TRUE TRUE
5 5 TRUE
";
    assert_three_way_parity("math-full", source, expected);
}

#[test]
fn bnmath_stops_match_across_three_modes() {
    assert_three_way_stop(
        "math-stop-overflow",
        "IMPORT BNMath AS M\nFUNCTION Start() AS VOID\n    LET x AS INTEGER = M.Limits.MIN_INT32\n    PRINT M.ABS(x)\nEND FUNCTION\n",
        "NUMERIC_OVERFLOW",
    );
    assert_three_way_stop(
        "math-stop-empty-min",
        "IMPORT BNMath AS M\nFUNCTION Start() AS VOID\n    LET xs AS INTEGER[0] = []\n    PRINT M.MIN(xs)\nEND FUNCTION\n",
        "INDEX_OUT_OF_BOUNDS",
    );
    assert_three_way_stop(
        "math-stop-dot-mismatch",
        "IMPORT BNMath AS M\nFUNCTION Start() AS VOID\n    LET a AS FLOAT[2] = [1.0, 2.0]\n    LET b AS FLOAT[3] = [1.0, 2.0, 3.0]\n    PRINT M.Dot(a, b)\nEND FUNCTION\n",
        "VECTOR_LENGTH_MISMATCH",
    );
    assert_three_way_stop(
        "math-stop-todate-range",
        "IMPORT BNMath AS M\nFUNCTION Start() AS VOID\n    LET ts AS TIMESTAMP = M.Limits.MAX_TIMESTAMP\n    PRINT M.TODATE(ts)\nEND FUNCTION\n",
        "FORMAT_OUT_OF_RANGE",
    );
}

#[test]
fn bnmath_tour_example_matches_across_three_modes() {
    let tour = bnstd_root().join("examples/bnmath_tour.bn");
    let (bni_out, static_out, dyn_out) = run_three_modes("math-tour", &tour);
    for (mode, out) in [
        ("bni", &bni_out),
        ("bnc static", &static_out),
        ("bnc dynamic", &dyn_out),
    ] {
        assert!(
            out.status.success(),
            "bnmath_tour {mode} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            !stdout.contains("FAIL"),
            "bnmath_tour {mode} had FAIL line:\n{stdout}"
        );
    }
    let bni_s = String::from_utf8_lossy(&bni_out.stdout).replace("\r\n", "\n");
    let static_s = String::from_utf8_lossy(&static_out.stdout).replace("\r\n", "\n");
    let dyn_s = String::from_utf8_lossy(&dyn_out.stdout).replace("\r\n", "\n");
    assert_eq!(bni_s, static_s, "bni vs static bnc bnmath_tour stdout");
    assert_eq!(bni_s, dyn_s, "bni vs dynamic bnc bnmath_tour stdout");
}
