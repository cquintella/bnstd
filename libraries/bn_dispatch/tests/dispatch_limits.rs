// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Tests for `DISPATCH-LIMITS-1` (`B262`, `B368`):
//! shared limit validation through `bn_core_dispatch` and deterministic
//! preservation of per-round barrier `TIMEOUT` across overlapping expired rounds.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test inspects Cargo.toml and orchestrates deterministic barrier threads"
)]

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread;

use bn_dispatch::dispatch_error::DispatchFailure;
use bn_dispatch::dispatch_sync::{
    Barrier, DispatchSemaphore, auto_worker_count, deadline, worker_count,
};
use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const DISPATCH: Provider = Provider::new("bn_dispatch");

#[test]
fn validation_is_shared_with_bn_core_dispatch_without_direct_bn_limits_dep() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(crate_dir.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        !manifest.contains("bn_limits"),
        "bn_dispatch must share validation through bn_core_dispatch instead of depending on bn_limits directly"
    );

    assert_eq!(worker_count(0), bn_core_dispatch::worker_count(0));
    assert_eq!(worker_count(-1), bn_core_dispatch::worker_count(-1));
    assert_eq!(worker_count(1), Ok(1));
    assert_eq!(
        auto_worker_count().expect("auto workers"),
        bn_core_dispatch::auto_worker_count().expect("core auto workers")
    );
    assert!(matches!(
        deadline(-1),
        Err(DispatchFailure::OutOfRange {
            what: "timeout in milliseconds",
            ..
        })
    ));
    assert!(matches!(
        Barrier::new(0),
        Err(DispatchFailure::OutOfRange {
            what: "number of barrier parties",
            ..
        })
    ));
    assert!(matches!(
        DispatchSemaphore::new(0),
        Err(DispatchFailure::OutOfRange {
            what: "number of semaphore permits",
            ..
        })
    ));
}

#[test]
fn overlapping_expired_barrier_rounds_each_retain_timeout() {
    let barrier = Arc::new(Barrier::new(3).expect("3-party barrier"));

    let (a_entered_tx, a_entered_rx) = mpsc::channel();
    let (a_woke_tx, a_woke_rx) = mpsc::channel();
    let (allow_a_finish_tx, allow_a_finish_rx) = mpsc::channel();

    let barrier_a = Arc::clone(&barrier);
    let thread_a = thread::spawn(move || {
        barrier_a.wait_with_hooks(
            5_000,
            || {
                a_entered_tx.send(()).expect("signal A entered round 0");
            },
            || {
                a_woke_tx.send(()).expect("signal A woke from round 0");
                allow_a_finish_rx
                    .recv()
                    .expect("wait for round 1 to expire before A checks outcome");
            },
        )
    });

    // Wait until A is registered in round 0.
    a_entered_rx.recv().expect("A entered round 0");

    // B enters round 0 and times out, breaking round 0 and waking A.
    let res_b = barrier.wait(10);
    assert!(
        matches!(res_b, Err(DispatchFailure::Timeout { ms: 10 })),
        "B must time out in round 0, got {res_b:?}"
    );

    // Wait until A has woken from round 0 (and is paused before inspecting its round outcome).
    a_woke_rx.recv().expect("A woke from round 0");

    // C enters round 1 and times out, breaking round 1 while A has not yet checked round 0's outcome.
    let res_c = barrier.wait(10);
    assert!(
        matches!(res_c, Err(DispatchFailure::Timeout { ms: 10 })),
        "C must time out in round 1, got {res_c:?}"
    );

    // Now let A finish checking round 0's outcome: it MUST still see TIMEOUT, never Ok(false).
    allow_a_finish_tx.send(()).expect("release A");
    let res_a = thread_a.join().expect("join A");
    assert!(
        matches!(res_a, Err(DispatchFailure::Timeout { ms: 5_000 })),
        "A must retain round 0 TIMEOUT even after round 1 expired, got {res_a:?}"
    );

    // A subsequent healthy round 2 with 3 parties still succeeds cleanly (1 leader, 2 followers).
    let b1 = Arc::clone(&barrier);
    let b2 = Arc::clone(&barrier);
    let t1 = thread::spawn(move || b1.wait(2_000));
    let t2 = thread::spawn(move || b2.wait(2_000));
    let r0 = barrier.wait(2_000).expect("round 2 party 0");
    let r1 = t1.join().expect("join t1").expect("round 2 party 1");
    let r2 = t2.join().expect("join t2").expect("round 2 party 2");
    let leaders = usize::from(r0) + usize::from(r1) + usize::from(r2);
    assert_eq!(leaders, 1, "healthy round 2 must elect exactly one leader");
}

const LIMITS_PROGRAM: &str = r#"IMPORT BNDispatch AS Dispatch

FUNCTION Start() AS VOID
    LET badQ AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(0)
    IF badQ IS Error THEN
        PRINT "bad_q", badQ.Code = Dispatch.INVALID_ARGUMENT
    END IF

    LET badB AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(0)
    IF badB IS Error THEN
        PRINT "bad_b", badB.Code = Dispatch.INVALID_ARGUMENT
    END IF

    LET badS AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(0)
    IF badS IS Error THEN
        PRINT "bad_s", badS.Code = Dispatch.INVALID_ARGUMENT
    END IF

    LET b AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(2)
    IF b IS Dispatch.Barrier THEN
        LET badT AS BOOLEAN OR Error = b.Wait(-1)
        IF badT IS Error THEN
            PRINT "bad_t", badT.Code = Dispatch.INVALID_ARGUMENT
        END IF
        LET timedOut AS BOOLEAN OR Error = b.Wait(10)
        IF timedOut IS Error THEN
            PRINT "timeout", timedOut.Code = Dispatch.TIMEOUT
        END IF
    END IF
END FUNCTION
"#;

const EXPECTED: &str = "\
bad_q TRUE
bad_b TRUE
bad_s TRUE
bad_t TRUE
timeout TRUE
";

#[test]
fn dispatch_limits_and_barrier_timeout_work_in_all_three_modes() {
    let label = "dispatch-limits";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    assert!(fs::write(&source, LIMITS_PROGRAM).is_ok(), "write main.bn");
    assert_outputs(
        label,
        DISPATCH.run_three_modes_in(&dir, label, &source),
        EXPECTED,
    );
}
