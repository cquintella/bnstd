// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bndispatch.md`, "Errors", one test per line; the failures themselves are
//! in the suites of the members that report them.

mod contract;

use contract::holds;

const SHOW: &str = "FUNCTION Show(outcome AS VOID OR Error) AS VOID
    IF outcome IS Error THEN
        PRINT outcome.Domain, outcome.Operation, outcome.Code, LEN(outcome.Message) > 0, LEN(outcome.Cause) > 0
    ELSE
        PRINT \"no error\"
    END IF
END FUNCTION";

/// Contract: `Code` of a BNDispatch `Error`
/// Contract: `UNAVAILABLE`
///
/// `contract_queue.rs` provokes `UNAVAILABLE` with the limit of threads.
#[test]
fn the_constants_have_their_values() {
    holds(
        "contract-constants",
        "",
        "    PRINT Dispatch.INVALID_ARGUMENT, Dispatch.TIMEOUT, Dispatch.CLOSED, Dispatch.SATURATED, Dispatch.CANCELLED, Dispatch.TASK_FAILED, Dispatch.INVALID_STATE, Dispatch.UNAVAILABLE, Dispatch.STOPPED",
        "1 2 3 4 5 6 7 8 9\n",
    );
}

/// Contract: `Code` of a BNDispatch `Error`
/// Contract: `INVALID_STATE`
#[test]
fn an_error_names_the_module_and_the_member_the_same_in_every_mode() {
    holds(
        "contract-operation",
        SHOW,
        "    LET zero AS INTEGER = LEN(\"\")
    LET badQueue AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(0)
    IF badQueue IS Error THEN
        Show(badQueue)
    END IF
    LET badBarrier AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(0)
    IF badBarrier IS Error THEN
        Show(badBarrier)
    END IF
    LET badSemaphore AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(0)
    IF badSemaphore IS Error THEN
        Show(badSemaphore)
    END IF
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    Show(ticket.Wait(zero))
    Show(queue.Join(zero))
    Show(queue.Close(zero))
    ticket.Close()
    LET cancelled AS BOOLEAN OR Error = ticket.Cancel()
    IF cancelled IS Error THEN
        Show(cancelled)
    END IF
    queue.Close(20000)
    LET refused AS Dispatch.Ticket OR Error = queue.Async(Number, 1)
    IF refused IS Error THEN
        Show(refused)
    END IF
    Show(NewGroup().Leave())
    Show(NewGroup().Wait(zero))
    LET met AS BOOLEAN OR Error = Parties(2).Wait(1)
    IF met IS Error THEN
        Show(met)
    END IF
    Show(Permits(1).Acquire(zero))
    Show(Permits(1).Release())
    Show(NewMutex().Lock(zero))
    Show(NewMutex().Unlock())",
        "BNDispatch BNDispatch.Queue.Concurrent 1 TRUE TRUE
BNDispatch BNDispatch.Barrier.New 1 TRUE TRUE
BNDispatch BNDispatch.Semaphore.New 1 TRUE TRUE
BNDispatch BNDispatch.Ticket.Wait 1 TRUE TRUE
BNDispatch BNDispatch.Queue.Join 1 TRUE TRUE
BNDispatch BNDispatch.Queue.Close 1 TRUE TRUE
BNDispatch BNDispatch.Ticket.Cancel 3 TRUE TRUE
BNDispatch BNDispatch.Queue.Async 3 TRUE TRUE
BNDispatch BNDispatch.Group.Leave 7 TRUE TRUE
BNDispatch BNDispatch.Group.Wait 1 TRUE TRUE
BNDispatch BNDispatch.Barrier.Wait 2 TRUE TRUE
BNDispatch BNDispatch.Semaphore.Acquire 1 TRUE TRUE
BNDispatch BNDispatch.Semaphore.Release 7 TRUE TRUE
BNDispatch BNDispatch.Mutex.Lock 1 TRUE TRUE
BNDispatch BNDispatch.Mutex.Unlock 7 TRUE TRUE
",
    );
}

