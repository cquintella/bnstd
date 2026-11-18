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
    PRINT Math.VAL(" 3.14"), Math.Limits.MAX_INTEGER, Math.MEAN(values), Math.MEDIAN(values), Math.MODE(values), Math.RANGE(values)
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
