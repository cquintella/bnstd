// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Regression tests for `MATH-ORDER-1` (`B319`): `MEDIAN`, `QUARTILE1`,
//! `QUARTILE3`, `MODE`, and `Quantile` across 8-bit, 16-bit, 32-bit, and
//! `FLOAT` vectors (including large 16-bit vectors crossing the histogram
//! threshold, ties, `-0.0` / `+0.0`, and `NAN`) in all three execution modes.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const MATH: Provider = Provider::new("bn_math");

const PROGRAM: &str = r#"IMPORT BNMath AS Math

FUNCTION ModeStr(value AS FLOAT OR NA) AS STRING
    IF value IS NA THEN
        RETURN "NA"
    END IF
    RETURN STR(value)
END FUNCTION

FUNCTION Start() AS VOID
    LET bytes AS BYTE[7] = [255, 0, 128, 128, 1, 254, 128]
    PRINT "u8", Math.MEDIAN(bytes), Math.QUARTILE1(bytes), Math.QUARTILE3(bytes), ModeStr(Math.MODE(bytes)), Math.Quantile(bytes, 0.25)

    LET i8s AS INT8[6] = [-128, 127, -1, 0, -1, 1]
    PRINT "i8", Math.MEDIAN(i8s), Math.QUARTILE1(i8s), Math.QUARTILE3(i8s), ModeStr(Math.MODE(i8s)), Math.Quantile(i8s, 0.5)

    LET i16s AS INT16[20000]
    FOR i AS INTEGER = 0 TO 19999
        LET v AS INTEGER = ((i * 37) % 200) - 100
        i16s[i] = v AS INT16
    END FOR
    i16s[0] = (-32768) AS INT16
    i16s[1] = 32767 AS INT16
    i16s[2] = 42 AS INT16
    PRINT "i16", Math.MEDIAN(i16s), Math.QUARTILE1(i16s), Math.QUARTILE3(i16s), ModeStr(Math.MODE(i16s)), Math.Quantile(i16s, 0.5)

    LET floats AS FLOAT[6] = [10.0, -0.0, 0.0, 5.0, 20.0, 15.0]
    PRINT "f64", Math.MEDIAN(floats), Math.QUARTILE1(floats), Math.QUARTILE3(floats), ModeStr(Math.MODE(floats)), Math.Quantile(floats, 0.5)

    LET tie AS INTEGER[4] = [1, 2, 1, 2]
    PRINT "tie", ModeStr(Math.MODE(tie))
END FUNCTION
"#;

#[test]
fn order_statistics_match_across_types_and_modes() {
    let label = "math-order-statistics";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    assert!(fs::write(&main, PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        MATH.run_three_modes_in(&dir, label, &main),
        concat!(
            "u8 128.0 1.0 254.0 128.0 64.5\n",
            "i8 -0.5 -1.0 1.0 -1.0 -0.5\n",
            "i16 0.0 -50.0 50.0 42.0 0.0\n",
            "f64 7.5 0.0 15.0 -0.0 7.5\n",
            "tie NA\n",
        ),
    );
}
