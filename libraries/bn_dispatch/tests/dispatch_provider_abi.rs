// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Integration tests for `DISPATCH-ABI-1` (`B251`, `B142`, `B395`):
//! isolated `binding 2` `BNDispatch` provider across `bni`, static `bnc`, and
//! `bnc --dynamic-libraries`, plus alignment-checked, panic-safe ARC destructors.

#![allow(
    unsafe_code,
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test inspects crate manifests and invokes ABI destructors"
)]

use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;

use bn_provider_abi::abi_types::{BN_OK, BnCallbackError, BnCallbackValue};
use bn_provider_test::fake_host::{table, with_ctx};
use bn_provider_test::{Provider, ScratchDir, assert_outputs, assert_refused_before_running};

const DISPATCH: Provider = Provider::new("bn_dispatch");

#[test]
fn manifest_and_binding_stay_isolated_from_bn_rt() {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(crate_dir.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        !manifest.contains("bn_rt"),
        "bn_dispatch must not depend on bn_rt"
    );
    let lib_rs = fs::read_to_string(crate_dir.join("src/lib.rs")).expect("read src/lib.rs");
    assert!(
        !lib_rs.contains("pub use bn_rt"),
        "bn_dispatch must not re-export bn_rt"
    );
    let binding =
        fs::read_to_string(crate_dir.join("../../modules/bn/BNDispatch.binding")).expect("binding");
    assert!(
        binding.contains("binding\t2"),
        "BNDispatch.binding must declare binding 2"
    );
}

#[test]
fn destructors_reject_null_and_misaligned_pointers_without_panicking() {
    let misaligned = std::ptr::without_provenance_mut::<c_void>(1);
    for destroy in [
        bn_dispatch::bn_dispatch_queue_destroy,
        bn_dispatch::bn_dispatch_ticket_destroy,
        bn_dispatch::bn_dispatch_group_destroy,
        bn_dispatch::bn_dispatch_barrier_destroy,
        bn_dispatch::bn_dispatch_semaphore_destroy,
        bn_dispatch::bn_dispatch_mutex_destroy,
    ] {
        destroy(std::ptr::null_mut());
        destroy(misaligned);
    }
}

const PROVIDER_PROGRAM: &str = r#"IMPORT BNDispatch AS Dispatch

FUNCTION AddOne(n AS INTEGER) AS INTEGER OR Error
    RETURN n + 1
END FUNCTION

FUNCTION FailingTask() AS INTEGER OR Error
    RETURN ASC("")
END FUNCTION

FUNCTION Start() AS VOID
    LET q AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF q IS Dispatch.Queue THEN
        LET t AS Dispatch.Ticket OR Error = q.Async(AddOne, 41)
        IF t IS Dispatch.Ticket THEN
            LET res AS INTEGER OR Error = AWAIT(t, 2000)
            IF res IS INTEGER THEN
                PRINT "ok", res, t.IsDone()
            END IF
            t.Close()
        END IF

        LET tErr AS Dispatch.Ticket OR Error = q.Async(FailingTask)
        IF tErr IS Dispatch.Ticket THEN
            LET failRes AS INTEGER OR Error = AWAIT(tErr, 2000)
            IF failRes IS Error THEN
                PRINT "err", failRes.Code = Dispatch.TASK_FAILED
            END IF
            LET te AS Error OR NA = tErr.Error()
            PRINT "has_err", te IS Error
            tErr.Close()
        END IF

        IF q.Join(2000) IS Error THEN
            PRINT "join-err"
        END IF
        IF q.Close(2000) IS Error THEN
            PRINT "close-err"
        END IF
    END IF

    LET g AS Dispatch.Group OR Error = Dispatch.Group.New()
    IF g IS Dispatch.Group THEN
        g.Enter()
        IF g.Leave() IS Error THEN
            PRINT "leave-err"
        END IF
        IF g.Wait(1000) IS Error THEN
            PRINT "wait-err"
        END IF
        PRINT "group", TRUE
    END IF

    LET b AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(1)
    IF b IS Dispatch.Barrier THEN
        LET last AS BOOLEAN OR Error = b.Wait(1000)
        IF last IS BOOLEAN THEN
            PRINT "barrier", last
        END IF
    END IF

    LET s AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(1)
    IF s IS Dispatch.Semaphore THEN
        IF s.Acquire(1000) IS Error THEN
            PRINT "acq-err"
        END IF
        IF s.Release() IS Error THEN
            PRINT "rel-err"
        END IF
        PRINT "sem", TRUE
    END IF

    LET m AS Dispatch.Mutex OR Error = Dispatch.Mutex.New()
    IF m IS Dispatch.Mutex THEN
        IF m.Lock(1000) IS Error THEN
            PRINT "lock-err"
        END IF
        IF m.Unlock() IS Error THEN
            PRINT "unlock-err"
        END IF
        PRINT "mutex", TRUE
    END IF
