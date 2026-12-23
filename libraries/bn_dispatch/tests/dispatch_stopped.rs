// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Tests for `DISPATCH-STOP-1` (`B164` dispatch half):
//! a `STOP` inside a `BNDispatch.Queue` task ends only that task, `AWAIT` and
//! `ticket.Error()` yield `Dispatch.STOPPED` (9) with the stop code in
//! `Message`, and subsequent tasks on the same queue still complete in all
//! three execution modes (`bni`, static `bnc`, `bnc --dynamic-libraries`).

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test writes scratch BN program for three-mode execution"
)]

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const DISPATCH: Provider = Provider::new("bn_dispatch");

const STOPPED_PROGRAM: &str = r#"IMPORT BNDispatch AS Dispatch

FUNCTION StopTask(flag AS BOOLEAN) AS INTEGER OR Error
    IF flag THEN
        STOP 7
    END IF
    RETURN 1
END FUNCTION

FUNCTION OkTask(n AS INTEGER) AS INTEGER OR Error
    RETURN n * 2
END FUNCTION

FUNCTION Start() AS VOID
    LET q AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF q IS Dispatch.Queue THEN
        LET stopped AS Dispatch.Ticket OR Error = q.Async(StopTask, TRUE)
        IF stopped IS Dispatch.Ticket THEN
            LET res AS INTEGER OR Error = AWAIT stopped(2000)
            IF res IS Error THEN
                PRINT "stopped_code", res.Code = Dispatch.STOPPED, Dispatch.STOPPED
                PRINT "msg", res.Message
            END IF
            LET te AS Error OR NA = stopped.Error()
            IF te IS Error THEN
                PRINT "ticket_err", te.Code = Dispatch.STOPPED
            END IF
            stopped.Close()
        END IF

        LET ok AS Dispatch.Ticket OR Error = q.Async(OkTask, 21)
        IF ok IS Dispatch.Ticket THEN
            LET res2 AS INTEGER OR Error = AWAIT ok(2000)
            IF res2 IS INTEGER THEN
                PRINT "after_stop", res2
            END IF
            ok.Close()
        END IF

        IF q.Close(2000) IS Error THEN
            PRINT "close-err"
        END IF
    END IF
END FUNCTION
"#;

const EXPECTED: &str = "\
stopped_code TRUE 9
msg task stopped with STOP 7
ticket_err TRUE
after_stop 42
";

#[test]
fn dispatch_task_stop_yields_stopped_and_subsequent_task_completes_in_all_modes() {
    let label = "dispatch-stopped";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    assert!(fs::write(&source, STOPPED_PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        DISPATCH.run_three_modes_in(&dir, label, &source),
        EXPECTED,
    );
}
