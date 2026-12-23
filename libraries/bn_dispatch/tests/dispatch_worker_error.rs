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
                LET result AS INTEGER OR Error = AWAIT ticket(20000)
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
