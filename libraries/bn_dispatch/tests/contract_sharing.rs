// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bndispatch.md`, "Sharing between tasks", one test per line.

mod contract;

use contract::holds;

/// Contract: A task runs on its
#[test]
fn a_task_has_its_own_module_and_shares_only_the_six_classes() {
    holds(
        "contract-isolation",
        "CLASS Counter
    PUBLIC STATIC count AS INTEGER
END CLASS

FUNCTION Add() AS INTEGER OR Error
    Counter.count = Counter.count + 1
    RETURN Counter.count
END FUNCTION

FUNCTION Use(queue AS Dispatch.Queue, ticket AS Dispatch.Ticket, group AS Dispatch.Group, barrier AS Dispatch.Barrier, semaphore AS Dispatch.Semaphore, mutex AS Dispatch.Mutex) AS INTEGER OR Error
    LET nested AS Dispatch.Ticket = Sent(queue.Async(Number, 3))
    LET met AS BOOLEAN OR Error = barrier.Wait(20000)
    IF met IS Error THEN
        RETURN met
    END IF
    RETURN Code(nested.Wait(20000)) + Code(ticket.Wait(20000)) + Code(group.Leave()) + Code(semaphore.Release()) + Code(mutex.Lock(5))
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(2))
    Counter.count = 10
    LET first AS Dispatch.Ticket = Sent(queue.Async(Add))
    LET second AS Dispatch.Ticket = Sent(queue.Async(Add))
    LET a AS INTEGER OR Error = AWAIT(first, 20000)
    LET b AS INTEGER OR Error = AWAIT(second, 20000)
    PRINT a, b, Counter.count
    LET group AS Dispatch.Group = NewGroup()
    LET barrier AS Dispatch.Barrier = Parties(2)
    LET semaphore AS Dispatch.Semaphore = Closed()
    LET mutex AS Dispatch.Mutex = NewMutex()
    group.Enter()
    mutex.Lock(1)
    LET user AS Dispatch.Ticket = Sent(queue.Async(Use, queue, first, group, barrier, semaphore, mutex))
    PRINT barrier.Wait(20000) IS Error
    LET used AS INTEGER OR Error = AWAIT(user, 30000)
    PRINT used, Code(group.Wait(1)), Code(semaphore.Acquire(1)), Code(mutex.Unlock())",
        "1 1 10\nFALSE\n2 0 0 0\n",
    );
}

/// Contract: Lifetime.
#[test]
fn a_queue_ends_with_its_last_holder_as_close_does() {
    holds(
        "contract-lifetime-queue",
        "FUNCTION Leave(tickets AS Dispatch.Group) AS Dispatch.Ticket
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET running AS Dispatch.Ticket = Sent(queue.Async(Finish, started, tickets))
    started.Acquire(20000)
    PRINT \"in scope\", running.Status()
    RETURN Sent(queue.Async(Number, 1))
END FUNCTION

FUNCTION Finish(started AS Dispatch.Semaphore, finished AS Dispatch.Group) AS INTEGER OR Error
    LET pause AS Dispatch.Semaphore = Closed()
    started.Release()
    pause.Acquire(100)
    finished.Leave()
    RETURN 0
END FUNCTION",
        "    LET finished AS Dispatch.Group = NewGroup()
    finished.Enter()
    LET pending AS Dispatch.Ticket = Leave(finished)
    PRINT \"pending\", pending.Status(), \"running finished\", Code(finished.Wait(20000))",
        "in scope 1\npending 4 running finished 0\n",
    );
}

