// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! An array borrows its source region and cannot call C after it dies.

#![allow(clippy::expect_used, reason = "shared test fixture must build")]

mod support;

#[test]
fn a_released_array_is_refused_before_invocation() {
    support::assert_program(
        "ffi-released-region",
        r#"IMPORT BNFfi AS C

FUNCTION Start() AS VOID
    LET region AS POINTER TO FLOAT[] = NEW FLOAT[1]
    LET callArgs AS C.Args = NEW C.Args()
    callArgs.Add(NEW C.DoubleArray(region))
    LET calls AS C.Int32 = NEW C.Int32(0)
    LET first AS VOID OR Error = C.Call("@LIBRARY@", "test_count_array_calls", callArgs, calls)
    PRINT first IS Error, calls.Value()

    RELEASE region
    LET refused AS VOID OR Error = C.Call("@LIBRARY@", "test_count_array_calls", callArgs, calls)
    IF refused IS Error THEN
        PRINT refused.Code, calls.Value()
    ELSE
        PRINT "accepted", calls.Value()
    END IF

    LET nextRegion AS POINTER TO FLOAT[] = NEW FLOAT[1]
    LET nextArgs AS C.Args = NEW C.Args()
    nextArgs.Add(NEW C.DoubleArray(nextRegion))
    LET nextCall AS VOID OR Error = C.Call("@LIBRARY@", "test_count_array_calls", nextArgs, calls)
    PRINT nextCall IS Error, calls.Value()

    LET empty AS POINTER TO FLOAT[] = NEW FLOAT[0]
    LET emptyArgs AS C.Args = NEW C.Args()
    emptyArgs.Add(NEW C.DoubleArray(empty))
    LET emptyCall AS VOID OR Error = C.Call("@LIBRARY@", "test_count_array_calls", emptyArgs, calls)
    PRINT emptyCall IS Error, calls.Value()
    RELEASE empty
    LET emptyRefused AS VOID OR Error = C.Call("@LIBRARY@", "test_count_array_calls", emptyArgs, calls)
    IF emptyRefused IS Error THEN
        PRINT emptyRefused.Code, calls.Value()
    ELSE
        PRINT "accepted empty", calls.Value()
    END IF
END FUNCTION
"#,
        "FALSE 1\n1 1\nFALSE 2\nFALSE 3\n1 3\n",
    );
}

#[test]
fn read_from_and_write_to_refuse_a_released_array() {
    support::assert_program(
        "ffi-released-read-write",
        r#"IMPORT BNFfi AS C

FUNCTION Start() AS VOID
    LET allocArgs AS C.Args = NEW C.Args()
    allocArgs.Add(NEW C.SizeT(16))
    LET ptrResult AS C.HandleResult = NEW C.HandleResult()
    LET allocStatus AS VOID OR Error = C.Call("@LIBRARY@", "test_alloc_bytes", allocArgs, ptrResult)
    IF allocStatus IS Error THEN
        PRINT "alloc error", allocStatus.Code
        RETURN
    END IF
    LET maybeHandle AS C.Handle OR NULL = ptrResult.Value()
    IF maybeHandle IS C.Handle THEN
        LET region AS POINTER TO FLOAT[] = NEW FLOAT[2]
        region[0] = 3.5
        region[1] = -7.25
        LET arr AS C.DoubleArray = NEW C.DoubleArray(region)
        LET wroteLive AS VOID OR Error = arr.WriteTo(maybeHandle)
        region[0] = 0.0
        region[1] = 0.0
        LET readLive AS VOID OR Error = arr.ReadFrom(maybeHandle)
        PRINT wroteLive IS Error, readLive IS Error, region[0], region[1]

        RELEASE region
        LET wroteDead AS VOID OR Error = arr.WriteTo(maybeHandle)
        LET readDead AS VOID OR Error = arr.ReadFrom(maybeHandle)
        IF wroteDead IS Error THEN
            PRINT wroteDead.Code = C.INVALID_ARGUMENT, wroteDead.Code
        ELSE
            PRINT "accepted write"
        END IF
        IF readDead IS Error THEN
            PRINT readDead.Code = C.INVALID_ARGUMENT, readDead.Code
        ELSE
            PRINT "accepted read"
        END IF

        LET freeArgs AS C.Args = NEW C.Args()
        freeArgs.Add(maybeHandle)
        LET voidResult AS C.Void = NEW C.Void()
        LET freeStatus AS VOID OR Error = C.Call("@LIBRARY@", "test_free_bytes", freeArgs, voidResult)
        PRINT freeStatus IS Error
    ELSE
        PRINT "null handle"
    END IF
END FUNCTION
"#,
        "FALSE FALSE 3.5 -7.25\nTRUE 1\nTRUE 1\nFALSE\n",
    );
}
