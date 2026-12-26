// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Derivative` (`bnmath.md`, "Numerical derivative"): the derivative of a
//! function at a point with the default options, the same bits in the three
//! execution modes.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const MATH: Provider = Provider::new("bn_math");

const PROGRAM: &str = r#"IMPORT BNMath AS Math

FUNCTION Cube(x AS FLOAT) AS FLOAT
    RETURN x * x * x
END FUNCTION

FUNCTION Inverse(x AS FLOAT) AS FLOAT
    RETURN 1.0 / x
END FUNCTION

// The exponential by its series, so its bits are the same everywhere.
FUNCTION Exponential(x AS FLOAT) AS FLOAT
    LET sum AS FLOAT = 1.0
    LET term AS FLOAT = 1.0
    FOR i AS INTEGER = 1 TO 40
        term = term * x / (i AS FLOAT)
        sum = sum + term
    END FOR
    RETURN sum
END FUNCTION

FUNCTION Sigmoid(x AS FLOAT) AS FLOAT
    RETURN 1.0 / (1.0 + Exponential(-x))
END FUNCTION

FUNCTION Corner(x AS FLOAT) AS FLOAT
    RETURN Math.ABS(x)
END FUNCTION

FUNCTION Seven(x AS FLOAT) AS FLOAT
    RETURN 7.0
END FUNCTION

FUNCTION Nothing(x AS FLOAT) AS FLOAT
    RETURN NAN
END FUNCTION

FUNCTION Platform(x AS FLOAT) AS FLOAT
    RETURN Math.EXP(x)
END FUNCTION

FUNCTION Show(name AS STRING, result AS Math.DerivativeResult, exact AS FLOAT) AS VOID
    PRINT name, Math.ABS(result.df - exact) <= 0.0000000001, result.status, result.nit, result.nfev
END FUNCTION

FUNCTION Bits(name AS STRING, result AS Math.DerivativeResult) AS VOID
    PRINT name, result.df, result.error
END FUNCTION

FUNCTION Start() AS VOID
    Show("cube", Math.Derivative(Cube, 2.0), 12.0)
    Show("inverse", Math.Derivative(Inverse, 3.0), -1.0 / 9.0)
    Show("exponential", Math.Derivative(Exponential, 1.0), Math.Euler)
    Show("sigmoid", Math.Derivative(Sigmoid, 0.5), 0.2350037122015945)
    Show("platform", Math.Derivative(Platform, 1.0), Math.Euler)
    Show("corner", Math.Derivative(Corner, 0.0), 0.0)
    Show("seven", Math.Derivative(Seven, 4.0), 0.0)
    Bits("cube", Math.Derivative(Cube, 2.0))
    Bits("inverse", Math.Derivative(Inverse, 3.0))
    Bits("exponential", Math.Derivative(Exponential, 1.0))
    Bits("sigmoid", Math.Derivative(Sigmoid, 0.5))
    LET none AS Math.DerivativeResult = Math.Derivative(Nothing, 1.0)
    PRINT none.df, none.error, none.status, none.nit, none.nfev
    LET pole AS Math.DerivativeResult = Math.Derivative(Inverse, 0.5)
    PRINT pole.df, pole.status
    LET lost AS Math.DerivativeResult = Math.Derivative(Cube, 100000000000000000000.0)
    PRINT lost.df, lost.status, lost.nit
END FUNCTION
"#;

#[test]
fn the_derivative_of_known_functions_is_the_same_in_the_three_modes() {
    let label = "math-derivative";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    assert!(fs::write(&main, PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        MATH.run_three_modes_in(&dir, label, &main),
        concat!(
            "cube TRUE 0 3 6\n",
            "inverse TRUE 0 5 10\n",
            "exponential TRUE 0 5 10\n",
            "sigmoid TRUE 0 5 10\n",
            "platform TRUE 0 5 10\n",
            "corner TRUE 0 2 4\n",
            "seven TRUE 0 2 4\n",
            "cube 12.0 0.0\n",
            "inverse -0.11111111111111283 0.000000000016766005250801186\n",
            "exponential 2.718281828459023 0.000000000007143619029648107\n",
            "sigmoid 0.23500371220159474 0.00000000000004413136522884997\n",
            "NAN NAN -3 1 2\n",
            "-INF -3\n",
            "NAN -3 1\n",
        ),
    );
}

#[test]
fn a_stop_inside_the_function_ends_the_program() {
    MATH.assert_three_way_stop(
        "math-derivative-stop",
        "IMPORT BNMath AS Math\nFUNCTION Bad(x AS FLOAT) AS FLOAT\n    LET zero AS INTEGER = 0\n    RETURN (1 DIV zero) AS FLOAT\nEND FUNCTION\nFUNCTION Start() AS VOID\n    LET r AS Math.DerivativeResult = Math.Derivative(Bad, 1.0)\n    PRINT r.df\nEND FUNCTION\n",
        "DIVISION_BY_ZERO",
    );
}
