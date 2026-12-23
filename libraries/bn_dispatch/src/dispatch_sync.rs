// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(clippy::missing_errors_doc)] // Every failure is a `DispatchFailure` (dispatch_error.rs).

//! `BNDispatch` synchronization (`language/0.6/bndispatch.md`
//! "Synchronization"): the one implementation of `Group`, `Barrier`,
//! `Semaphore`, and `Mutex`, used by the interpreter provider and the C ABI.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::ThreadId;
use std::time::Instant;

pub use bn_core_dispatch::{
    DispatchFailure, auto_worker_count, barrier_parties, deadline, semaphore_permits, worker_count,
};

#[derive(Default)]
pub struct DispatchGroup {
    state: Mutex<usize>,
    wake: Condvar,
}

impl std::fmt::Debug for DispatchGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DispatchGroup").finish_non_exhaustive()
    }
}
impl DispatchGroup {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn enter(&self) {
        *self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
    }
    pub fn leave(&self) -> Result<(), DispatchFailure> {
        let mut count = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *count == 0 {
            return Err(DispatchFailure::GroupUnderflow);
        }
        *count -= 1;
        self.wake.notify_all();
        Ok(())
    }
    pub fn wait(&self, timeout_ms: i128) -> Result<(), DispatchFailure> {
        let deadline = deadline(timeout_ms)?;
        let mut count = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while *count != 0 {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(DispatchFailure::Timeout { ms: timeout_ms });
            }
            (count, _) = self
                .wake
                .wait_timeout(count, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        Ok(())
    }
}

const ROUND_PENDING: u8 = 0;
const ROUND_COMPLETED: u8 = 1;
const ROUND_TIMED_OUT: u8 = 2;

pub struct Barrier {
    parties: usize,
    state: Mutex<BarrierState>,
    wake: Condvar,
}

struct BarrierState {
    arrived: usize,
    round: Arc<AtomicU8>,
}

impl std::fmt::Debug for Barrier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Barrier")
            .field("parties", &self.parties)
            .finish_non_exhaustive()
    }
}
impl Barrier {
    /// # Errors
    ///
    /// [`DispatchFailure::OutOfRange`] outside 1 through the worker maximum.
    pub fn new(parties: i128) -> Result<Self, DispatchFailure> {
        let parties = barrier_parties(parties)?;
        Ok(Self {
            parties,
            state: Mutex::new(BarrierState {
                arrived: 0,
                round: Arc::new(AtomicU8::new(ROUND_PENDING)),
            }),
            wake: Condvar::new(),
        })
    }

    pub fn wait(&self, timeout_ms: i128) -> Result<bool, DispatchFailure> {
        self.wait_with_hooks(timeout_ms, || {}, || {})
    }

    /// Waits on the barrier with optional deterministic test hooks invoked
    /// immediately after entering the round (before sleeping) and immediately
    /// after waking (after releasing the mutex, before reading the round result).
    pub fn wait_with_hooks(
        &self,
        timeout_ms: i128,
        on_entered: impl FnOnce(),
        on_after_wake: impl FnOnce(),
    ) -> Result<bool, DispatchFailure> {
        let deadline = deadline(timeout_ms)?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let my_round = Arc::clone(&state.round);
        state.arrived += 1;
        if state.arrived == self.parties {
            my_round.store(ROUND_COMPLETED, Ordering::Release);
            state.arrived = 0;
            state.round = Arc::new(AtomicU8::new(ROUND_PENDING));
            self.wake.notify_all();
            return Ok(true);
        }
        on_entered();
        while my_round.load(Ordering::Acquire) == ROUND_PENDING {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                my_round.store(ROUND_TIMED_OUT, Ordering::Release);
                state.arrived = 0;
                state.round = Arc::new(AtomicU8::new(ROUND_PENDING));
                self.wake.notify_all();
                return Err(DispatchFailure::Timeout { ms: timeout_ms });
            }
            (state, _) = self
                .wake
                .wait_timeout(state, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        drop(state);
        on_after_wake();
        if my_round.load(Ordering::Acquire) == ROUND_TIMED_OUT {
            Err(DispatchFailure::Timeout { ms: timeout_ms })
        } else {
            Ok(false)
        }
    }
}

pub struct DispatchSemaphore {
    state: Mutex<SemaphoreState>,
    wake: Condvar,
}

struct SemaphoreState {
    initial: usize,
    available: usize,
}

impl std::fmt::Debug for DispatchSemaphore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DispatchSemaphore").finish_non_exhaustive()
    }
}
impl DispatchSemaphore {
    /// # Errors
    ///
    /// [`DispatchFailure::OutOfRange`] outside 1 through the pending-ticket
    /// maximum.
    pub fn new(permits: i128) -> Result<Self, DispatchFailure> {
        let permits = semaphore_permits(permits)?;
        Ok(Self {
            state: Mutex::new(SemaphoreState {
                initial: permits,
                available: permits,
            }),
            wake: Condvar::new(),
        })
    }
    pub fn acquire(&self, timeout_ms: i128) -> Result<(), DispatchFailure> {
        let deadline = deadline(timeout_ms)?;
        let mut permits = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while permits.available == 0 {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(DispatchFailure::Timeout { ms: timeout_ms });
            }
            (permits, _) = self
                .wake
                .wait_timeout(permits, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        permits.available -= 1;
        Ok(())
    }
    pub fn release(&self) -> Result<(), DispatchFailure> {
        let mut permits = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if permits.available == permits.initial {
            return Err(DispatchFailure::ReleaseWithEveryPermit {
                permits: permits.initial,
            });
        }
        permits.available += 1;
        self.wake.notify_one();
        Ok(())
    }
}

#[derive(Default)]
pub struct DispatchMutex {
    state: Mutex<Option<ThreadId>>,
    wake: Condvar,
}

impl std::fmt::Debug for DispatchMutex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DispatchMutex").finish_non_exhaustive()
    }
}

