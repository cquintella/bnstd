// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Bounded stress of the queue's waits and of its last release. A wait that
//! lasts its whole timeout while every ticket is done lost a wakeup.

#![allow(clippy::expect_used, reason = "integration test")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Once};
use std::time::{Duration, Instant};

use bn_core_dispatch::{CANCELLED, COMPLETED, DispatchFailure, Queue};

const ROUNDS: usize = 100_000;
const TIMEOUT_MS: i128 = 2_000;
/// A wait on finished work ends far below this, even on a loaded machine.
const LOST_WAKEUP: Duration = Duration::from_millis(1_500);
const TASK_LIMIT: Duration = Duration::from_secs(10);

static PANICS: AtomicUsize = AtomicUsize::new(0);

/// Counts every panic of the process: one inside a worker reaches no caller.
fn count_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICS.fetch_add(1, Ordering::SeqCst);
            previous(info);
        }));
    });
}

#[test]
fn join_wakes_when_the_last_ticket_ends() {
    let queue = queue_after_the_ended(2);
    for round in 0..ROUNDS {
        queue.submit(|| {}).expect("ticket");
        let started = Instant::now();
        assert_eq!(queue.join(TIMEOUT_MS), Ok(()), "round {round}");
        assert!(started.elapsed() < LOST_WAKEUP, "round {round}");
    }
}

#[test]
fn close_wakes_when_the_running_ticket_ends() {
    for round in 0..ROUNDS / 50 {
        let queue = queue_after_the_ended(2);
        for _ in 0..4 {
            queue.submit(|| {}).expect("ticket");
        }
        let started = Instant::now();
        assert_eq!(queue.close(TIMEOUT_MS), Ok(()), "round {round}");
        assert!(started.elapsed() < LOST_WAKEUP, "round {round}");
    }
}

/// A queue, once the threads of the ended ones are back. A queue that ends on its
/// own worker waits for no thread, so for a moment those still count; a thread
/// that never comes back fails here at the limit.
/// Every test of this file asks here: they share the limit of the process.
fn queue_after_the_ended(workers: i128) -> Queue {
    let limit = Instant::now() + TASK_LIMIT;
    loop {
        match Queue::new(workers) {
            Err(DispatchFailure::ThreadLimit { .. }) if Instant::now() < limit => {
                std::thread::yield_now();
            }
            made => return made.expect("queue"),
        }
    }
}

#[test]
fn the_last_queue_reference_may_end_on_any_thread() {
    count_panics();
    for _ in 0..ROUNDS / 50 {
        let queue = queue_after_the_ended(2);
        let kept = queue.clone();
        queue.submit(move || drop(kept)).expect("ticket");
        drop(queue);
    }
    assert_eq!(PANICS.load(Ordering::SeqCst), 0, "a worker panicked");
}

#[test]
fn a_queue_that_ends_on_its_own_worker_cancels_what_is_pending() {
    let queue = queue_after_the_ended(1);
    let gate = Arc::new(Barrier::new(2));
    let (held, worker_gate) = (queue.clone(), Arc::clone(&gate));
    let first = queue
        .submit(move || {
            worker_gate.wait();
            drop(held);
        })
        .expect("holder");
    let pending = queue.submit(|| {}).expect("pending");
    drop(queue);
    gate.wait();
    assert_eq!(first.wait(TIMEOUT_MS), Ok(()));
    let limit = Instant::now() + TASK_LIMIT;
    while !pending.is_done() && Instant::now() < limit {
        std::thread::yield_now();
    }
    assert_eq!(pending.status(), CANCELLED);
}

#[test]
fn a_closed_pending_ticket_still_runs_and_join_waits_for_it() {
    let queue = queue_after_the_ended(1);
    let gate = Arc::new(Barrier::new(2));
    let worker_gate = Arc::clone(&gate);
    queue
        .submit(move || {
            worker_gate.wait();
        })
        .expect("blocker");
    let ran = Arc::new(AtomicUsize::new(0));
    let tickets: Vec<_> = (0..3)
        .map(|_| {
            let ran = Arc::clone(&ran);
            queue
                .submit(move || {
                    ran.fetch_add(1, Ordering::SeqCst);
                })
                .expect("ticket")
        })
        .collect();
    for ticket in &tickets {
        ticket.close();
    }
    assert!(queue.join(1).is_err(), "join returned with tasks pending");
    gate.wait();
    assert_eq!(queue.join(TIMEOUT_MS), Ok(()));
    assert_eq!(ran.load(Ordering::SeqCst), 3);
    assert!(tickets.iter().all(|ticket| ticket.status() == COMPLETED));
}