/// Contract: Lifetime.
#[test]
fn a_task_holds_what_was_passed_to_it_until_it_ends() {
    holds(
        "contract-lifetime-task",
        "FUNCTION Keep(queue AS Dispatch.Queue, started AS Dispatch.Semaphore, gate AS Dispatch.Semaphore) AS INTEGER OR Error
    started.Release()
    gate.Acquire(20000)
    RETURN Code(queue.Join(1)) * 0
END FUNCTION

FUNCTION Pause(started AS Dispatch.Semaphore) AS INTEGER OR Error
    LET pause AS Dispatch.Semaphore = Closed()
    started.Release()
    pause.Acquire(300)
    RETURN 0
END FUNCTION

FUNCTION Give(keeper AS Dispatch.Queue, gate AS Dispatch.Semaphore) AS Dispatch.Ticket
    LET inner AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    keeper.Async(Keep, inner, started, gate)
    started.Acquire(20000)
    inner.Async(Pause, started)
    started.Acquire(20000)
    RETURN Sent(inner.Async(Number, 1))
END FUNCTION",
        "    LET keeper AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET gate AS Dispatch.Semaphore = Closed()
    LET pending AS Dispatch.Ticket = Give(keeper, gate)
    PRINT \"held by the task\", pending.Status()
    gate.Release()
    keeper.Join(20000)
    pending.Wait(20000)
    PRINT \"after the task\", pending.Status()",
        "held by the task 0\nafter the task 4\n",
    );
}

/// Contract: Ticket.
#[test]
fn a_ticket_works_in_a_task_and_close_in_any_copy_closes_it() {
    holds(
        "contract-sharing-ticket",
        "FUNCTION Follow(ticket AS Dispatch.Ticket) AS INTEGER OR Error
    LET waited AS INTEGER = Code(ticket.Wait(20000))
    LET result AS INTEGER OR Error = AWAIT(ticket, 20000)
    IF result IS Error THEN
        RETURN result
    END IF
    RETURN waited + result
END FUNCTION

FUNCTION Drop(ticket AS Dispatch.Ticket) AS INTEGER OR Error
    LET cancelled AS BOOLEAN OR Error = ticket.Cancel()
    IF cancelled IS Error THEN
        RETURN cancelled
    END IF
    ticket.Close()
    IF cancelled THEN
        RETURN 1
    END IF
    RETURN 0
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET helper AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET done AS Dispatch.Ticket = Sent(queue.Async(Number, 8))
    LET follower AS Dispatch.Ticket = Sent(helper.Async(Follow, done))
    LET followed AS INTEGER OR Error = AWAIT(follower, 20000)
    PRINT followed
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    queue.Async(Hold, started, gate)
    LET pending AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    started.Acquire(20000)
    LET dropper AS Dispatch.Ticket = Sent(helper.Async(Drop, pending))
    LET dropped AS INTEGER OR Error = AWAIT(dropper, 20000)
    PRINT dropped, pending.Status(), Code(pending.Wait(20000))
    gate.Release()",
        "8\n1 4 3\n",
    );
}

/// The program of a task that ends, in the way `ending` says, with a mutex.
fn end_with_a_mutex(label: &str, submit: &str) {
    let start = format!(
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    FOR ending AS INTEGER = 1 TO 3
        LET mutex AS Dispatch.Mutex = NewMutex()
        {submit}
        PRINT ending, Code(mutex.Lock(200)), Code(mutex.Unlock())
    END FOR
    PRINT Code(queue.Join(20000))"
    );
    holds(
        label,
        "FUNCTION LockAndEnd(mutex AS Dispatch.Mutex, ending AS INTEGER) AS INTEGER OR Error
    mutex.Lock(20000)
    IF ending = 2 THEN
        RETURN Fail(1)
    END IF
    IF ending = 3 THEN
        STOP 1
    END IF
    RETURN 0
END FUNCTION",
        &start,
        "1 0 0\n2 0 0\n3 0 0\n0\n",
    );
}

/// Contract: Mutex.
#[test]
fn the_end_of_a_queue_task_unlocks_its_mutex() {
    end_with_a_mutex(
        "contract-mutex-end",
        "queue.Async(LockAndEnd, mutex, ending)
        queue.Join(20000)",
    );
}

