// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Regression tests for `DATA-JOIN-1`: indexed `DataFrame` joins preserve
//! numeric equality (`-0.0 == +0.0`), duplicates, `NA` non-matching, and stable
//! outer order; disjoint large frames avoid pairwise scanning; and explosive
//! many-to-many joins fail with `ALLOCATION_TOO_LARGE` before allocating.

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const DATA: Provider = Provider::new("bn_data");

const PROGRAM: &str = r#"IMPORT BNData AS Data

FUNCTION CellStr(frame AS Data.DataFrame, row AS INTEGER, col AS STRING) AS STRING
    LET v AS STRING OR NA OR Error = frame.GetString(row, col)
    IF v IS STRING THEN
        RETURN v
    END IF
    IF v IS NA THEN
        RETURN "NA"
    END IF
    RETURN "ERR"
END FUNCTION

FUNCTION CheckOrderAndSemantics() AS VOID
    LET left AS Data.DataFrame = NEW Data.DataFrame()
    LET lk AS FLOAT[4] = [-0.0, 2.0, 1.0, 2.0]
    LET lv AS STRING[4] = ["l0", "l1", "l2", "l3"]
    LET r1 AS VOID OR Error = left.AddFloatColumn("k", lk)
    LET r2 AS VOID OR Error = left.AddStringColumn("lv", lv)
    LET r3 AS VOID OR Error = left.SetNA(2, "k")
    IF r1 IS Error OR r2 IS Error OR r3 IS Error THEN
        PRINT "setup-left-err"
        RETURN
    END IF

    LET right AS Data.DataFrame = NEW Data.DataFrame()
    LET rk AS FLOAT[4] = [2.0, 0.0, 2.0, 9.0]
    LET rv AS STRING[4] = ["r0", "r1", "r2", "r3"]
    LET r4 AS VOID OR Error = right.AddFloatColumn("rk", rk)
    LET r5 AS VOID OR Error = right.AddStringColumn("rv", rv)
    LET r6 AS VOID OR Error = right.SetNA(3, "rk")
    IF r4 IS Error OR r5 IS Error OR r6 IS Error THEN
        PRINT "setup-right-err"
        RETURN
    END IF

    LET inner AS Data.DataFrame OR Error = left.Join(right, "k", "rk")
    IF inner IS Data.DataFrame THEN
        PRINT "inner", inner.RowCount()
        FOR i AS INTEGER = 0 TO inner.RowCount() - 1
            PRINT "i", CellStr(inner, i, "lv"), CellStr(inner, i, "rv")
        END FOR
    END IF

    LET leftJoin AS Data.DataFrame OR Error = left.LeftJoin(right, "k", "rk")
    IF leftJoin IS Data.DataFrame THEN
        PRINT "left", leftJoin.RowCount()
        FOR i AS INTEGER = 0 TO leftJoin.RowCount() - 1
            PRINT "l", CellStr(leftJoin, i, "lv"), CellStr(leftJoin, i, "rv")
        END FOR
    END IF

    LET rightJoin AS Data.DataFrame OR Error = left.RightJoin(right, "k", "rk")
    IF rightJoin IS Data.DataFrame THEN
        PRINT "right", rightJoin.RowCount()
        FOR i AS INTEGER = 0 TO rightJoin.RowCount() - 1
            PRINT "r", CellStr(rightJoin, i, "lv"), CellStr(rightJoin, i, "rv")
        END FOR
    END IF

    LET fullJoin AS Data.DataFrame OR Error = left.FullJoin(right, "k", "rk")
    IF fullJoin IS Data.DataFrame THEN
        PRINT "full", fullJoin.RowCount()
        FOR i AS INTEGER = 0 TO fullJoin.RowCount() - 1
            PRINT "f", CellStr(fullJoin, i, "lv"), CellStr(fullJoin, i, "rv")
        END FOR
    END IF
END FUNCTION

FUNCTION CheckDisjointAndGrowth() AS VOID
    LET n AS INTEGER = 5000
    LET aKeys AS INTEGER[n]
    LET bKeys AS INTEGER[n]
    LET sameA AS INTEGER[n]
    LET sameB AS INTEGER[n]
    FOR i AS INTEGER = 0 TO n - 1
        aKeys[i] = i
        bKeys[i] = i + n
        sameA[i] = 7
        sameB[i] = 7
    END FOR

    LET leftDisjoint AS Data.DataFrame = NEW Data.DataFrame()
    LET rightDisjoint AS Data.DataFrame = NEW Data.DataFrame()
    LET e1 AS VOID OR Error = leftDisjoint.AddIntegerColumn("id", aKeys)
    LET e2 AS VOID OR Error = rightDisjoint.AddIntegerColumn("id", bKeys)
    IF e1 IS Error OR e2 IS Error THEN
        PRINT "disjoint-setup-err"
        RETURN
    END IF

    LET dInner AS Data.DataFrame OR Error = leftDisjoint.Join(rightDisjoint, "id", "id")
    LET dFull AS Data.DataFrame OR Error = leftDisjoint.FullJoin(rightDisjoint, "id", "id")
    IF dInner IS Data.DataFrame AND dFull IS Data.DataFrame THEN
        PRINT "disjoint", dInner.RowCount(), dFull.RowCount()
    END IF

    LET leftBlowup AS Data.DataFrame = NEW Data.DataFrame()
    LET rightBlowup AS Data.DataFrame = NEW Data.DataFrame()
    LET e3 AS VOID OR Error = leftBlowup.AddIntegerColumn("k", sameA)
    LET e4 AS VOID OR Error = leftBlowup.AddIntegerColumn("lv", aKeys)
    LET e5 AS VOID OR Error = rightBlowup.AddIntegerColumn("rk", sameB)
    LET e6 AS VOID OR Error = rightBlowup.AddIntegerColumn("rv", bKeys)
    IF e3 IS Error OR e4 IS Error OR e5 IS Error OR e6 IS Error THEN
        PRINT "blowup-setup-err"
        RETURN
    END IF

    LET blowup AS Data.DataFrame OR Error = leftBlowup.Join(rightBlowup, "k", "rk")
    IF blowup IS Error THEN
        PRINT "blowup", blowup.Code = Data.ALLOCATION_TOO_LARGE
    ELSE
        PRINT "blowup", "unexpected-ok"
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    CheckOrderAndSemantics()
    CheckDisjointAndGrowth()
END FUNCTION
"#;

#[test]
fn indexed_joins_preserve_order_and_bound_growth() {
    let label = "data-join-order-and-growth";
    let dir = ScratchDir::new(label);
    let main = dir.join("main.bn");
    assert!(fs::write(&main, PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        DATA.run_three_modes_in(&dir, label, &main),
        concat!(
            "inner 5\n",
            "i l0 r1\n",
            "i l1 r0\n",
            "i l1 r2\n",
            "i l3 r0\n",
            "i l3 r2\n",
            "left 6\n",
            "l l0 r1\n",
            "l l1 r0\n",
            "l l1 r2\n",
            "l l2 NA\n",
            "l l3 r0\n",
            "l l3 r2\n",
            "right 6\n",
            "r l1 r0\n",
            "r l3 r0\n",
            "r l0 r1\n",
            "r l1 r2\n",
            "r l3 r2\n",
            "r NA r3\n",
            "full 7\n",
            "f l0 r1\n",
            "f l1 r0\n",
            "f l1 r2\n",
            "f l2 NA\n",
            "f l3 r0\n",
            "f l3 r2\n",
            "f NA r3\n",
            "disjoint 0 10000\n",
            "blowup TRUE\n",
        ),
    );
}
