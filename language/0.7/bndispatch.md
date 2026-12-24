# BNDispatch Standard Library (0.6.5)

`BNDispatch` is an explicitly imported external module. `ASYNC` and `AWAIT`
submit work to its queues and wait for their tickets ([0.7.md](https://github.com/cquintella/BasicNext/blob/main/language/0.7/0.7.md),
"Bounded `ASYNC`/`AWAIT`"). This file specifies the classes and their
failures; both backends implement it.

```basic
IMPORT BNDispatch AS Dispatch
```

## Bounds

| Bound | Value |
| --- | --- |
| Workers of a `Concurrent` queue | 1 through 64 |
| Pending tickets per queue | 1024 |
| Queue threads of a program | 256, the workers of all its live queues together |
| Barrier parties | 1 through 64 |
| Semaphore permits | 1 through 1024 |
| Every `timeoutMs` argument | 1 through 60,000 milliseconds |

A value outside its bound is an `Error` (`INVALID_ARGUMENT`) at run time; a
queue that would pass the 256 threads is `UNAVAILABLE` (BDFL decision,
2026-12-23). An
`AWAIT` timeout written as a literal outside 1 through 60,000 is a static
error (`AWAIT_TIMEOUT`).

## Queue and Ticket

| Member | Result | Rule |
| --- | --- | --- |
| `Queue.Serial()` | `Queue OR Error` | one worker |
| `Queue.Concurrent(workers)` | `Queue OR Error` | `workers` within bounds |
| `Queue.Auto()` | `Queue OR Error` | one worker per available processor, at most 64 |
| `queue.Async(Fn, args…)`, `ASYNC queue Fn(args…)` | `Ticket OR Error` | `CLOSED` on a closed queue; `SATURATED` when 1024 tickets are pending |
| `queue.Join(timeoutMs)` | `VOID OR Error` | waits until every ticket is done |
| `queue.Close(timeoutMs)` | `VOID OR Error` | cancels pending tickets, then waits for running ones; running work is not killed. After a `TIMEOUT` the queue stays closed, and `Close` can be called again to keep waiting |
| `ticket.Wait(timeoutMs)`, `AWAIT ticket(timeoutMs)` | `VOID OR Error` / `T OR Error` | the worker's result, or the failure below |
| `ticket.Cancel()` | `BOOLEAN OR Error` | `TRUE` when the ticket was pending and is now cancelled; `FALSE` when it already ran |
| `ticket.Error()` | `Error OR NA` | the `Error` the worker returned, unchanged; `NA` otherwise, a run-time diagnostic included: the worker returned no `Error` |
| `ticket.Status()` | `INTEGER` | 0 pending, 1 running, 2 completed, 3 failed, 4 cancelled |
| `ticket.IsDone()` | `BOOLEAN` | completed, failed, or cancelled |
| `ticket.Close()` | `VOID` | releases the ticket and leaves its task as it is: a pending one still runs; `Wait`, `Cancel`, and `AWAIT` on it are then `CLOSED`, while `Status`, `IsDone`, and `Error` still answer for the task |

The queue owns the tasks it accepted; a ticket only observes and controls one.
The release of the last reference to a ticket has the effect of
`ticket.Close()`: `queue.Async(Fn)` whose result is not kept still runs `Fn`,
and `queue.Join` waits for it. Only `ticket.Cancel()`, `queue.Close`, and the
end of the queue cancel a pending task. (BDFL decision, 2026-12-23.)

Tasks start in the order in which the queue accepted them. With one worker they
also end in that order; with more, nothing orders their ends. (BDFL decision,
2026-12-23.)

The rules of `AWAIT` are those of [0.7.md](https://github.com/cquintella/BasicNext/blob/main/language/0.7/0.7.md), "Bounded
`ASYNC`/`AWAIT`", and hold for a ticket as for a core `Task`:

- The result type `T` of a worker is `VOID`, `INTEGER`, `FLOAT`, `STRING`, or
  `BOOLEAN`. Submitting a function with any other result, declared `ASYNC` or
  not, is a static error (`ASYNC_RETURN_TYPE`).
- What a task prints is held until an `AWAIT` forwards it or the program ends.
  No other member forwards it, `ticket.Wait` and `queue.Join` included.

A worker may not `Join` or `Close` its own queue (`INVALID_STATE`): it would
wait for itself.

## Synchronization

| Member | Result | Rule |
| --- | --- | --- |
| `Group.New()` | `Group OR Error` | a counter starting at 0 |
| `group.Enter()` | `VOID` | adds 1 |
| `group.Leave()` | `VOID OR Error` | subtracts 1; `INVALID_STATE` when the count is 0 |
| `group.Wait(timeoutMs)` | `VOID OR Error` | waits until the count is 0 |
| `Barrier.New(parties)` | `Barrier OR Error` | `parties` within bounds |
| `barrier.Wait(timeoutMs)` | `BOOLEAN OR Error` | returns when `parties` callers have arrived: `TRUE` for the last to arrive, `FALSE` for the others. A timeout breaks the round: every caller waiting in it gets `TIMEOUT`, and the next call starts a new round |
| `Semaphore.New(permits)` | `Semaphore OR Error` | `permits` within bounds, all available |
| `semaphore.Acquire(timeoutMs)` | `VOID OR Error` | takes one permit, waiting while none is available |
| `semaphore.Release()` | `VOID OR Error` | returns one permit; `INVALID_STATE` when all `permits` are already available |
| `Mutex.New()` | `Mutex OR Error` | unlocked |
| `mutex.Lock(timeoutMs)` | `VOID OR Error` | waits while it is locked, including by the caller (not re-entrant) |
| `mutex.Unlock()` | `VOID OR Error` | `INVALID_STATE` unless the calling task holds the lock |

No order is promised among the callers that wait for a `Mutex` or a
`Semaphore`: a later caller may be served first, and the timeout bounds the
wait of each. (BDFL decision, 2026-12-23.)

## Sharing between tasks (0.6.5)

A task runs on its own copy of the module and shares nothing with the code
that submitted it ([0.7.md](https://github.com/cquintella/BasicNext/blob/main/language/0.7/0.7.md), "Isolation and conformance"), except
the values of this module's classes: `Queue`, `Ticket`, `Group`, `Barrier`,
`Semaphore`, `Mutex`. Passed as an argument of a task, such a value names
the same queue, ticket, or primitive in the worker; tasks coordinate through
it. (BDFL decision, 2026-10-15.)

- **Lifetime.** A queue, ticket, or primitive lives while a copy holds it:
  the program's, or that of a task it was passed to. The end of a task
  releases what its copy holds, and the last copy to release it ends it; a
  queue then ends as `Close` does (pending tickets cancelled, running ones
  finish). That release waits for the running tasks without a limit, except on
  a worker of the queue itself, which cannot wait for itself; call
  `queue.Close(timeoutMs)` first to bound the wait. (BDFL decision,
  2026-12-23.)
- **Ticket.** A ticket passed to a task can be waited on, awaited,
  cancelled, or closed there, with the rules above; it is one ticket, so
  `Close` in any copy closes it for every holder.
- **Mutex.** When a task ends — its function returns or fails — while it
  holds a `Mutex`, the end of its copy unlocks it, as the end of a process
  releases its locks; the next `Lock` succeeds. The holder is the task, not
  the thread that ran it. (BDFL decision, 2026-10-15.)
- **Barrier.** `parties` counts calls to `Wait`, not the copies that hold
  the barrier: the end of a task that holds it does not change the round,
  and a round that cannot complete ends at its timeout (`TIMEOUT` for every
  caller waiting in it). (BDFL decision, 2026-10-15.)
- **Group, Semaphore.** A group's count and a semaphore's permits belong to
  no task (any task may `Leave` or `Release`), so the end of a task changes
  neither.

## Errors

`Code` of a BNDispatch `Error` ([error.md](https://github.com/cquintella/BasicNext/blob/main/language/0.7/error.md)) is one of these
`INTEGER` constants of the module (`Dispatch.TIMEOUT` under
`IMPORT BNDispatch AS Dispatch`). `Operation` names the member
(`BNDispatch.Semaphore.Release`) and `Domain` is `BNDispatch`. A failure of
`AWAIT` itself belongs to the core: its `Domain` is `CORE.Task` and its
`Operation` is `AWAIT` ([0.7.md](https://github.com/cquintella/BasicNext/blob/main/language/0.7/0.7.md), "Typed `AWAIT`"), with the same
codes. `ticket.Wait` is a member of this module, not an `AWAIT`.

| Constant | Value | When |
| --- | ---: | --- |
| `INVALID_ARGUMENT` | 1 | A worker count, barrier parties, semaphore permits, or timeout outside its bound; an `AWAIT` into a type that is not the task's |
| `TIMEOUT` | 2 | `AWAIT`, `Wait`, `Join`, `Close`, `Acquire`, or `Lock` ran past its timeout |
| `CLOSED` | 3 | Submitting to a closed queue; waiting on, cancelling, or awaiting a closed ticket |
| `SATURATED` | 4 | The queue already holds 1024 pending tickets |
| `CANCELLED` | 5 | Waiting on a ticket that was cancelled |
| `TASK_FAILED` | 6 | The worker returned an `Error`; `Cause` carries its code and message, and `ticket.Error()` returns it unchanged. Also a worker that a run-time diagnostic ended; `Cause` carries the diagnostic |
| `INVALID_STATE` | 7 | `Group.Leave` at 0, `Semaphore.Release` with every permit available, `Mutex.Unlock` by a task that does not hold it, a queue joined or closed from its own worker |
| `UNAVAILABLE` | 8 | The system cannot provide the operation: no processor count for `Queue.Auto()`, a queue past the 256 threads or refused a thread by the system, no memory to copy a result |
| `STOPPED` | 9 | `AWAIT` of a task that ran `STOP` (0.7.md, "`STOP`"); `Message` names the stop code |