/// Contract: `TIMEOUT`
#[test]
fn every_wait_that_runs_past_its_timeout_is_timeout() {
    holds(
        "contract-timeout",
        "",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET held AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    started.Acquire(20000)
    LET awaited AS INTEGER OR Error = AWAIT(held, 5)
    IF awaited IS Error THEN
        PRINT \"AWAIT\", awaited.Code
    END IF
    LET group AS Dispatch.Group = NewGroup()
    group.Enter()
    LET met AS BOOLEAN OR Error = Parties(2).Wait(5)
    IF met IS Error THEN
        PRINT \"Barrier.Wait\", met.Code
    END IF
    LET mutex AS Dispatch.Mutex = NewMutex()
    mutex.Lock(1)
    PRINT Code(held.Wait(5)), Code(group.Wait(5)), Code(queue.Join(5)), Code(queue.Close(5)), Code(gate.Acquire(5)), Code(mutex.Lock(5))
    gate.Release()",
        "AWAIT 2\nBarrier.Wait 2\n2 2 2 2 2 2\n",
    );
}

/// Contract: `CLOSED`
/// Contract: `CANCELLED`
#[test]
fn closed_and_cancelled_are_told_apart() {
    holds(
        "contract-closed",
        "FUNCTION Await(ticket AS Dispatch.Ticket) AS INTEGER
    LET result AS INTEGER OR Error = AWAIT(ticket, 20000)
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    queue.Async(Hold, started, gate)
    started.Acquire(20000)
    LET byCancel AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    LET byClose AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    byCancel.Cancel()
    queue.Close(1)
    PRINT Await(byCancel), Code(byCancel.Wait(20000)), Await(byClose), Code(byClose.Wait(20000))
    byCancel.Close()
    PRINT Await(byCancel), Code(byCancel.Wait(20000))
    gate.Release()",
        "5 5 5 5\n3 3\n",
    );
}

/// Contract: `TASK_FAILED`
/// Contract: `STOPPED`
#[test]
fn a_failure_carries_the_workers_code_and_message_and_a_stop_its_code() {
    holds(
        "contract-task-failed",
        "FUNCTION Show(ticket AS Dispatch.Ticket) AS VOID
    LET result AS INTEGER OR Error = AWAIT(ticket, 20000)
    IF result IS Error THEN
        PRINT result.Code, \"|\", result.Message, \"|\", result.Cause
    END IF
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    Show(Sent(queue.Async(Fail, 42)))
    Show(Sent(queue.Async(Fail, 9)))
    Show(Sent(queue.Async(Halt, TRUE)))",
        "6 | the task failed | the worker returned Error 42: worker message
6 | the task failed | the worker returned Error 9: worker message
9 | task stopped with STOP 7 | the worker executed STOP
",
    );
}

/// Contract: `ticket.Error()`
///
/// `error.md`, "Limits": each text of an `Error` that crosses the end of a task
/// keeps its first 4,095 bytes, cut between characters, the same for a queue
/// and for a core task.
#[test]
fn the_long_texts_of_a_worker_error_are_cut_at_the_same_character() {
    holds(
        "contract-long-error",
        "FUNCTION Long() AS INTEGER OR Error
    LET text AS STRING = \"é\"
    FOR n AS INTEGER = 1 TO 12
        text = text + text
    END FOR
    RETURN NEW Error(\"D\" + text, 7, \"O\" + text, \"M\" + text, text)
END FUNCTION

FUNCTION Tell(error AS Error) AS VOID
    PRINT LEN(error.Domain), LEN(error.Operation), LEN(error.Message), LEN(error.Cause)
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Long))
    LET waited AS INTEGER OR Error = AWAIT(ticket, 20000)
    IF waited IS Error THEN
        Tell(waited)
    END IF
    LET own AS Error OR NA = ticket.Error()
    IF own IS Error THEN
        PRINT own.Code
        Tell(own)
    END IF
    LET task AS Task OR Error = ASYNC(Long)
    IF task IS Task THEN
        LET result AS INTEGER OR Error = AWAIT(task, 20000)
        IF result IS Error THEN
            Tell(result)
        END IF
    END IF",
        "9 5 15 2062\n7\n2048 2048 2048 2047\n9 5 11 2056\n",
    );
}