END FUNCTION
"#;

const EXPECTED: &str = "\
ok 42 TRUE
err TRUE
has_err TRUE
group TRUE
barrier TRUE
sem TRUE
mutex TRUE
";

#[test]
fn dispatch_provider_runs_in_all_three_modes() {
    let label = "dispatch-provider-abi";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    assert!(
        fs::write(&source, PROVIDER_PROGRAM).is_ok(),
        "write main.bn"
    );
    assert_outputs(
        label,
        DISPATCH.run_three_modes_in(&dir, label, &source),
        EXPECTED,
    );
}

/// A handle that names no live object is a failure with its reason in every
/// member of a ticket and a queue, never an answer about a task.
#[test]
fn an_unknown_handle_is_a_failure_and_never_an_answer() {
    const UNKNOWN: u64 = 7;
    with_ctx(&table(), |ctx| {
        let mut status = 9_i64;
        let mut flag = 9_i32;
        let mut out = 9_u64;
        let mut value = BnCallbackValue::null();
        let mut error = BnCallbackError::empty();
        for (member, answer) in [
            (
                "Status",
                bn_dispatch::bn_dispatch_ticket_status(ctx, UNKNOWN, &raw mut status),
            ),
            (
                "IsDone",
                bn_dispatch::bn_dispatch_ticket_is_done(ctx, UNKNOWN, &raw mut flag),
            ),
            (
                "Cancel",
                bn_dispatch::bn_dispatch_ticket_cancel(ctx, UNKNOWN, &raw mut flag),
            ),
            ("Error", bn_dispatch::bn_dispatch_ticket_error(ctx, UNKNOWN)),
            ("Close", bn_dispatch::bn_dispatch_ticket_close(ctx, UNKNOWN)),
            (
                "Wait",
                bn_dispatch::bn_dispatch_ticket_wait(ctx, UNKNOWN, 1),
            ),
            (
                "AWAIT",
                bn_dispatch::bn_dispatch_ticket_await(
                    ctx,
                    UNKNOWN,
                    1,
                    &raw mut value,
                    &raw mut error,
                ),
            ),
            ("Join", bn_dispatch::bn_dispatch_queue_join(ctx, UNKNOWN, 1)),
            (
                "Queue.Close",
                bn_dispatch::bn_dispatch_queue_close(ctx, UNKNOWN, 1),
            ),
            ("Enter", bn_dispatch::bn_dispatch_group_enter(ctx, UNKNOWN)),
            (
                "Unlock",
                bn_dispatch::bn_dispatch_mutex_unlock(ctx, UNKNOWN),
            ),
            (
                "Barrier.Wait",
                bn_dispatch::bn_dispatch_barrier_wait(ctx, UNKNOWN, 1, &raw mut flag),
            ),
        ] {
            assert_ne!(answer, BN_OK, "{member}");
        }
        assert_eq!((status, flag), (0, 0), "the out-slots are cleared");
        assert_ne!(
            bn_dispatch::bn_dispatch_group_new(ctx, &raw mut out),
            BN_OK,
            "the host registers nothing"
        );
        assert_eq!(out, 0);
        // SAFETY: `with_ctx` gives the context a live report.
        let code = unsafe { (*ctx.report).code };
        assert_eq!(code, bn_core_dispatch::codes::UNAVAILABLE);
    });
}

/// `ticket.Id()` was no part of the contract and never worked.
#[test]
fn a_ticket_has_no_id() {
    assert_refused_before_running(
        "dispatch-no-id",
        "IMPORT BNDispatch AS Dispatch

FUNCTION Tell(ticket AS Dispatch.Ticket) AS VOID
    PRINT ticket.Id()
END FUNCTION

FUNCTION Start() AS VOID
    PRINT 1
END FUNCTION
",
        "NAME_NOT_FOUND",
    );
}
