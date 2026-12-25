// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bndispatch.md`, "Bounds" and "Queue and Ticket", one test per line.

mod contract;

use bn_provider_test::assert_refused_before_running;
use contract::{holds, program};

/// Contract: Workers of a `Concurrent` queue
/// Contract: `Queue.Concurrent(workers)`
#[test]
fn a_concurrent_queue_has_1_through_64_workers() {
    holds(
        "contract-workers",
        "FUNCTION Try(workers AS INTEGER) AS INTEGER
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(workers)
    IF queue IS Error THEN
        RETURN queue.Code
    END IF
    RETURN 0
END FUNCTION",
        "    PRINT Try(-1), Try(0), Try(1), Try(64), Try(65)
    PRINT Submit(Dispatch.Queue.Concurrent(3), 3, Parties(3), 20000)
    PRINT Submit(Dispatch.Queue.Concurrent(3), 4, Parties(4), 100)",
        "1 1 0 0 1\n2\n3\n",
    );
}

/// Contract: Pending tickets per queue
/// Contract: `SATURATED`
#[test]
fn a_queue_holds_1024_pending_tickets_and_refuses_the_next() {
    holds(
        "contract-pending",
        "",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    queue.Async(Hold, started, gate)
    started.Acquire(20000)
    FOR n AS INTEGER = 1 TO 1024
        LET ticket AS Dispatch.Ticket OR Error = queue.Async(Number, n)
        IF ticket IS Error THEN
            PRINT \"refused\", n, ticket.Code
        END IF
    END FOR
    LET over AS Dispatch.Ticket OR Error = queue.Async(Number, 1025)
    IF over IS Error THEN
        PRINT \"over\", over.Code, Dispatch.SATURATED
    END IF
    gate.Release()
    PRINT Code(queue.Join(60000))",
        "over 4 4\n0\n",
    );
}

/// Contract: Pending tickets per queue
#[test]
fn a_cancelled_ticket_is_no_longer_pending() {
    holds(
        "contract-pending-cancelled",
        "",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    queue.Async(Hold, started, gate)
    started.Acquire(20000)
    FOR n AS INTEGER = 1 TO 1100
        LET ticket AS Dispatch.Ticket OR Error = queue.Async(Number, n)
        IF ticket IS Error THEN
            PRINT \"refused\", n, ticket.Code
        ELSE
            ticket.Cancel()
        END IF
    END FOR
    gate.Release()
    PRINT Code(queue.Join(60000))",
        "0\n",
    );
}

/// Contract: Barrier parties
/// Contract: `Barrier.New(parties)`
#[test]
fn a_barrier_has_1_through_64_parties() {
    holds(
        "contract-parties",
        "FUNCTION Try(parties AS INTEGER) AS INTEGER
    LET barrier AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(parties)
    IF barrier IS Error THEN
        RETURN barrier.Code
    END IF
    RETURN 0
END FUNCTION",
        "    PRINT Try(-1), Try(0), Try(1), Try(64), Try(65)",
        "1 1 0 0 1\n",
    );
}

/// Contract: Semaphore permits
/// Contract: `Semaphore.New(permits)`
#[test]
fn a_semaphore_has_1_through_1024_permits_all_available() {
    holds(
        "contract-permits",
        "FUNCTION Try(permits AS INTEGER) AS INTEGER
    LET semaphore AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(permits)
    IF semaphore IS Error THEN
        RETURN semaphore.Code
    END IF
    LET taken AS INTEGER = 0
    WHILE Code(semaphore.Acquire(1)) = 0
        taken = taken + 1
    END WHILE
    RETURN taken
END FUNCTION",
        "    PRINT Try(-1), Try(0), Try(2), Try(1024), Try(1025)",
        "1 1 2 1024 1\n",
    );
}

