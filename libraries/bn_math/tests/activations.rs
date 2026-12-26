// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Tanh`, `Sigmoid`, `Erf` and `Gelu` (`bnmath.md`, "Activation
//! functions") against values computed with 60 digits, at the ends of the
//! `FLOAT` range, and against the derivative of `Tanh`.

use bn_provider_test::Provider;

const MATH: Provider = Provider::new("bn_math");

const PROGRAM: &str = r#"IMPORT BNMath AS Math

FUNCTION Near(value AS FLOAT, expected AS FLOAT) AS BOOLEAN
    RETURN Math.ABS(value - expected) <= 0.000000000000001
END FUNCTION

FUNCTION Hyperbolic(x AS FLOAT) AS FLOAT
    RETURN Math.Tanh(x)
END FUNCTION

FUNCTION Row(x AS FLOAT) AS VOID
    PRINT Math.Tanh(x), Math.Sigmoid(x), Math.Erf(x), Math.Gelu(x)
END FUNCTION

FUNCTION Start() AS VOID
    PRINT "table"
    PRINT Near(Math.Tanh(0.1), 0.0996679946249558171), Near(Math.Tanh(1.0), 0.7615941559557648881), Near(Math.Tanh(-5.0), -0.9999092042625951312)
    PRINT Near(Math.Sigmoid(-10.0), 0.0000453978687024343), Near(Math.Sigmoid(-0.5), 0.3775406687981454353), Near(Math.Sigmoid(2.0), 0.8807970779778824440)
    PRINT Near(Math.Erf(0.5), 0.5204998778130465376), Near(Math.Erf(1.75), 0.9866716712191824437), Near(Math.Erf(2.0), 0.9953222650189527341), Near(Math.Erf(-3.0), -0.9999779095030014145)
    PRINT Near(Math.Gelu(-3.0), -0.0040496940948902835), Near(Math.Gelu(-1.0), -0.1586552539314570514), Near(Math.Gelu(0.5), 0.3457312306370065518), Near(Math.Gelu(3.0), 2.9959503059051097164)
    PRINT Near(Math.Erf(1.0), 0.8427007929497148693)

    PRINT "ends"
    Row(800.0)
    Row(-800.0)
    Row(INF)
    Row(-INF)
    Row(NAN)
    Row(0.0)
    Row(-0.0)

    PRINT "derivative"
    LET slope AS Math.DerivativeResult = Math.Derivative(Hyperbolic, 0.5)
    LET height AS FLOAT = Math.Tanh(0.5)
    PRINT slope.status, Math.ABS(slope.df - (1.0 - height * height)) < 0.00000001

    PRINT "normal limit"
    PRINT Near(Math.StudentT(3.0, INF), 0.9986501019683699054), Near(Math.StudentTPvalue(4.0, INF), 0.0000633424836662398)
END FUNCTION
"#;

const EXPECTED: &str = "table
TRUE TRUE TRUE
TRUE TRUE TRUE
TRUE TRUE TRUE TRUE
TRUE TRUE TRUE TRUE
TRUE
ends
1.0 1.0 1.0 800.0
-1.0 0.0 -1.0 -0.0
1.0 1.0 1.0 INF
-1.0 0.0 -1.0 -0.0
NAN NAN NAN NAN
0.0 0.5 0.0 0.0
-0.0 0.5 -0.0 -0.0
derivative
0 TRUE
normal limit
TRUE TRUE
";

#[test]
fn activations_have_the_stated_values_in_three_modes() {
    MATH.assert_three_way_parity("activations", PROGRAM, EXPECTED);
}
