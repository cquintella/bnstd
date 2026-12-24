// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNDispatch` core: queues, tickets, their lifecycle, and bounded workers.
//!
//! Locks are taken in one order, the queue's state before a ticket's, and no
//! job runs or is dropped while either is held: a job belongs to whoever
//! submitted it, and its end may release the queue itself.

#![allow(clippy::missing_errors_doc)]
#![allow(
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "DEC-55 tier 3"
)]

use crate::catalog::generated::dispatch as txt;
use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::Instant;

pub const PENDING: i32 = 0;
pub(crate) const RUNNING: i32 = 1;
pub const COMPLETED: i32 = 2;
pub const FAILED: i32 = 3;
pub const CANCELLED: i32 = 4;

pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/module_constants.rs"));
}
pub mod catalog;
pub mod error;
mod thread_budget;
pub use error::{
    DispatchFailure, auto_worker_count, barrier_parties, count, deadline, semaphore_permits,
    worker_count,
};
use thread_budget::ThreadPermit;

thread_local! {
    /// The address of the queue whose worker this thread is, else 0. A worker
    /// holds its queue's shared state, so no other queue can have the address.
    static WORKER_OF: Cell<usize> = const { Cell::new(0) };
}

type Job = Box<dyn FnOnce() + Send>;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits on `wake` until `deadline`; `None` when it has passed.
fn wait_until<'a, T>(
    wake: &Condvar,
    guard: MutexGuard<'a, T>,
    deadline: Instant,
) -> Option<MutexGuard<'a, T>> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return None;
    }
    let (guard, _) = wake
        .wait_timeout(guard, remaining)
        .unwrap_or_else(PoisonError::into_inner);
    Some(guard)
}

#[derive(Clone)]
pub struct Queue {
    inner: Arc<QueueInner>,
}

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

/// The holders' side of a queue: its last release ends the queue.
struct QueueInner {
    shared: Arc<QueueShared>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

/// What the workers and the tickets need of a queue. It owns no thread, so its
/// last release may happen on a worker.
struct QueueShared {
    state: Mutex<QueueState>,
    /// A worker waits here for a job, or for the queue to close.
    work: Condvar,
    /// `join` and `close` wait here for the tasks and the workers to end.
    idle: Condvar,
}

struct QueueState {
    closed: bool,
    /// The accepted jobs no worker took, oldest first.
    pending: VecDeque<(Arc<TicketInner>, Job)>,
    running: usize,
    /// Workers that have not ended.
    live_workers: usize,
}

impl QueueShared {
    fn address(self: &Arc<Self>) -> usize {
        Arc::as_ptr(self).addr()
    }

    /// Refuses new work and cancels what has not started. The caller drops the
    /// jobs, with no lock held.
    #[must_use]
    fn cancel_all(&self) -> VecDeque<(Arc<TicketInner>, Job)> {
        let mut state = locked(&self.state);
        state.closed = true;
        let pending = std::mem::take(&mut state.pending);
        for (ticket, _) in &pending {
            ticket.end(CANCELLED);
        }
        drop(state);
        self.work.notify_all();
        self.idle.notify_all();
        pending
    }