/// Contract: Every `timeoutMs` argument
/// Contract: A value outside its bound
/// Contract: `INVALID_ARGUMENT`
#[test]
fn every_timeout_is_1_through_60000() {
    holds(
        "contract-timeouts",
        "FUNCTION Await(ticket AS Dispatch.Ticket, timeoutMs AS INTEGER) AS INTEGER
    LET result AS INTEGER OR Error = AWAIT ticket(timeoutMs)
    IF result IS Error THEN
        RETURN result.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION Arrive(timeoutMs AS INTEGER) AS INTEGER
    LET met AS BOOLEAN OR Error = Parties(1).Wait(timeoutMs)
    IF met IS Error THEN
        RETURN met.Code
    END IF
    RETURN 0
END FUNCTION

FUNCTION Try(timeoutMs AS INTEGER) AS VOID
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    ticket.Wait(20000)
    PRINT timeoutMs, Await(ticket, timeoutMs), Code(ticket.Wait(timeoutMs)), Code(queue.Join(timeoutMs)), Code(NewGroup().Wait(timeoutMs)), Arrive(timeoutMs), Code(Permits(1).Acquire(timeoutMs)), Code(NewMutex().Lock(timeoutMs))
END FUNCTION

FUNCTION TryClose(timeoutMs AS INTEGER) AS INTEGER
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    RETURN Code(queue.Close(timeoutMs))
END FUNCTION",
        "    Try(-1)
    Try(0)
    Try(1)
    Try(60000)
    Try(60001)
    PRINT TryClose(-1), TryClose(0), TryClose(60000), TryClose(60001), Dispatch.INVALID_ARGUMENT",
        "-1 1 1 1 1 1 1 1\n0 1 1 1 1 1 1 1\n1 0 0 0 0 0 0 0\n\
         60000 0 0 0 0 0 0 0\n60001 1 1 1 1 1 1 1\n1 1 0 1 1\n",
    );
}

/// Contract: A value outside its bound
#[test]
fn a_literal_await_timeout_outside_its_bound_is_a_static_error() {
    for literal in ["0", "60001"] {
        let start = format!(
            "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    LET result AS INTEGER OR Error = AWAIT ticket({literal})
    PRINT result IS Error"
        );
        assert_refused_before_running(
            "contract-await-literal",
            &program("", &start),
            "AWAIT_TIMEOUT",
        );
    }
}

/// Contract: A value outside its bound
#[test]
fn a_literal_timeout_of_any_other_member_is_an_error_at_run_time() {
    holds(
        "contract-literal-timeouts",
        "",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    PRINT Code(queue.Join(0)), Code(queue.Close(60001)), Code(NewGroup().Wait(0)), Code(NewMutex().Lock(60001))
    PRINT Code(ticket.Wait(0)), Code(ticket.Wait(60001))",
        "1 1 1 1\n1 1\n",
    );
}

/// Contract: `Queue.Serial()`
#[test]
fn a_serial_queue_has_one_worker() {
    holds(
        "contract-serial",
        "",
        "    PRINT Submit(Dispatch.Queue.Serial(), 1, Parties(1), 20000)
    PRINT Submit(Dispatch.Queue.Serial(), 2, Parties(2), 50)",
        "2\n3\n",
    );
}

/// Contract: `Queue.Auto()`
#[test]
fn an_auto_queue_has_a_worker_per_processor_at_most_64() {
    holds(
        "contract-auto",
        "",
        "    LET found AS INTEGER OR Error = HOST.NumProcs()
    IF found IS INTEGER THEN
        LET workers AS INTEGER = found
        IF workers >= 64 THEN
            workers = 64
            PRINT 3
        ELSE
            PRINT Submit(Dispatch.Queue.Auto(), workers + 1, Parties(workers + 1), 100)
        END IF
        PRINT Submit(Dispatch.Queue.Auto(), workers, Parties(workers), 20000)
    END IF",
        "3\n2\n",
    );
}

