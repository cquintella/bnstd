// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bndispatch.md`, "Queue and Ticket" and "Errors": a run-time diagnostic in
//! a worker ends that task only (`0.7.md`, "Isolation and conformance").

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration tests run scratch BN programs"
)]

#[allow(
    dead_code,
    reason = "this suite also compares standard error, which `holds` wants empty"
)]
mod contract;

use std::fs;

use bn_provider_test::{Provider, ScratchDir};
use contract::program;

const DIVIDE: &str = r#"
FUNCTION Divide(zero AS INTEGER) AS INTEGER OR Error
    RETURN 7 % zero
END FUNCTION

FUNCTION Locked(mutex AS Dispatch.Mutex, zero AS INTEGER) AS INTEGER OR Error
    LET locked AS VOID OR Error = mutex.Lock(1000)
    IF locked IS Error THEN
        RETURN locked
    END IF
    RETURN 7 % zero
END FUNCTION

FUNCTION Show(result AS INTEGER OR Error) AS VOID
    IF result IS Error THEN
        PRINT result.Domain, result.Code, result.Cause
    ELSE
        PRINT "value", result
    END IF
END FUNCTION
"#;
const CAUSE: &str = "DIVISION_BY_ZERO: Division by zero: % cannot use zero as its divisor.";

/// The three modes run `start`, print `expected`, exit 0, and write the
/// diagnostic `diagnostics` times to standard error.
fn contained(label: &str, start: &str, expected: &str, diagnostics: usize) {
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program(DIVIDE, start)).expect("write main.bn");
    let (bni, fixed, dynamic) =
        Provider::new("bn_dispatch").run_three_modes_in(&dir, label, &source);
    for (mode, output) in [
        ("bni", bni),
        ("bnc static", fixed),
        ("bnc dynamic", dynamic),
    ] {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
        assert_eq!(stdout, expected, "{label} {mode}\n{stderr}");
        assert!(output.status.success(), "{label} {mode}\n{stderr}");
        let written = stderr.matches("error[DIVISION_BY_ZERO]: ").count();
        assert_eq!(written, diagnostics, "{label} {mode}\n{stderr}");
    }
}

/// Contract: `TASK_FAILED`
/// Contract: `ticket.Error()`
///
/// The queue, its only worker and the program go on.
#[test]
fn a_diagnostic_ends_the_task_and_leaves_no_worker_error() {
    contained(
        "contract-trap-ticket",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET zero AS INTEGER = LEN(\"\")
    LET bad AS Dispatch.Ticket = Sent(queue.Async(Divide, zero))
    Show(AWAIT(bad, 20000))
    PRINT bad.Error() IS NA, bad.IsDone(), Code(bad.Wait(20000))
    LET failed AS Dispatch.Ticket = Sent(queue.Async(Fail, 9))
    failed.Wait(20000)
    PRINT bad.Status() = failed.Status()
    LET good AS Dispatch.Ticket = Sent(queue.Async(Number, 5))
    Show(AWAIT(good, 20000))
    PRINT Code(queue.Join(20000))",
        &format!("CORE.Task 6 {CAUSE}\nTRUE TRUE 6\nTRUE\nvalue 5\n0\n"),
        1,
    );
}

/// Contract: Mutex.
///
/// The copy ends with the diagnostic, so what it locked is free.
#[test]
fn a_mutex_the_task_held_is_released() {
    contained(
        "contract-trap-mutex",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET mutex AS Dispatch.Mutex = NewMutex()
    LET bad AS Dispatch.Ticket = Sent(queue.Async(Locked, mutex, LEN(\"\")))
    PRINT Code(bad.Wait(20000)), Code(mutex.Lock(1000)), Code(mutex.Unlock())
    Show(AWAIT(bad, 1000))",
        &format!("6 0 0\nCORE.Task 6 {CAUSE}\n"),
        1,
    );
}

/// Contract: `queue.Join(timeoutMs)`
///
/// Nobody awaits these tasks: the end of the program writes what they wrote.
#[test]
fn many_diagnostics_nobody_awaits_end_no_worker() {
    contained(
        "contract-trap-many",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(4))
    FOR n AS INTEGER = 1 TO 40
        Sent(queue.Async(Divide, LEN(\"\")))
    END FOR
    PRINT Code(queue.Join(20000)), Code(queue.Close(20000))",
        "0 0\n",
        40,
    );
}
