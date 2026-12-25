// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What the `contract_*` suites share. Each test names the line of
//! `language/0.7/bndispatch.md` it checks in a `Contract:` comment, and
//! `contract_coverage.rs` fails when a line of that file has no test.

use bn_provider_test::Provider;

const DISPATCH: Provider = Provider::new("bn_dispatch");

/// A timeout no passing test reaches: a task that never ends fails the test.
/// Waits that must expire use a few milliseconds instead.
const PRELUDE: &str = r#"IMPORT BNDispatch AS Dispatch

FUNCTION Code(outcome AS VOID OR Error) AS INTEGER
    IF outcome IS Error THEN
        RETURN outcome.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION Made(queue AS Dispatch.Queue OR Error) AS Dispatch.Queue
    IF queue IS Error THEN
        PRINT "no queue", queue.Code
        STOP 1
    END IF
    RETURN queue
END FUNCTION

FUNCTION Sent(ticket AS Dispatch.Ticket OR Error) AS Dispatch.Ticket
    IF ticket IS Error THEN
        PRINT "no ticket", ticket.Code
        STOP 1
    END IF
    RETURN ticket
END FUNCTION

FUNCTION Permits(count AS INTEGER) AS Dispatch.Semaphore
    LET made AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(count)
    IF made IS Error THEN
        PRINT "no semaphore", made.Code
        STOP 1
    END IF
    RETURN made
END FUNCTION

FUNCTION Parties(count AS INTEGER) AS Dispatch.Barrier
    LET made AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(count)
    IF made IS Error THEN
        PRINT "no barrier", made.Code
        STOP 1
    END IF
    RETURN made
END FUNCTION

FUNCTION NewGroup() AS Dispatch.Group
    LET made AS Dispatch.Group OR Error = Dispatch.Group.New()
    IF made IS Error THEN
        PRINT "no group", made.Code
        STOP 1
    END IF
    RETURN made
END FUNCTION

FUNCTION NewMutex() AS Dispatch.Mutex
    LET made AS Dispatch.Mutex OR Error = Dispatch.Mutex.New()
    IF made IS Error THEN
        PRINT "no mutex", made.Code
        STOP 1
    END IF
    RETURN made
END FUNCTION

FUNCTION Closed() AS Dispatch.Semaphore
    LET gate AS Dispatch.Semaphore = Permits(1)
    gate.Acquire(1)
    RETURN gate
END FUNCTION

FUNCTION Number(value AS INTEGER) AS INTEGER OR Error
    RETURN value
END FUNCTION

FUNCTION Fail(code AS INTEGER) AS INTEGER OR Error
    RETURN NEW Error("App", code, "App.Fail", "worker message", "worker cause")
END FUNCTION

FUNCTION Halt(stops AS BOOLEAN) AS INTEGER OR Error
    IF stops THEN
        STOP 7
    END IF
    RETURN 0
END FUNCTION

FUNCTION Hold(started AS Dispatch.Semaphore, gate AS Dispatch.Semaphore) AS INTEGER OR Error
    started.Release()
    LET opened AS VOID OR Error = gate.Acquire(20000)
    IF opened IS Error THEN
        RETURN opened
    END IF
    RETURN 11
END FUNCTION

FUNCTION Meet(barrier AS Dispatch.Barrier, timeoutMs AS INTEGER) AS INTEGER OR Error
    LET met AS BOOLEAN OR Error = barrier.Wait(timeoutMs)
    IF met IS Error THEN
        RETURN met
    END IF
    RETURN 0
END FUNCTION

FUNCTION Submit(queue AS Dispatch.Queue OR Error, count AS INTEGER, barrier AS Dispatch.Barrier, timeoutMs AS INTEGER) AS INTEGER
    LET workers AS Dispatch.Queue = Made(queue)
    LET last AS Dispatch.Ticket = Sent(workers.Async(Meet, barrier, timeoutMs))
    FOR n AS INTEGER = 2 TO count
        last = Sent(workers.Async(Meet, barrier, timeoutMs))
    END FOR
    workers.Join(20000)
    RETURN last.Status()
END FUNCTION
"#;

/// The program of `functions` and the statements `start` of its `Start`.
#[must_use]
pub(crate) fn program(functions: &str, start: &str) -> String {
    format!("{PRELUDE}\n{functions}\nFUNCTION Start() AS VOID\n{start}\nEND FUNCTION\n")
}

/// The three modes print exactly `expected` and nothing on standard error.
pub(crate) fn holds(label: &str, functions: &str, start: &str, expected: &str) {
    DISPATCH.assert_three_way_parity(label, &program(functions, start), expected);
}
