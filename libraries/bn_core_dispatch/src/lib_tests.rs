// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;

/// A queue whose one worker is inside a job until the gate is passed.
fn busy_queue() -> (Queue, Ticket, Arc<Barrier>) {
    let queue = Queue::new(1).expect("valid queue");
    let started = Arc::new(Barrier::new(2));
    let gate = Arc::new(Barrier::new(2));
    let (job_started, job_gate) = (Arc::clone(&started), Arc::clone(&gate));
    let running = queue
        .submit(move || {
            job_started.wait();
            job_gate.wait();
        })
        .expect("running ticket");
    started.wait();
    (queue, running, gate)
}

fn workers_joined(queue: &Queue) -> bool {
    locked(&queue.inner.workers).is_empty()
}

#[test]
fn queue_rejects_invalid_workers_and_tracks_ticket_lifecycle() {
    assert!(Queue::new(0).is_err());
    let queue = Queue::new(2).expect("valid queue");
    let ticket = queue.submit(|| {}).expect("ticket");
    ticket.wait(1_000).expect("no-op task completes");
    assert_eq!(ticket.status(), COMPLETED);
    queue.close(1_000).expect("close queue");
    assert!(workers_joined(&queue));
    assert_eq!(
        queue.submit(|| {}).err(),
        Some(DispatchFailure::Closed("queue"))
    );
}

#[test]
fn close_cancels_pending_tickets_and_waits_for_the_running_one() {
    let (queue, running, gate) = busy_queue();
    let pending = queue.submit(|| {}).expect("pending ticket");
    assert_eq!(queue.close(1), Err(DispatchFailure::Timeout { ms: 1 }));
    assert_eq!(pending.status(), CANCELLED);
    assert_eq!(running.status(), RUNNING);
    assert!(!workers_joined(&queue));
    gate.wait();
    running.wait(1_000).expect("running task completes");
    queue.close(1_000).expect("close after drain");
    assert!(workers_joined(&queue));
}

#[test]
fn only_pending_tickets_count_and_a_cancelled_one_frees_its_place() {
    let (queue, _running, gate) = busy_queue();
    let limit = bn_limits::dispatch_limits().pending_tickets_max;
    let tickets: Vec<_> = (0..limit)
        .map(|_| queue.submit(|| {}).expect("within the bound"))
        .collect();
    assert_eq!(
        queue.submit(|| {}).err(),
        Some(DispatchFailure::Saturated { pending: limit })
    );
    assert_eq!(tickets[limit / 2].cancel(), Ok(true));
    assert_eq!(tickets[limit / 2].cancel(), Ok(false));
    queue.submit(|| {}).expect("the freed place");
    gate.wait();
    queue.close(5_000).expect("close");
}

/// Sets its flag when dropped, and releases the queue it holds.
struct Held(Arc<AtomicBool>, Option<Queue>);

impl Drop for Held {
    fn drop(&mut self) {
        // Deadlocks if the queue drops a job with its state locked.
        if let Some(queue) = self.1.take() {
            assert!(queue.join(1).is_err() || queue.is_closed());
        }
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_cancelled_or_refused_job_is_dropped_at_once_with_no_lock_held() {
    let (queue, _running, gate) = busy_queue();
    let freed = |ends: &dyn Fn(&Ticket)| {
        let flag = Arc::new(AtomicBool::new(false));
        let held = Held(Arc::clone(&flag), Some(queue.clone()));
        if let Ok(ticket) = queue.submit(move || drop(held)) {
            ends(&ticket);
        }
        flag.load(Ordering::SeqCst)
    };
    assert!(freed(&|ticket| assert_eq!(ticket.cancel(), Ok(true))));
    assert!(freed(&|_| assert!(queue.close(1).is_err())));
    assert!(freed(&|_| unreachable!("a closed queue refuses the job")));
    gate.wait();
    queue.close(5_000).expect("close");
}

#[test]
fn one_worker_starts_the_jobs_in_the_order_of_submission() {
    let (queue, _running, gate) = busy_queue();
    let next = Arc::new(AtomicUsize::new(0));
    let tickets: Vec<_> = (0..100)
        .map(|place| {
            let next = Arc::clone(&next);
            queue
                .submit(move || assert_eq!(next.fetch_add(1, Ordering::SeqCst), place))
                .expect("ticket")
        })
        .collect();
    gate.wait();
    queue.join(5_000).expect("join");
    assert!(tickets.iter().all(|ticket| ticket.status() == COMPLETED));
}

#[test]
fn concurrent_queue_runs_two_jobs_at_once() {
    let queue = Queue::new(2).expect("valid queue");
    let rendezvous = Arc::new(Barrier::new(2));
    for _ in 0..2 {
        let rendezvous = Arc::clone(&rendezvous);
        queue
            .submit(move || {
                rendezvous.wait();
            })
            .expect("job within queue bound");
    }
    queue.join(1_000).expect("both workers rendezvous");
}

#[test]
fn panic_in_one_job_fails_its_ticket_and_keeps_worker_available() {
    let queue = Queue::new(1).expect("valid queue");
    let failed = queue
        .submit(|| panic!("controlled task panic"))
        .expect("panic task submission");
    let completed = queue.submit(|| {}).expect("later task submission");
    assert_eq!(failed.wait(1_000), Err(DispatchFailure::panicked()));
    assert_eq!(failed.status(), FAILED);
    completed.wait(1_000).expect("later task survives panic");
    queue.close(1_000).expect("close after panic");
}

#[test]
fn worker_cannot_join_or_close_its_own_queue() {
    let queue = Queue::new(1).expect("valid queue");
    let result = Arc::new(Mutex::new(Vec::new()));
    let (own, results) = (queue.clone(), Arc::clone(&result));
    let ticket = queue
        .submit(move || locked(&results).extend([own.close(100), own.join(100)]))
        .expect("self-close ticket");
    ticket.wait(1_000).expect("self-close task completes");
    assert_eq!(
        *locked(&result),
        [
            Err(DispatchFailure::SelfWait),
            Err(DispatchFailure::SelfWait)
        ]
    );
    assert!(!queue.is_closed());
    queue.close(1_000).expect("close after worker returns");
}

#[test]
fn completed_tickets_do_not_consume_future_pending_capacity() {
    let queue = Queue::new(1).expect("valid queue");
    for _ in 0..(bn_limits::dispatch_limits().pending_tickets_max + 8) {
        let ticket = queue.submit(|| {}).expect("a finished ticket is replaced");
        ticket.wait(1_000).expect("short task completes");
    }
    queue.close(1_000).expect("close after capacity reuse");
}

#[test]
fn a_closed_ticket_keeps_its_status() {
    let (queue, running, gate) = busy_queue();
    running.close();
    assert_eq!(running.status(), RUNNING);
    assert_eq!(running.wait(1), Err(DispatchFailure::Closed("ticket")));
    assert_eq!(running.cancel(), Err(DispatchFailure::Closed("ticket")));
    gate.wait();
    queue.close(1_000).expect("close");
    assert_eq!(running.status(), COMPLETED);
    assert!(running.is_done() && running.is_closed());
}
