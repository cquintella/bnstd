// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A `Queue`, `Ticket`, `Group`, `Barrier`, `Semaphore` or `Mutex` passed to a
//! task names the same object there, and lives while a copy holds it
//! (`bndispatch.md`, "Sharing between tasks"), in all three execution modes.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test writes a scratch BN program"
)]

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const DISPATCH: Provider = Provider::new("bn_dispatch");

/// Every wait has a long timeout, so a value that is not shared shows as an
/// `Error` and never as a race.
const PROGRAM: &str = r#"IMPORT BNDispatch AS Dispatch

FUNCTION Release(semaphore AS Dispatch.Semaphore) AS INTEGER OR Error
    LET done AS VOID OR Error = semaphore.Release()
    IF done IS Error THEN
        RETURN done
    END IF
    RETURN 1
END FUNCTION

FUNCTION ReleaseAfter(gate AS Dispatch.Semaphore, semaphore AS Dispatch.Semaphore) AS INTEGER OR Error
    LET opened AS VOID OR Error = gate.Acquire(20000)
    IF opened IS Error THEN
        RETURN opened
    END IF
    RETURN Release(semaphore)
END FUNCTION

FUNCTION Leave(group AS Dispatch.Group) AS INTEGER OR Error
    LET done AS VOID OR Error = group.Leave()
    IF done IS Error THEN
        RETURN done
    END IF
    RETURN 2
END FUNCTION

FUNCTION Meet(barrier AS Dispatch.Barrier) AS INTEGER OR Error
    LET met AS BOOLEAN OR Error = barrier.Wait(20000)
    IF met IS Error THEN
        RETURN met
    END IF
    RETURN 3
END FUNCTION

FUNCTION LockAndEnd(mutex AS Dispatch.Mutex) AS INTEGER OR Error
    LET locked AS VOID OR Error = mutex.Lock(20000)
    IF locked IS Error THEN
        RETURN locked
    END IF
    RETURN 4
END FUNCTION

FUNCTION Follow(ticket AS Dispatch.Ticket) AS INTEGER OR Error
    LET done AS VOID OR Error = ticket.Wait(20000)
    IF done IS Error THEN
        RETURN done
    END IF
    RETURN 5
END FUNCTION

FUNCTION Resubmit(queue AS Dispatch.Queue, semaphore AS Dispatch.Semaphore) AS INTEGER OR Error
    LET ticket AS Dispatch.Ticket OR Error = queue.Async(Release, semaphore)
    IF ticket IS Error THEN
        RETURN ticket
    END IF
    RETURN 6
END FUNCTION

FUNCTION Report(name AS STRING, ticket AS Dispatch.Ticket OR Error) AS VOID
    IF ticket IS Dispatch.Ticket THEN
        LET result AS INTEGER OR Error = AWAIT(ticket, 20000)
        IF result IS Error THEN
            PRINT name, "failed", result.Code
        ELSE
            PRINT name, result
        END IF
    END IF
END FUNCTION

FUNCTION Orphan(queue AS Dispatch.Queue, gate AS Dispatch.Semaphore) AS Dispatch.Ticket OR Error
    LET own AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(1)
    IF own IS Error THEN
        RETURN own
    END IF
    own.Acquire(1)
    RETURN queue.Async(ReleaseAfter, gate, own)
END FUNCTION

FUNCTION Run(queue AS Dispatch.Queue, semaphore AS Dispatch.Semaphore, group AS Dispatch.Group, barrier AS Dispatch.Barrier, mutex AS Dispatch.Mutex) AS VOID
    Report("semaphore", queue.Async(Release, semaphore))
    LET permit AS VOID OR Error = semaphore.Acquire(1)
    PRINT "permit", permit IS Error

    group.Enter()
    Report("group", queue.Async(Leave, group))
    LET empty AS VOID OR Error = group.Wait(1)
    PRINT "empty", empty IS Error

    LET party AS Dispatch.Ticket OR Error = queue.Async(Meet, barrier)
    LET met AS BOOLEAN OR Error = barrier.Wait(20000)
    PRINT "met", met IS Error
    Report("barrier", party)

    Report("mutex", queue.Async(LockAndEnd, mutex))
    LET locked AS VOID OR Error = mutex.Lock(20000)
    PRINT "locked", locked IS Error
    mutex.Unlock()

    LET first AS Dispatch.Ticket OR Error = queue.Async(Release, semaphore)
    IF first IS Dispatch.Ticket THEN
        Report("ticket", queue.Async(Follow, first))
    END IF
    LET again AS VOID OR Error = semaphore.Acquire(1)
    PRINT "permit", again IS Error

    Report("queue", queue.Async(Resubmit, queue, semaphore))
    LET nested AS VOID OR Error = semaphore.Acquire(20000)
    PRINT "permit", nested IS Error

    LET orphan AS Dispatch.Ticket OR Error = Orphan(queue, semaphore)
    semaphore.Release()
    Report("orphan", orphan)

    LET core AS Task OR Error = ASYNC(Release, semaphore)
    IF core IS Task THEN
        LET result AS INTEGER OR Error = AWAIT(core, 20000)
        PRINT "core task", result IS Error
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(2)
    LET semaphore AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(1)
    LET group AS Dispatch.Group OR Error = Dispatch.Group.New()
    LET barrier AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(2)
    LET mutex AS Dispatch.Mutex OR Error = Dispatch.Mutex.New()
    IF queue IS Dispatch.Queue AND semaphore IS Dispatch.Semaphore AND group IS Dispatch.Group AND barrier IS Dispatch.Barrier AND mutex IS Dispatch.Mutex THEN
        semaphore.Acquire(1)
        Run(queue, semaphore, group, barrier, mutex)
    END IF
END FUNCTION
"#;

const EXPECTED: &str = "\
semaphore 1
permit FALSE
group 2
empty FALSE
met FALSE
barrier 3
mutex 4
locked FALSE
ticket 5
permit FALSE
queue 6
permit FALSE
orphan 1
core task FALSE
";

#[test]
fn a_coordination_value_is_one_object_in_the_program_and_its_tasks_in_all_modes() {
    let label = "dispatch-shared-values";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    std::fs::write(&source, PROGRAM).expect("write main.bn");
    assert_outputs(
        label,
        DISPATCH.run_three_modes_in(&dir, label, &source),
        EXPECTED,
    );
}