impl DispatchMutex {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn lock(&self, timeout_ms: i128) -> Result<(), DispatchFailure> {
        let deadline = deadline(timeout_ms)?;
        let mut locked = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while locked.is_some() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(DispatchFailure::Timeout { ms: timeout_ms });
            }
            (locked, _) = self
                .wake
                .wait_timeout(locked, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *locked = Some(std::thread::current().id());
        Ok(())
    }
    pub fn unlock(&self) -> Result<(), DispatchFailure> {
        let mut locked = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *locked != Some(std::thread::current().id()) {
            return Err(DispatchFailure::NotOwner);
        }
        *locked = None;
        self.wake.notify_one();
        Ok(())
    }
    pub fn unlock_if_held_by(&self, thread_id: ThreadId) {
        let mut locked = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *locked == Some(thread_id) {
            *locked = None;
            self.wake.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_error::DispatchFailure;
    use std::time::Duration;

    #[test]
    fn barrier_timeout_releases_the_next_generation() {
        let barrier = Barrier::new(2).expect("valid barrier");
        assert_eq!(barrier.wait(1), Err(DispatchFailure::Timeout { ms: 1 }));
        assert_eq!(barrier.wait(1), Err(DispatchFailure::Timeout { ms: 1 }));
    }

    #[test]
    fn semaphore_and_mutex_honor_timeout_bounds() {
        let semaphore = DispatchSemaphore::new(1).expect("valid semaphore");
        semaphore.acquire(1).expect("first permit");
        assert_eq!(
            semaphore.acquire(1),
            Err(DispatchFailure::Timeout { ms: 1 })
        );
        semaphore.release().expect("release first permit");
        let mutex = DispatchMutex::new();
        mutex.lock(1).expect("first lock");
        assert_eq!(mutex.lock(1), Err(DispatchFailure::Timeout { ms: 1 }));
        mutex.unlock().expect("owner unlock");
    }

    #[test]
    fn barrier_timeout_breaks_generation_for_concurrent_waiters() {
        // Three parties, two waiters: the barrier cannot complete, so the only
        // way the long-waiting worker returns early is the broken generation.
        let barrier = std::sync::Arc::new(Barrier::new(3).expect("valid barrier"));
        let worker_barrier = std::sync::Arc::clone(&barrier);
        let worker = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            (worker_barrier.wait(5_000), started.elapsed())
        });
        // Wait on the barrier's own state, not on scheduler timing, until the
        // worker has arrived in the current generation.
        while barrier
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .arrived
            == 0
        {
            std::thread::yield_now();
        }
        assert_eq!(barrier.wait(50), Err(DispatchFailure::Timeout { ms: 50 }));
        let (outcome, elapsed) = worker.join().expect("barrier worker");
        assert_eq!(outcome, Err(DispatchFailure::Timeout { ms: 5_000 }));
        assert!(
            elapsed < Duration::from_secs(4),
            "worker must be released by the broken generation, not its own timeout: {elapsed:?}"
        );
    }

    #[test]
    fn semaphore_rejects_release_above_initial_capacity() {
        let semaphore = DispatchSemaphore::new(1).expect("valid semaphore");
        semaphore.acquire(1).expect("consume initial permit");
        semaphore.release().expect("first release");
        assert_eq!(
            semaphore.release(),
            Err(DispatchFailure::ReleaseWithEveryPermit { permits: 1 })
        );
        semaphore
            .acquire(1)
            .expect("original permit remains available");
    }

    #[test]
    fn mutex_rejects_unlock_by_a_different_thread() {
        let mutex = std::sync::Arc::new(DispatchMutex::new());
        mutex.lock(100).expect("owner lock");
        let foreign_mutex = std::sync::Arc::clone(&mutex);
        let foreign = std::thread::spawn(move || foreign_mutex.unlock());
        assert_eq!(
            foreign.join().expect("foreign unlock thread"),
            Err(DispatchFailure::NotOwner)
        );
        mutex.unlock().expect("owner unlock");
    }

    #[test]
    fn group_rejects_leave_without_a_matching_enter() {
        let group = DispatchGroup::new();
        assert_eq!(group.leave(), Err(DispatchFailure::GroupUnderflow));
        group.enter();
        group.leave().expect("matching leave");
    }
}
