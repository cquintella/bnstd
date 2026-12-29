// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A worker's own `Error.Code` is data: whatever its value, `Wait` and `AWAIT`
//! give `TASK_FAILED` and the ticket is failed, never timed out, cancelled,
//! closed or stopped, in all three execution modes.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test writes a scratch BN program"
)]

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const DISPATCH: Provider = Provider::new("bn_dispatch");

const PROGRAM: &str = r#"IMPORT BNDispatch AS Dispatch

FUNCTION Fail(code AS INTEGER) AS INTEGER OR Error
    RETURN NEW Error("App", code, "App.Fail", "worker message", "worker cause")
END FUNCTION

FUNCTION Start() AS VOID
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF queue IS Dispatch.Queue THEN
        FOR code AS INTEGER = 1 TO 10
            LET ticket AS Dispatch.Ticket OR Error = queue.Async(Fail, code)
            IF ticket IS Dispatch.Ticket THEN
                LET waited AS VOID OR Error = ticket.Wait(20000)
                IF waited IS Error THEN
                    PRINT code, waited.Code = Dispatch.TASK_FAILED, ticket.Status(), waited.Cause
                END IF
                LET result AS INTEGER OR Error = AWAIT(ticket, 20000)
                IF result IS Error THEN
                    PRINT code, result.Code = Dispatch.TASK_FAILED
                END IF
            END IF
        END FOR
        queue.Close(20000)
    END IF
END FUNCTION
"#;

#[test]
fn a_worker_error_code_is_never_read_as_a_ticket_state_in_all_modes() {
    let label = "dispatch-worker-error";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    std::fs::write(&source, PROGRAM).expect("write main.bn");
    let expected: String = (1..=10)
        .map(|code| {
            format!("{code} TRUE 3 the worker returned Error {code}: worker message\n{code} TRUE\n")
        })
        .collect::<Vec<_>>()
        .concat();
    assert_outputs(
        label,
        DISPATCH.run_three_modes_in(&dir, label, &source),
        &expected,
    );
}

/// `ticket.Error()` over every way a task ends: its own `Error`, an `Error` it
/// forwards from the host, no failure, and a cancellation.
const UNCHANGED: &str = r#"IMPORT BNDispatch AS Dispatch
IMPORT HOST.FileSystem AS FS

FUNCTION Fail(code AS INTEGER) AS INTEGER OR Error
    RETURN NEW Error("App", code, "App.Fail", "worker message", "worker cause")
END FUNCTION

FUNCTION Forward(path AS STRING) AS INTEGER OR Error
    LET file AS FS.File OR Error = FS.Open(path, FS.READ)
    IF file IS Error THEN
        RETURN file
    END IF
    RETURN 0
END FUNCTION

FUNCTION Succeed() AS INTEGER OR Error
    RETURN 7
END FUNCTION

FUNCTION Hold(gate AS Dispatch.Semaphore) AS INTEGER OR Error
    LET opened AS VOID OR Error = gate.Acquire(20000)
    IF opened IS Error THEN
        RETURN opened
    END IF
    RETURN 0
END FUNCTION

FUNCTION Show(name AS STRING, found AS Error OR NA) AS VOID
    IF found IS Error THEN
        PRINT name, found.Domain, found.Code, found.Operation, found.Message, found.Cause
    ELSE
        PRINT name, "NA"
    END IF
END FUNCTION

FUNCTION Ended(name AS STRING, ticket AS Dispatch.Ticket OR Error) AS VOID
    IF ticket IS Dispatch.Ticket THEN
        ticket.Wait(20000)
        Show(name, ticket.Error())
        Show(name, ticket.Error())
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    LET gate AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(1)
    IF queue IS Dispatch.Queue AND gate IS Dispatch.Semaphore THEN
        FOR code AS INTEGER = 1 TO 10
            Ended("own", queue.Async(Fail, code))
        END FOR
        LET direct AS FS.File OR Error = FS.Open("no such file", FS.READ)
        LET forwarded AS Dispatch.Ticket OR Error = queue.Async(Forward, "no such file")
        IF forwarded IS Dispatch.Ticket AND direct IS Error THEN
            LET waited AS VOID OR Error = forwarded.Wait(20000)
            LET found AS Error OR NA = forwarded.Error()
            IF waited IS Error AND found IS Error THEN
                PRINT "wrapped", waited.Domain, waited.Operation
                PRINT "forwarded", found.Domain = direct.Domain, found.Code = direct.Code, found.Operation = direct.Operation, found.Message = direct.Message, found.Cause = direct.Cause
            END IF
        END IF
        Ended("completed", queue.Async(Succeed))
        gate.Acquire(1)
        queue.Async(Hold, gate)
        LET pending AS Dispatch.Ticket OR Error = queue.Async(Succeed)
        IF pending IS Dispatch.Ticket THEN
            Show("pending", pending.Error())
            pending.Cancel()
            Show("cancelled", pending.Error())
        END IF
        gate.Release()
        queue.Close(20000)
    END IF
END FUNCTION
"#;

#[test]
fn ticket_error_is_the_error_the_worker_returned_and_na_otherwise_in_all_modes() {
    let label = "dispatch-ticket-error";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    std::fs::write(&source, UNCHANGED).expect("write main.bn");
    let own: String = (1..=10)
        .map(|code| format!("own App {code} App.Fail worker message worker cause\n").repeat(2))
        .collect();
    let expected = format!(
        "{own}wrapped BNDispatch BNDispatch.Ticket.Wait\n\
         forwarded TRUE TRUE TRUE TRUE TRUE\n\
         completed NA\ncompleted NA\npending NA\ncancelled NA\n"
    );
    assert_outputs(
        label,
        DISPATCH.run_three_modes_in(&dir, label, &source),
        &expected,
    );
}