/// Contract: Mutex.
#[test]
fn the_end_of_a_core_task_unlocks_its_mutex() {
    end_with_a_mutex(
        "contract-mutex-end-core",
        "LET task AS Task OR Error = ASYNC(LockAndEnd, mutex, ending)
        IF task IS Task THEN
            LET result AS INTEGER OR Error = AWAIT(task, 20000)
            IF ending = 1 AND result IS Error THEN
                PRINT \"failed\", result.Code
            END IF
        END IF",
    );
}

/// Contract: Mutex.
///
/// The tasks run on one thread, so a lock held by the thread would pass to the
/// next task.
#[test]
fn a_later_task_on_the_same_thread_holds_no_lock_of_an_earlier_one() {
    holds(
        "contract-mutex-thread",
        "FUNCTION Lock(mutex AS Dispatch.Mutex) AS INTEGER OR Error
    RETURN Code(mutex.Lock(20000))
END FUNCTION

FUNCTION Unlock(mutex AS Dispatch.Mutex) AS INTEGER OR Error
    RETURN Code(mutex.Unlock())
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET mutex AS Dispatch.Mutex = NewMutex()
    LET locker AS Dispatch.Ticket = Sent(queue.Async(Lock, mutex))
    LET locked AS INTEGER OR Error = AWAIT(locker, 20000)
    LET next AS Dispatch.Ticket = Sent(queue.Async(Unlock, mutex))
    LET unlocked AS INTEGER OR Error = AWAIT(next, 20000)
    PRINT locked, unlocked, Code(mutex.Lock(1))
    LET other AS Dispatch.Ticket = Sent(queue.Async(Unlock, mutex))
    LET refused AS INTEGER OR Error = AWAIT(other, 20000)
    PRINT refused, Code(mutex.Unlock())",
        "0 7 0\n7 0\n",
    );
}

/// Contract: Barrier.
#[test]
fn the_end_of_a_task_that_holds_a_barrier_changes_no_round() {
    holds(
        "contract-barrier-end",
        "FUNCTION Ignore(barrier AS Dispatch.Barrier) AS INTEGER OR Error
    IF barrier IS Dispatch.Barrier THEN
        RETURN 0
    END IF
    RETURN 1
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(2))
    LET barrier AS Dispatch.Barrier = Parties(2)
    LET waiter AS Dispatch.Ticket = Sent(queue.Async(Meet, barrier, 20000))
    LET holder AS Dispatch.Ticket = Sent(queue.Async(Ignore, barrier))
    PRINT Code(holder.Wait(20000)), Code(waiter.Wait(20))
    PRINT barrier.Wait(20000) IS Error, Code(waiter.Wait(20000))
    LET alone AS BOOLEAN OR Error = barrier.Wait(5)
    IF alone IS Error THEN
        PRINT alone.Code
    END IF",
        "0 2\nFALSE 0\n2\n",
    );
}

/// Contract: Group, Semaphore.
#[test]
fn the_end_of_a_task_changes_no_count_and_no_permit() {
    holds(
        "contract-count-end",
        "FUNCTION Enter(group AS Dispatch.Group, semaphore AS Dispatch.Semaphore) AS INTEGER OR Error
    group.Enter()
    RETURN Code(semaphore.Acquire(20000))
END FUNCTION

FUNCTION Leave(group AS Dispatch.Group, semaphore AS Dispatch.Semaphore) AS INTEGER OR Error
    RETURN Code(group.Leave()) + Code(semaphore.Release())
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET group AS Dispatch.Group = NewGroup()
    LET semaphore AS Dispatch.Semaphore = Permits(1)
    queue.Async(Enter, group, semaphore)
    queue.Join(20000)
    PRINT Code(group.Wait(5)), Code(semaphore.Acquire(5))
    LET other AS Dispatch.Ticket = Sent(queue.Async(Leave, group, semaphore))
    LET result AS INTEGER OR Error = AWAIT(other, 20000)
    PRINT result, Code(group.Wait(5)), Code(semaphore.Acquire(5))",
        "2 2\n0 0 0\n",
    );
}
