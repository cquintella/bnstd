// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Regression tests for `MATH-SCALE-1` (`B365`): `Correlation` and `Covariance`
//! normalize each axis independently across `bni`, static `bnc`, and
//! `bnc --dynamic-libraries`.

#[allow(dead_code, reason = "shared integration harness")]
mod harness;

use harness::assert_three_way_parity;

const PROGRAM: &str = r"IMPORT BNMath AS Math

FUNCTION Start() AS VOID
    LET tinyScale AS FLOAT = Math.POW(10.0, -200.0)
    LET hugeScale AS FLOAT = Math.POW(10.0, 200.0)
    PRINT tinyScale > 0.0 AND tinyScale < Math.POW(10.0, -100.0), hugeScale > Math.POW(10.0, 100.0)
    LET tiny AS FLOAT[2] = [-tinyScale, tinyScale]
    LET huge AS FLOAT[2] = [-hugeScale, hugeScale]
    LET negHuge AS FLOAT[2] = [hugeScale, -hugeScale]
    LET flatTiny AS FLOAT[2] = [tinyScale, tinyScale]

    // Mixed scale: tiny x, huge y -> correlation 1, covariance 2.
    PRINT Math.Correlation(tiny, huge), Math.Covariance(tiny, huge)
    // Inverse axis order: huge x, tiny y -> correlation 1, covariance 2.
    PRINT Math.Correlation(huge, tiny), Math.Covariance(huge, tiny)
    // Negative correlation across mixed scales -> correlation -1, covariance -2.
    PRINT Math.Correlation(tiny, negHuge), Math.Covariance(tiny, negHuge)
    // Both axes tiny -> correlation 1 (no underflow to NaN).
    PRINT Math.Correlation(tiny, tiny)
    // Constant tiny axis -> correlation NaN, covariance 0.
    PRINT Math.Correlation(flatTiny, huge), Math.Covariance(flatTiny, huge)
END FUNCTION
";

#[test]
fn mixed_scale_correlation_and_covariance_match_across_modes() {
    assert_three_way_parity(
        "math-mixed-scale",
        PROGRAM,
        "TRUE TRUE\n1.0 2.0\n1.0 2.0\n-1.0 -2.0\n1.0\nNAN 0.0\n",
    );
}