/// Contract: `queue.Async(Fn, args…)`, `ASYNC queue Fn(args…)`
/// Contract: `BNDispatch` is an explicitly imported
#[test]
fn both_submission_forms_give_a_ticket_and_a_closed_queue_refuses_them() {
    holds(
        "contract-async",
        "FUNCTION Show(ticket AS Dispatch.Ticket OR Error) AS VOID
    IF ticket IS Error THEN
        PRINT \"refused\", ticket.Code
    ELSE
        LET result AS INTEGER OR Error = AWAIT ticket(20000)
        PRINT result
    END IF
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    Show(queue.Async(Number, 5))
    Show(ASYNC queue Number(6))
    queue.Close(20000)
    Show(queue.Async(Number, 5))
    Show(ASYNC queue Number(6))",
        "5\n6\nrefused 3\nrefused 3\n",
    );
}

/// Contract: `BNDispatch` is an explicitly imported
#[test]
fn the_module_must_be_imported() {
    assert_refused_before_running(
        "contract-import",
        "FUNCTION Start() AS VOID
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    PRINT queue IS Error
END FUNCTION
",
        "error[",
    );
}

/// Contract: `queue.Join(timeoutMs)`
#[test]
fn join_waits_until_every_ticket_is_done() {
    holds(
        "contract-join",
        "",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    PRINT \"empty\", Code(queue.Join(1))
    LET first AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    LET second AS Dispatch.Ticket = Sent(queue.Async(Fail, 1))
    LET third AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    started.Acquire(20000)
    PRINT \"held\", Code(queue.Join(5)), first.IsDone(), third.IsDone()
    gate.Release()
    PRINT \"free\", Code(queue.Join(20000)), first.Status(), second.Status(), third.Status()
    LET later AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    PRINT \"open\", Code(queue.Join(20000)), later.Status()",
        "empty 0\nheld 2 FALSE FALSE\nfree 0 2 3 2\nopen 0 2\n",
    );
}

/// Contract: `queue.Close(timeoutMs)`
#[test]
fn close_cancels_the_pending_waits_for_the_running_and_kills_nothing() {
    holds(
        "contract-close",
        "",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET running AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    LET pending AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    started.Acquire(20000)
    PRINT Code(queue.Close(5)), running.Status(), pending.Status()
    gate.Release()
    PRINT Code(queue.Close(20000)), running.Status(), pending.Status()
    LET result AS INTEGER OR Error = AWAIT running(20000)
    PRINT result, Code(queue.Close(20000)), Code(queue.Join(20000))",
        "2 1 4\n0 2 4\n11 0 0\n",
    );
}

/// Contract: `ticket.Wait(timeoutMs)`, `AWAIT ticket(timeoutMs)`
#[test]
fn wait_and_await_give_the_result_or_the_failure() {
    holds(
        "contract-wait",
        "FUNCTION Both(ticket AS Dispatch.Ticket, timeoutMs AS INTEGER) AS VOID
    LET waited AS VOID OR Error = ticket.Wait(timeoutMs)
    LET result AS INTEGER OR Error = AWAIT ticket(timeoutMs)
    IF result IS Error THEN
        PRINT Code(waited), \"error\", result.Code
    ELSE
        PRINT Code(waited), \"result\", result
    END IF
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    Both(Sent(queue.Async(Number, 9)), 20000)
    Both(Sent(queue.Async(Fail, 3)), 20000)
    Both(Sent(queue.Async(Halt, TRUE)), 20000)
    LET running AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    LET pending AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    started.Acquire(20000)
    Both(running, 5)
    Both(pending, 5)
    pending.Cancel()
    Both(pending, 20000)
    gate.Release()
    Both(running, 20000)",
        "0 result 9\n6 error 6\n9 error 9\n2 error 2\n2 error 2\n5 error 5\n0 result 11\n",
    );
}

/// Contract: `ticket.Cancel()`
#[test]
fn cancel_is_true_only_for_a_pending_ticket_which_then_never_runs() {
    holds(
        "contract-cancel",
        "FUNCTION Mark(count AS Dispatch.Semaphore) AS INTEGER OR Error
    count.Release()
    RETURN 0
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET ran AS Dispatch.Semaphore = Closed()
    LET running AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    LET pending AS Dispatch.Ticket = Sent(queue.Async(Mark, ran))
    started.Acquire(20000)
    PRINT running.Cancel(), pending.Cancel(), pending.Cancel()
    gate.Release()
    queue.Join(20000)
    PRINT running.Cancel(), running.Status(), pending.Status(), Code(ran.Acquire(1))",
        "FALSE TRUE FALSE\nFALSE 2 4 2\n",
    );
}

