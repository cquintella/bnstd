// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bndispatch.md`, "Synchronization", one test per line.

mod contract;

use contract::holds;

/// Contract: `Group.New()`
/// Contract: `group.Enter()`
/// Contract: `group.Leave()`
/// Contract: `group.Wait(timeoutMs)`
#[test]
fn a_group_counts_from_0_and_wait_returns_at_0() {
    holds(
        "contract-group",
        "FUNCTION Leave(started AS Dispatch.Semaphore, gate AS Dispatch.Semaphore, group AS Dispatch.Group) AS INTEGER OR Error
    started.Release()
    gate.Acquire(20000)
    RETURN Code(group.Leave())
END FUNCTION",
        "    LET group AS Dispatch.Group = NewGroup()
    PRINT Code(group.Wait(1)), Code(group.Leave())
    group.Enter()
    group.Enter()
    PRINT Code(group.Wait(5)), Code(group.Leave()), Code(group.Wait(5))
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    queue.Async(Leave, started, gate, group)
    started.Acquire(20000)
    gate.Release()
    PRINT Code(group.Wait(20000)), Code(group.Leave())",
        "0 7\n2 0 2\n0 7\n",
    );
}

/// Contract: `barrier.Wait(timeoutMs)`
#[test]
fn a_barrier_releases_its_parties_and_one_is_the_last() {
    holds(
        "contract-barrier",
        "FUNCTION Last(barrier AS Dispatch.Barrier) AS INTEGER OR Error
    LET lasts AS INTEGER = 0
    FOR round AS INTEGER = 1 TO 50
        LET met AS BOOLEAN OR Error = barrier.Wait(20000)
        IF met IS Error THEN
            RETURN met
        END IF
        IF met THEN
            lasts = lasts + 1
        END IF
    END FOR
    RETURN lasts
END FUNCTION

FUNCTION Value(ticket AS Dispatch.Ticket) AS INTEGER
    LET result AS INTEGER OR Error = AWAIT(ticket, 30000)
    IF result IS Error THEN
        RETURN -1000
    END IF
    RETURN result
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(3))
    LET barrier AS Dispatch.Barrier = Parties(3)
    LET a AS Dispatch.Ticket = Sent(queue.Async(Last, barrier))
    LET b AS Dispatch.Ticket = Sent(queue.Async(Last, barrier))
    LET c AS Dispatch.Ticket = Sent(queue.Async(Last, barrier))
    PRINT Value(a) + Value(b) + Value(c)
    PRINT Parties(1).Wait(1)",
        "50\nTRUE\n",
    );
}

/// Contract: `barrier.Wait(timeoutMs)`
#[test]
fn a_barrier_timeout_breaks_the_round_for_every_waiter() {
    holds(
        "contract-barrier-timeout",
        "FUNCTION Arrive(started AS Dispatch.Semaphore, barrier AS Dispatch.Barrier) AS INTEGER OR Error
    started.Release()
    LET met AS BOOLEAN OR Error = barrier.Wait(20000)
    IF met IS Error THEN
        RETURN met.Code
    END IF
    RETURN 0
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(2))
    LET started AS Dispatch.Semaphore = Closed()
    LET barrier AS Dispatch.Barrier = Parties(3)
    LET other AS Dispatch.Ticket = Sent(queue.Async(Arrive, started, barrier))
    started.Acquire(20000)
    LET mine AS BOOLEAN OR Error = barrier.Wait(500)
    IF mine IS Error THEN
        PRINT \"mine\", mine.Code
    END IF
    LET broken AS INTEGER OR Error = AWAIT(other, 5000)
    PRINT \"other\", broken
    queue.Async(Meet, barrier, 20000)
    queue.Async(Meet, barrier, 20000)
    PRINT \"next round\", barrier.Wait(20000) IS Error",
        "mine 2\nother 2\nnext round FALSE\n",
    );
}