    /// The next job, marked running; `None` once the queue is closed.
    fn next_job(&self) -> Option<(Arc<TicketInner>, Job)> {
        let mut state = locked(&self.state);
        loop {
            if let Some((ticket, job)) = state.pending.pop_front() {
                locked(&ticket.state).status = RUNNING;
                state.running += 1;
                return Some((ticket, job));
            }
            if state.closed {
                return None;
            }
            state = self
                .work
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn work(self: &Arc<Self>) {
        WORKER_OF.with(|queue| queue.set(self.address()));
        while let Some((ticket, job)) = self.next_job() {
            let ended = catch_unwind(AssertUnwindSafe(job));
            ticket.end(if ended.is_ok() { COMPLETED } else { FAILED });
            // Released first: it may be the last one, and `join` returns when
            // no task runs.
            drop(ticket);
            locked(&self.state).running -= 1;
            self.idle.notify_all();
        }
    }

    /// Waits until `done` holds of the queue.
    fn wait_for(
        &self,
        deadline: Instant,
        timeout_ms: i128,
        done: impl Fn(&QueueState) -> bool,
    ) -> Result<(), DispatchFailure> {
        let mut state = locked(&self.state);
        while !done(&state) {
            state = wait_until(&self.idle, state, deadline)
                .ok_or(DispatchFailure::Timeout { ms: timeout_ms })?;
        }
        Ok(())
    }
}

impl QueueState {
    fn is_idle(&self) -> bool {
        self.pending.is_empty() && self.running == 0
    }
}

impl Queue {
    /// A queue of `workers` threads, all of them started.
    pub fn new(workers: i128) -> Result<Self, DispatchFailure> {
        let count = worker_count(workers)?;
        let permits = ThreadPermit::reserve(count)?;
        let shared = Arc::new(QueueShared {
            state: Mutex::new(QueueState {
                closed: false,
                pending: VecDeque::new(),
                running: 0,
                live_workers: 0,
            }),
            work: Condvar::new(),
            idle: Condvar::new(),
        });
        // Dropping `queue` on a failure ends the workers already started.
        let queue = Self {
            inner: Arc::new(QueueInner {
                shared: Arc::clone(&shared),
                workers: Mutex::new(Vec::with_capacity(count)),
            }),
        };
        for permit in permits {
            let worker = Worker::enter(Arc::clone(&shared), permit);
            let started = std::thread::Builder::new()
                .name("bn-dispatch".into())
                .spawn(move || worker.shared.work())
                .map_err(|_| {
                    DispatchFailure::Unavailable(txt::MSG_THE_SYSTEM_REFUSES_ANOTHER_THREAD)
                })?;
            locked(&queue.inner.workers).push(started);
        }
        Ok(queue)
    }

    /// Accepts `job`, which a worker runs after every job accepted before it
    /// has started.
    pub fn submit<F>(&self, job: F) -> Result<Ticket, DispatchFailure>
    where
        F: FnOnce() + Send + 'static,
    {
        let shared = &self.inner.shared;
        let limit = bn_limits::dispatch_limits().pending_tickets_max;
        let ticket = Arc::new(TicketInner {
            state: Mutex::new(TicketState {
                status: PENDING,
                closed: false,
            }),
            wake: Condvar::new(),
            queue: Arc::downgrade(shared),
        });
        let mut state = locked(&shared.state);
        // `job` outlives the lock on a refusal: a parameter drops after a local.
        if state.closed {
            return Err(DispatchFailure::Closed("queue"));
        }
        if state.pending.len() >= limit {
            return Err(DispatchFailure::Saturated { pending: limit });
        }
        state
            .pending
            .push_back((Arc::clone(&ticket), Box::new(job)));
        drop(state);
        shared.work.notify_one();
        Ok(Ticket { inner: ticket })
    }

    pub fn join(&self, timeout_ms: i128) -> Result<(), DispatchFailure> {
        let deadline = self.deadline_of_a_wait(timeout_ms)?;
        self.inner
            .shared
            .wait_for(deadline, timeout_ms, QueueState::is_idle)
    }

    pub fn close(&self, timeout_ms: i128) -> Result<(), DispatchFailure> {
        let deadline = self.deadline_of_a_wait(timeout_ms)?;
        let shared = &self.inner.shared;
        drop(shared.cancel_all());
        shared.wait_for(deadline, timeout_ms, |state| state.live_workers == 0)?;
        // They have left their loop, so each join is short.
        let workers = std::mem::take(&mut *locked(&self.inner.workers));
        for worker in workers {
            let _ = worker.join();
        }
        Ok(())
    }

    /// A worker of this queue would wait for itself.
    fn deadline_of_a_wait(&self, timeout_ms: i128) -> Result<Instant, DispatchFailure> {
        if self.inner.is_own_worker() {
            return Err(DispatchFailure::SelfWait);
        }
        deadline(timeout_ms)
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        locked(&self.inner.shared.state).closed
    }
}

impl QueueInner {
    fn is_own_worker(&self) -> bool {
        WORKER_OF.with(Cell::get) == self.shared.address()
    }
}

impl Drop for QueueInner {
    /// The last release ends the queue as `close` does, without a limit on the
    /// wait. On one of its own workers it joins no thread: that worker would
    /// wait for itself, or for a task that waits for its ticket; the workers
    /// end when they find the queue closed.
    fn drop(&mut self) {
        drop(self.shared.cancel_all());
        let own_worker = self.is_own_worker();
        let workers = std::mem::take(&mut *locked(&self.workers));
        if own_worker {
            return;
        }
        for worker in workers {
            let _ = worker.join();
        }
    }
}

/// One worker thread, from before it starts until it ends or fails to start.
struct Worker {
    shared: Arc<QueueShared>,
    permit: Option<ThreadPermit>,
}

impl Worker {
    fn enter(shared: Arc<QueueShared>, permit: ThreadPermit) -> Self {
        locked(&shared.state).live_workers += 1;
        Self {
            shared,
            permit: Some(permit),
        }
    }
}

impl Drop for Worker {
    /// The thread is given back before `close` can see that the worker ended.
    fn drop(&mut self) {
        self.permit = None;
        locked(&self.shared.state).live_workers -= 1;
        self.shared.idle.notify_all();
    }
}

#[derive(Clone)]
pub struct Ticket {
    inner: Arc<TicketInner>,
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ticket")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

struct TicketInner {
    state: Mutex<TicketState>,
    wake: Condvar,
    queue: Weak<QueueShared>,
}

struct TicketState {
    status: i32,
    closed: bool,
}

impl TicketInner {
    fn end(&self, status: i32) {
        locked(&self.state).status = status;
        self.wake.notify_all();
    }
}

impl Ticket {
    #[must_use]
    pub fn status(&self) -> i32 {
        locked(&self.inner.state).status
    }

    /// Waits for the end of the task: `Ok` when its job returned.
    pub fn wait(&self, timeout_ms: i128) -> Result<(), DispatchFailure> {
        let deadline = deadline(timeout_ms)?;
        let mut state = locked(&self.inner.state);
        loop {
            if state.closed {
                return Err(DispatchFailure::Closed("ticket"));
            }
            match state.status {
                COMPLETED => return Ok(()),
                FAILED => return Err(DispatchFailure::panicked()),
                CANCELLED => return Err(DispatchFailure::Cancelled),
                _ => {}
            }
            state = wait_until(&self.inner.wake, state, deadline)
                .ok_or(DispatchFailure::Timeout { ms: timeout_ms })?;
        }
    }

    /// Takes a pending job off its queue, which frees its place and what it
    /// holds at once.
    pub fn cancel(&self) -> Result<bool, DispatchFailure> {
        let queue = self.inner.queue.upgrade();
        let mut state = queue.as_ref().map(|queue| locked(&queue.state));
        if locked(&self.inner.state).closed {
            return Err(DispatchFailure::Closed("ticket"));
        }
        let job = state.as_mut().and_then(|state| {
            let place = state
                .pending
                .iter()
                .position(|(ticket, _)| Arc::ptr_eq(ticket, &self.inner))?;
            state.pending.remove(place)
        });
        if job.is_some() {
            self.inner.end(CANCELLED);
        }
        drop(state);
        if let Some(queue) = &queue {
            queue.idle.notify_all();
        }
        // The job goes last, with no lock held.
        Ok(job.is_some())
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        matches!(self.status(), COMPLETED | FAILED | CANCELLED)
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        locked(&self.inner.state).closed
    }

    /// Releases the ticket for its holders. The queue owns the task: a pending
    /// one still runs, and `Queue::join` waits for it.
    pub fn close(&self) {
        locked(&self.inner.state).closed = true;
        self.inner.wake.notify_all();
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
