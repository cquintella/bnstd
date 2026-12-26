// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `DerivativeWith` (`bnmath.md`, "Numerical derivative"): tolerances, steps,
//! the side the function is looked at, and options outside their domain.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const MATH: Provider = Provider::new("bn_math");

const PROGRAM: &str = r#"IMPORT BNMath AS Math

FUNCTION Square(x AS FLOAT) AS FLOAT
    RETURN x * x
END FUNCTION

FUNCTION Cube(x AS FLOAT) AS FLOAT
    RETURN x * x * x
END FUNCTION

// e to the x where x is not negative.
FUNCTION FromZero(x AS FLOAT) AS FLOAT
    IF x < 0.0 THEN
        RETURN NAN
    END IF
    RETURN Math.EXP(x)
END FUNCTION

FUNCTION Exponential(x AS FLOAT) AS FLOAT
    RETURN Math.EXP(x)
END FUNCTION

FUNCTION Corner(x AS FLOAT) AS FLOAT
    RETURN Math.ABS(x)
END FUNCTION

// The cube, but a jump below 0.2: the steps 0.5 and 0.25 do not see it and
// 0.125 does.
FUNCTION Jump(x AS FLOAT) AS FLOAT
    IF x > 0.0 AND x < 0.2 THEN
        RETURN 1000.0
    END IF
    RETURN x * x * x
END FUNCTION

FUNCTION Refused(name AS STRING, options AS Math.DerivativeOptions) AS VOID
    LET r AS Math.DerivativeResult = Math.DerivativeWith(Square, 1.0, options)
    PRINT name, r.df, r.error, r.status, r.nit, r.nfev
END FUNCTION

FUNCTION Start() AS VOID
    LET defaults AS Math.DerivativeOptions
    LET same AS Math.DerivativeResult = Math.DerivativeWith(Cube, 2.0, defaults)
    PRINT "defaults", same = Math.Derivative(Cube, 2.0)

    LET right AS Math.DerivativeOptions
    right.direction = 1
    LET r AS Math.DerivativeResult = Math.DerivativeWith(FromZero, 0.0, right)
    PRINT "right", Math.ABS(r.df - 1.0) <= 0.0000001, r.status, r.nfev = r.nit + 1
    r = Math.DerivativeWith(FromZero, 0.0, defaults)
    PRINT "both", r.df, r.status
    LET left AS Math.DerivativeOptions
    left.direction = -7
    r = Math.DerivativeWith(Exponential, 0.0, left)
    PRINT "left", Math.ABS(r.df - 1.0) <= 0.0000001, r.status
    r = Math.DerivativeWith(Corner, 0.0, right)
    PRINT "corner right", r.df, r.status
    r = Math.DerivativeWith(Corner, 0.0, left)
    PRINT "corner left", r.df, r.status

    LET once AS Math.DerivativeOptions
    once.maxiter = 1
    r = Math.DerivativeWith(Cube, 2.0, once)
    PRINT "once", r.df, r.error, r.status, r.nit, r.nfev

    LET large AS Math.DerivativeOptions
    large.initialStep = 1000000000000000000.0
    r = Math.DerivativeWith(Square, 100000000000000000000.0, large)
    PRINT "large", Math.ABS(r.df / 200000000000000000000.0 - 1.0) <= 0.00000000000001, r.status
    r = Math.DerivativeWith(Square, 100000000000000000000.0, defaults)
    PRINT "lost", r.df, r.status

    LET loose AS Math.DerivativeOptions
    loose.atol = 1.0
    r = Math.DerivativeWith(Cube, 2.0, loose)
    PRINT "loose", r.status, r.nit
    LET exact AS Math.DerivativeOptions
    exact.rtol = 0.0
    r = Math.DerivativeWith(Square, 3.0, exact)
    PRINT "exact", r.df, r.error, r.status

    LET many AS Math.DerivativeOptions
    many.rtol = 0.0
    many.maxiter = 2147483647
    many.direction = 1
    r = Math.DerivativeWith(Corner, 0.0, many)
    PRINT "many", r.df, r.status

    r = Math.DerivativeWith(Jump, 0.0, right)
    PRINT "jump", r.df, r.error, r.status, r.nit

    LET bad AS Math.DerivativeOptions
    bad.atol = -1.0
    Refused("atol", bad)
    bad = defaults
    bad.rtol = NAN
    Refused("rtol", bad)
    bad = defaults
    bad.maxiter = 0
    Refused("maxiter", bad)
    bad = defaults
    bad.initialStep = 0.0
    Refused("initialStep", bad)
    bad = defaults
    bad.initialStep = INF
    Refused("initialStep", bad)
    bad = defaults
    bad.stepFactor = 1.0
    Refused("stepFactor", bad)
END FUNCTION
"#;

#[test]
fn the_options_steer_the_search_in_the_three_modes() {
    let label = "math-derivative-options";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    assert!(fs::write(&main, PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        MATH.run_three_modes_in(&dir, label, &main),
        concat!(
            "defaults TRUE\n",
            "right TRUE 0 TRUE\n",
            "both NAN -3\n",
            "left TRUE 0\n",
            "corner right 1.0 0\n",
            "corner left -1.0 0\n",
            "once 12.25 NAN -2 1 2\n",
            "large TRUE 0\n",
            "lost NAN -3\n",
            "loose 0 2\n",
            "exact 6.0 0.0 0\n",
            "many 1.0 0\n",
            "jump -0.125 0.375 -1 3\n",
            "atol NAN NAN -3 0 0\n",
            "rtol NAN NAN -3 0 0\n",
            "maxiter NAN NAN -3 0 0\n",
            "initialStep NAN NAN -3 0 0\n",
            "initialStep NAN NAN -3 0 0\n",
            "stepFactor NAN NAN -3 0 0\n",
        ),
    );
}