/// Contract: `semaphore.Acquire(timeoutMs)`
/// Contract: `semaphore.Release()`
#[test]
fn a_semaphore_gives_each_permit_once_and_waits_for_the_next() {
    holds(
        "contract-semaphore",
        "FUNCTION Take(started AS Dispatch.Semaphore, semaphore AS Dispatch.Semaphore) AS INTEGER OR Error
    started.Release()
    RETURN Code(semaphore.Acquire(20000))
END FUNCTION",
        "    LET semaphore AS Dispatch.Semaphore = Permits(2)
    PRINT Code(semaphore.Release())
    PRINT Code(semaphore.Acquire(1)), Code(semaphore.Acquire(1)), Code(semaphore.Acquire(5))
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET waiter AS Dispatch.Ticket = Sent(queue.Async(Take, started, semaphore))
    started.Acquire(20000)
    PRINT Code(waiter.Wait(20)), Code(semaphore.Release())
    LET taken AS INTEGER OR Error = AWAIT(waiter, 20000)
    PRINT taken, Code(semaphore.Release()), Code(semaphore.Release()), Code(semaphore.Release())",
        "7\n0 0 2\n2 0\n0 0 0 7\n",
    );
}

/// Contract: `Mutex.New()`
/// Contract: `mutex.Lock(timeoutMs)`
/// Contract: `mutex.Unlock()`
#[test]
fn a_mutex_starts_unlocked_is_not_reentrant_and_only_its_holder_unlocks_it() {
    holds(
        "contract-mutex",
        "FUNCTION Try(mutex AS Dispatch.Mutex) AS INTEGER OR Error
    RETURN Code(mutex.Unlock()) * 10 + Code(mutex.Lock(5))
END FUNCTION",
        "    LET mutex AS Dispatch.Mutex = NewMutex()
    PRINT Code(mutex.Unlock()), Code(mutex.Lock(1)), Code(mutex.Lock(5))
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET other AS Dispatch.Ticket = Sent(queue.Async(Try, mutex))
    LET result AS INTEGER OR Error = AWAIT(other, 20000)
    PRINT result, Code(mutex.Unlock()), Code(mutex.Unlock()), Code(mutex.Lock(1))",
        "7 0 2\n72 0 7 0\n",
    );
}

/// Contract: `mutex.Lock(timeoutMs)`
#[test]
fn a_mutex_has_one_holder_at_a_time() {
    holds(
        "contract-mutex-exclusion",
        "FUNCTION Enter(mutex AS Dispatch.Mutex, alone AS Dispatch.Semaphore) AS INTEGER OR Error
    LET shared AS INTEGER = 0
    FOR n AS INTEGER = 1 TO 200
        IF Code(mutex.Lock(20000)) <> 0 THEN
            RETURN -1
        END IF
        IF Code(alone.Acquire(1)) <> 0 THEN
            shared = shared + 1
        ELSE
            alone.Release()
        END IF
        mutex.Unlock()
    END FOR
    RETURN shared
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Concurrent(4))
    LET mutex AS Dispatch.Mutex = NewMutex()
    LET alone AS Dispatch.Semaphore = Permits(1)
    LET a AS Dispatch.Ticket = Sent(queue.Async(Enter, mutex, alone))
    LET b AS Dispatch.Ticket = Sent(queue.Async(Enter, mutex, alone))
    LET c AS Dispatch.Ticket = Sent(queue.Async(Enter, mutex, alone))
    LET d AS Dispatch.Ticket = Sent(queue.Async(Enter, mutex, alone))
    LET ra AS INTEGER OR Error = AWAIT(a, 60000)
    LET rb AS INTEGER OR Error = AWAIT(b, 60000)
    LET rc AS INTEGER OR Error = AWAIT(c, 60000)
    LET rd AS INTEGER OR Error = AWAIT(d, 60000)
    PRINT ra, rb, rc, rd",
        "0 0 0 0\n",
    );
}
