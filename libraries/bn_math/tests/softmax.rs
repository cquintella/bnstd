// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Softmax` and `LogSumExp` (`bnmath.md`, "Softmax"): values worked out by
//! hand from `ln 2` and `ln 3`, magnitudes whose exponential overflows or is
//! lost, empty vectors and special values.

use bn_provider_test::Provider;

const MATH: Provider = Provider::new("bn_math");

const PROGRAM: &str = r#"IMPORT BNMath AS Math

FUNCTION Near(value AS FLOAT, expected AS FLOAT) AS BOOLEAN
    RETURN Math.ABS(value - expected) <= 0.000000000000001
END FUNCTION

FUNCTION Pair(a AS FLOAT, b AS FLOAT) AS VOID
    LET values AS FLOAT[2] = [a, b]
    LET weights AS POINTER TO FLOAT[] = Math.Softmax(values)
    PRINT weights[0], weights[1], Math.LogSumExp(values)
END FUNCTION

FUNCTION Start() AS VOID
    PRINT "softmax"
    LET high AS FLOAT[2] = [1000.0, 1000.0]
    LET even AS POINTER TO FLOAT[] = Math.Softmax(high)
    PRINT even[0], even[1], LEN(even), high[0]
    // The logarithms of 1, 2 and 3 have the weights 1/6, 2/6 and 3/6.
    LET logs AS FLOAT[3] = [0.0, 0.6931471805599453094, 1.0986122886681096914]
    LET parts AS POINTER TO FLOAT[] = Math.Softmax(logs)
    PRINT Near(parts[0], 1.0 / 6.0), Near(parts[1], 1.0 / 3.0), Near(parts[2], 0.5), Near(Math.Sum(parts), 1.0)

    PRINT "logsumexp"
    LET low AS FLOAT[2] = [-1000.0, -1000.0]
    LET whole AS INTEGER[2] = [0, 0]
    PRINT Math.ABS(Math.LogSumExp(low) + 999.3068528194400547) < 0.000000000001
    PRINT Near(Math.LogSumExp(logs), 1.7917594692280550008), Near(Math.LogSumExp(whole), 0.6931471805599453094)

    PRINT "special"
    LET empty AS FLOAT[0] = []
    PRINT LEN(Math.Softmax(empty)), Math.LogSumExp(empty)
    Pair(-800.0, 800.0)
    Pair(0.0, NAN)
    Pair(0.0, INF)
    Pair(0.0, -INF)
    Pair(-INF, -INF)
    Pair(NAN, INF)
END FUNCTION
"#;

const EXPECTED: &str = "softmax
0.5 0.5 2 1000.0
TRUE TRUE TRUE TRUE
logsumexp
TRUE
TRUE TRUE
special
0 -INF
0.0 1.0 800.0
NAN NAN NAN
NAN NAN INF
1.0 0.0 0.0
NAN NAN -INF
NAN NAN NAN
";

#[test]
fn softmax_has_the_stated_values_in_three_modes() {
    MATH.assert_three_way_parity("softmax", PROGRAM, EXPECTED);
}
