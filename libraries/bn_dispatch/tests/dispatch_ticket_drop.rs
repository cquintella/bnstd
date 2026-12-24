// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The queue owns the tasks it accepted: a ticket discarded, reassigned or
//! closed while its task is pending leaves the task to run, and only `Cancel`,
//! `queue.Close` and the end of the queue cancel it (`bndispatch.md`, "Queue
//! and Ticket"), in all three execution modes.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test writes a scratch BN program"
)]

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const DISPATCH: Provider = Provider::new("bn_dispatch");

/// `Hold` keeps the only worker until the file `go` exists, so every other task
/// is pending when its ticket ends.
const PROGRAM: &str = r#"IMPORT BNDispatch AS Dispatch
IMPORT HOST.FileSystem AS FS

FUNCTION Hold(go AS STRING) AS INTEGER OR Error
    WHILE TRUE
        LET open AS BOOLEAN OR Error = FS.Exists(go)
        IF open IS Error THEN
            RETURN open
        END IF
        IF open THEN
            RETURN 0
        END IF
    END WHILE
    RETURN 0
END FUNCTION

FUNCTION Mark(name AS STRING) AS INTEGER OR Error
    PRINT "ran", name
    RETURN 0
END FUNCTION

FUNCTION Open(go AS STRING) AS VOID
    LET file AS FS.File OR Error = FS.Open(go, FS.WRITE)
    IF file IS FS.File THEN
        file.Close()
    END IF
END FUNCTION

FUNCTION Run(queue AS Dispatch.Queue) AS VOID
    queue.Async(Hold, "go1")
    queue.Async(Mark, "discarded")
    LET kept AS Dispatch.Ticket OR Error = queue.Async(Mark, "reassigned")
    kept = queue.Async(Mark, "closed")
    IF kept IS Dispatch.Ticket THEN
        kept.Close()
    END IF
    LET early AS VOID OR Error = queue.Join(1)
    PRINT "join while held", early IS Error
    Open("go1")
    LET joined AS VOID OR Error = queue.Join(20000)
    PRINT "join", joined IS Error
    FS.DeleteFile("go1")

    LET held AS Dispatch.Ticket OR Error = queue.Async(Hold, "go2")
    IF held IS Dispatch.Ticket THEN
        WHILE held.Status() = 0
        END WHILE
    END IF
    LET cancelled AS Dispatch.Ticket OR Error = queue.Async(Mark, "cancelled")
    IF cancelled IS Dispatch.Ticket THEN
        PRINT "cancel", cancelled.Cancel()
    END IF
    queue.Async(Mark, "pending at Close")
    LET closed AS VOID OR Error = queue.Close(1)
    PRINT "close while held", closed IS Error
    Open("go2")
    LET ended AS VOID OR Error = queue.Close(20000)
    PRINT "close", ended IS Error
    FS.DeleteFile("go2")
END FUNCTION

FUNCTION Start() AS VOID
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF queue IS Dispatch.Queue THEN
        Run(queue)
    END IF
END FUNCTION
"#;

const EXPECTED: &str = "\
join while held TRUE
join FALSE
cancel TRUE
close while held TRUE
close FALSE
ran discarded
ran reassigned
ran closed
";

#[test]
fn a_ticket_that_ends_leaves_its_task_to_the_queue_in_all_modes() {
    let label = "dispatch-ticket-drop";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    std::fs::write(&source, PROGRAM).expect("write main.bn");
    assert_outputs(
        label,
        DISPATCH.run_three_modes_in(&dir, label, &source),
        EXPECTED,
    );
}