/// Contract: `ticket.Error()`
/// Contract: `TASK_FAILED`
#[test]
fn error_is_the_workers_error_unchanged_and_na_otherwise() {
    holds(
        "contract-error",
        "FUNCTION Show(name AS STRING, ticket AS Dispatch.Ticket) AS VOID
    LET found AS Error OR NA = ticket.Error()
    IF found IS Error THEN
        PRINT name, found.Domain, found.Code, found.Operation, found.Message, found.Cause
    ELSE
        PRINT name, \"NA\"
    END IF
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET failed AS Dispatch.Ticket = Sent(queue.Async(Fail, 42))
    LET stopped AS Dispatch.Ticket = Sent(queue.Async(Halt, TRUE))
    LET done AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    queue.Join(20000)
    LET running AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    LET pending AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    started.Acquire(20000)
    Show(\"failed\", failed)
    failed.Wait(20000)
    Show(\"again\", failed)
    Show(\"done\", done)
    Show(\"running\", running)
    Show(\"pending\", pending)
    pending.Cancel()
    Show(\"cancelled\", pending)
    Show(\"stopped\", stopped)
    gate.Release()",
        "failed App 42 App.Fail worker message worker cause\n\
         again App 42 App.Fail worker message worker cause\n\
         done NA\nrunning NA\npending NA\ncancelled NA\nstopped NA\n",
    );
}

/// Contract: `ticket.Status()`
/// Contract: `ticket.IsDone()`
#[test]
fn status_and_is_done_follow_the_five_states() {
    holds(
        "contract-status",
        "FUNCTION Show(name AS STRING, ticket AS Dispatch.Ticket) AS VOID
    PRINT name, ticket.Status(), ticket.IsDone()
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET running AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    LET failed AS Dispatch.Ticket = Sent(queue.Async(Fail, 1))
    LET cancelled AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    started.Acquire(20000)
    cancelled.Cancel()
    Show(\"pending\", failed)
    Show(\"running\", running)
    gate.Release()
    queue.Join(20000)
    Show(\"completed\", running)
    Show(\"failed\", failed)
    Show(\"cancelled\", cancelled)",
        "pending 0 FALSE\nrunning 1 FALSE\ncompleted 2 TRUE\nfailed 3 TRUE\ncancelled 4 TRUE\n",
    );
}

/// Contract: `ticket.Close()`
#[test]
fn close_leaves_the_task_and_refuses_wait_cancel_and_await() {
    holds(
        "contract-ticket-close",
        "FUNCTION Mark(count AS Dispatch.Semaphore) AS INTEGER OR Error
    count.Release()
    RETURN 0
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET ran AS Dispatch.Semaphore = Closed()
    queue.Async(Hold, started, gate)
    LET pending AS Dispatch.Ticket = Sent(queue.Async(Mark, ran))
    started.Acquire(20000)
    pending.Close()
    pending.Close()
    LET cancelled AS BOOLEAN OR Error = pending.Cancel()
    IF cancelled IS Error THEN
        PRINT \"Cancel\", cancelled.Code
    END IF
    LET result AS INTEGER OR Error = AWAIT pending(20000)
    IF result IS Error THEN
        PRINT \"AWAIT\", result.Code
    END IF
    PRINT \"Wait\", Code(pending.Wait(20000))
    gate.Release()
    PRINT \"ran\", Code(ran.Acquire(20000)), Code(queue.Join(20000))",
        "Cancel 3\nAWAIT 3\nWait 3\nran 0 0\n",
    );
}

/// Contract: The queue owns the tasks
#[test]
fn a_ticket_nobody_keeps_still_runs_and_join_waits_for_it() {
    holds(
        "contract-owner",
        "FUNCTION Mark(count AS Dispatch.Semaphore) AS INTEGER OR Error
    count.Release()
    RETURN 0
END FUNCTION

FUNCTION Drop(queue AS Dispatch.Queue, ran AS Dispatch.Semaphore) AS VOID
    LET scoped AS Dispatch.Ticket = Sent(queue.Async(Mark, ran))
    scoped = Sent(queue.Async(Mark, ran))
    PRINT scoped.Status()
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET ran AS Dispatch.Semaphore = Permits(3)
    ran.Acquire(1)
    ran.Acquire(1)
    ran.Acquire(1)
    queue.Async(Hold, started, gate)
    started.Acquire(20000)
    queue.Async(Mark, ran)
    Drop(queue, ran)
    PRINT Code(ran.Acquire(1)), Code(queue.Join(5))
    gate.Release()
    PRINT Code(queue.Join(20000)), Code(ran.Acquire(1)), Code(ran.Acquire(1)), Code(ran.Acquire(1))",
        "0\n2 2\n0 0 0 0\n",
    );
}

/// Contract: A worker may not `Join`
#[test]
fn a_worker_may_not_join_or_close_its_own_queue() {
    holds(
        "contract-self",
        "FUNCTION Try(queue AS Dispatch.Queue) AS INTEGER OR Error
    RETURN Code(queue.Join(20000)) * 10 + Code(queue.Close(20000))
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(2))
    LET other AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET own AS Dispatch.Ticket = Sent(queue.Async(Try, queue))
    LET result AS INTEGER OR Error = AWAIT own(30000)
    PRINT result, Code(queue.Join(20000))
    LET foreign AS Dispatch.Ticket = Sent(other.Async(Try, queue))
    LET allowed AS INTEGER OR Error = AWAIT foreign(30000)
    PRINT allowed",
        "77 0\n0\n",
    );
}

/// Contract: Queue threads of a program
/// Contract: `UNAVAILABLE`
/// Contract: A value outside its bound
#[test]
fn the_live_queues_of_a_program_have_256_threads_together() {
    holds(
        "contract-threads",
        "FUNCTION Held(queues AS INTEGER) AS INTEGER
    LET a AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(64))
    LET b AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(64))
    LET c AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(64))
    LET d AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(63))
    LET over AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(2)
    IF over IS Error THEN
        PRINT over.Domain, over.Code, over.Operation, over.Message
        PRINT over.Cause
    END IF
    LET last AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET full AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF full IS Error THEN
        PRINT full.Code, full.Operation
    END IF
    PRINT Code(last.Close(20000))
    LET again AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    RETURN queues + Code(a.Join(1)) + Code(b.Join(1)) + Code(c.Join(1)) + Code(d.Join(1)) + Code(again.Join(1))
END FUNCTION",
        "    FOR round AS INTEGER = 1 TO 3
        PRINT Held(round)
    END FOR",
        &[1, 2, 3]
            .map(|round| {
                format!(
                    "BNDispatch 8 BNDispatch.Queue.Concurrent the operation is not available\n\
                     the queues of a program have at most 256 threads together\n\
                     8 BNDispatch.Queue.Serial\n0\n{round}\n"
                )
            })
            .concat(),
    );
}

/// Contract: Tasks start in the order
#[test]
fn a_serial_queue_runs_its_tasks_in_the_order_of_submission() {
    holds(
        "contract-order",
        "FUNCTION Say(n AS INTEGER) AS INTEGER OR Error
    PRINT n
    RETURN n
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    queue.Async(Hold, started, gate)
    started.Acquire(20000)
    FOR n AS INTEGER = 1 TO 6
        LET ticket AS Dispatch.Ticket = Sent(queue.Async(Say, n))
        IF n = 3 THEN
            ticket.Cancel()
        END IF
    END FOR
    gate.Release()
    PRINT Code(queue.Join(20000))",
        "0\n1\n2\n4\n5\n6\n",
    );
}

/// Contract: `queue.Close(timeoutMs)`
#[test]
fn a_close_that_times_out_leaves_the_queue_closed_and_can_be_repeated() {
    holds(
        "contract-close-again",
        "",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET running AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    started.Acquire(20000)
    PRINT Code(queue.Close(1)), Code(queue.Close(1))
    LET late AS Dispatch.Ticket OR Error = queue.Async(Number, 1)
    IF late IS Error THEN
        PRINT late.Code
    END IF
    gate.Release()
    PRINT Code(queue.Close(20000)), Code(queue.Close(20000)), running.Status()",
        "2 2\n3\n0 0 2\n",
    );
}

/// Contract: `ticket.Close()`
/// Contract: `ticket.Error()`
#[test]
fn a_closed_ticket_still_answers_for_its_task() {
    holds(
        "contract-closed-ticket",
        "FUNCTION Tell(ticket AS Dispatch.Ticket) AS VOID
    LET error AS Error OR NA = ticket.Error()
    IF error IS Error THEN
        PRINT ticket.Status(), ticket.IsDone(), error.Domain, error.Code, error.Operation, error.Message, error.Cause
    ELSE
        PRINT ticket.Status(), ticket.IsDone(), \"NA\"
    END IF
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET running AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    LET pending AS Dispatch.Ticket = Sent(queue.Async(Fail, 42))
    LET dropped AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    started.Acquire(20000)
    PRINT dropped.Cancel()
    running.Close()
    pending.Close()
    dropped.Close()
    Tell(running)
    Tell(pending)
    Tell(dropped)
    gate.Release()
    PRINT Code(queue.Join(20000))
    Tell(running)
    Tell(pending)
    running.Close()
    PRINT Code(running.Wait(1)), Code(pending.Wait(1))",
        "TRUE\n1 FALSE NA\n0 FALSE NA\n4 TRUE NA\n0\n2 TRUE NA\n\
         3 TRUE App 42 App.Fail worker message worker cause\n3 3\n",
    );
}

/// Contract: No order is promised among
///
/// The rule promises no order, so the test holds what it leaves: every waiter
/// is served, whoever comes first.
#[test]
fn every_waiter_of_a_mutex_and_a_semaphore_is_served() {
    holds(
        "contract-waiters",
        "FUNCTION Take(mutex AS Dispatch.Mutex, semaphore AS Dispatch.Semaphore, ready AS Dispatch.Group) AS INTEGER OR Error
    ready.Leave()
    LET failures AS INTEGER = Code(mutex.Lock(20000)) + Code(mutex.Unlock())
    RETURN failures + Code(semaphore.Acquire(20000)) + Code(semaphore.Release())
END FUNCTION

FUNCTION Failures(ticket AS Dispatch.Ticket) AS INTEGER
    LET result AS INTEGER OR Error = AWAIT ticket(20000)
    IF result IS Error THEN
        RETURN 100
    END IF
    RETURN result
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(4))
    LET mutex AS Dispatch.Mutex = NewMutex()
    LET semaphore AS Dispatch.Semaphore = Closed()
    LET ready AS Dispatch.Group = NewGroup()
    mutex.Lock(1)
    FOR n AS INTEGER = 1 TO 4
        ready.Enter()
    END FOR
    LET a AS Dispatch.Ticket = Sent(queue.Async(Take, mutex, semaphore, ready))
    LET b AS Dispatch.Ticket = Sent(queue.Async(Take, mutex, semaphore, ready))
    LET c AS Dispatch.Ticket = Sent(queue.Async(Take, mutex, semaphore, ready))
    LET d AS Dispatch.Ticket = Sent(queue.Async(Take, mutex, semaphore, ready))
    PRINT Code(ready.Wait(20000)), Code(mutex.Unlock()), Code(semaphore.Release())
    PRINT Failures(a) + Failures(b) + Failures(c) + Failures(d)",
        "0 0 0\n0\n",
    );
}
