// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(dead_code, unreachable_pub)]

#[path = "web_support/resident.rs"]
mod resident;
#[path = "web_support/mod.rs"]
mod support;

use std::fs;
use std::process::Command;
use support::{TestDir, bnc, bni};

fn run_bni(source: &str) -> (i32, String) {
    let dir = TestDir::new("dispatch-exec").expect("test dir");
    let file = dir.join("main.bn");
    fs::write(&file, source).expect("write source");
    let output = bni()
        .args(["run", file.to_str().expect("path")])
        .output()
        .expect("run bni");
    if output.status.code() != Some(0) {
        eprintln!("bni stderr: {}", String::from_utf8_lossy(&output.stderr));
    }
    (
        output.status.code().unwrap_or(1),
        String::from_utf8_lossy(&output.stdout).to_string(),
    )
}

fn assert_dual_match(source: &str, expected_stdout: &str) {
    let dir = TestDir::new("dispatch-dual").expect("test dir");
    let file = dir.join("main.bn");
    fs::write(&file, source).expect("write source");

    // 1. Run in bni
    let interp = bni()
        .args(["run", file.to_str().expect("path")])
        .output()
        .expect("run bni");
    assert_eq!(
        interp.status.code(),
        Some(0),
        "bni failed: {}",
        String::from_utf8_lossy(&interp.stderr)
    );
    let interp_out = String::from_utf8_lossy(&interp.stdout);
    assert_eq!(interp_out, expected_stdout, "bni output mismatch");

    // 2. Run in bnc
    let artifact = dir.join(format!("prog{}", std::env::consts::EXE_SUFFIX));
    let built = bnc()
        .arg(&file)
        .arg("-o")
        .arg(&artifact)
        .output()
        .expect("run bnc");
    assert_eq!(
        built.status.code(),
        Some(0),
        "bnc build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let native = Command::new(&artifact)
        .output()
        .expect("run compiled artifact");
    assert_eq!(
        native.status.code(),
        Some(0),
        "compiled artifact exited non-zero"
    );
    let native_out = String::from_utf8_lossy(&native.stdout);
    assert_eq!(native_out, expected_stdout, "bnc native output mismatch");
}

#[test]
fn bndispatch_queue_rejects_worker_count_outside_the_bounded_range() {
    let source = r#"IMPORT BNDispatch AS Dispatch
FUNCTION Start() AS VOID
    LET invalid AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(0)
    LET valid AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(1)
    PRINT invalid IS Error, valid IS Error
END FUNCTION
"#;
    let (code, output) = run_bni(source);
    assert_eq!(code, 0);
    assert_eq!(output, "TRUE FALSE\n");
}

#[test]
fn bndispatch_ticket_lifecycle_is_bounded() {
    let source = r#"IMPORT BNDispatch AS Dispatch
FUNCTION Work() AS VOID
END FUNCTION
FUNCTION Start() AS VOID
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF queue IS Error THEN
        PRINT "error"
    ELSE
        LET ticket AS Dispatch.Ticket OR Error = queue.Async(Work)
        IF ticket IS Error THEN
            PRINT "error"
        ELSE
            PRINT ticket.Status(), ticket.Cancel(), ticket.IsDone()
            LET closed AS VOID OR Error = queue.Close(100)
            PRINT closed IS Error
        END IF
    END IF
END FUNCTION
"#;
    let (code, output) = run_bni(source);
    assert_eq!(code, 0);
    assert!(
        [
            "0 TRUE TRUE\nFALSE\n",
            "0 FALSE FALSE\nFALSE\n",
            "1 FALSE FALSE\nFALSE\n",
            "1 FALSE TRUE\nFALSE\n",
            "2 FALSE TRUE\nFALSE\n"
        ]
        .contains(&output.as_str()),
        "unexpected ticket outcome: {output:?}"
    );
}

#[test]
fn bndispatch_sync_primitives_have_bounded_operations() {
    let source = r#"IMPORT BNDispatch AS Dispatch
FUNCTION Start() AS VOID
    LET group AS Dispatch.Group OR Error = Dispatch.Group.New()
    LET barrier AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(1)
    LET semaphore AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(1)
    LET mutex AS Dispatch.Mutex OR Error = Dispatch.Mutex.New()
    IF group IS Error OR barrier IS Error OR semaphore IS Error OR mutex IS Error THEN
        PRINT "error"
    ELSE
        group.Enter()
        group.Leave()
        LET gw AS VOID OR Error = group.Wait(100)
        LET bw AS BOOLEAN OR Error = barrier.Wait(100)
        LET sa AS VOID OR Error = semaphore.Acquire(100)
        semaphore.Release()
        LET ml AS VOID OR Error = mutex.Lock(100)
        mutex.Unlock()
        PRINT gw IS Error, bw IS Error, sa IS Error, ml IS Error
    END IF
END FUNCTION
"#;
    let (code, output) = run_bni(source);
    assert_eq!(code, 0);
    assert_eq!(output, "FALSE FALSE FALSE FALSE\n");
}

#[test]
fn typed_async_await_returns_worker_integer_result() {
    let source = r#"IMPORT BNDispatch AS Dispatch
ASYNC FUNCTION PiPart(i AS INTEGER) AS INTEGER OR Error
    RETURN i + 1
END FUNCTION
FUNCTION Start() AS VOID OR Error
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF queue IS Error THEN
        RETURN queue
    END IF
    LET ticket AS Dispatch.Ticket OR Error = queue.Async(PiPart, 3)
    IF ticket IS Error THEN
        RETURN ticket
    END IF
    LET result AS INTEGER OR Error = AWAIT(ticket, 1000)
    IF result IS Error THEN
        RETURN result
    END IF
    PRINT result
    RETURN ticket.Close()
END FUNCTION
"#;
    let (code, output) = run_bni(source);
    assert_eq!(code, 0);
    assert_eq!(output, "4\n");
}

#[test]
fn bndispatch_sync_primitives_dual_parity() {
    let source = r#"IMPORT BNDispatch AS Dispatch
FUNCTION Start() AS VOID
    LET group AS Dispatch.Group OR Error = Dispatch.Group.New()
    LET barrier AS Dispatch.Barrier OR Error = Dispatch.Barrier.New(1)
    LET semaphore AS Dispatch.Semaphore OR Error = Dispatch.Semaphore.New(1)
    LET mutex AS Dispatch.Mutex OR Error = Dispatch.Mutex.New()
    IF group IS Error OR barrier IS Error OR semaphore IS Error OR mutex IS Error THEN
        PRINT "error"
    ELSE
        group.Enter()
        group.Leave()
        PRINT "sync-ok"
    END IF
END FUNCTION
"#;
    let expected = "sync-ok\n";
    assert_dual_match(source, expected);
}

#[test]
fn typed_async_await_and_ticket_error_dual_parity() {
    let source = r#"IMPORT BNDispatch AS Dispatch
ASYNC FUNCTION AddOne(i AS INTEGER) AS INTEGER OR Error
    RETURN i + 1
END FUNCTION
ASYNC FUNCTION FailTask() AS INTEGER OR Error
    LET bad AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(0)
    IF bad IS Error THEN
        RETURN bad
    END IF
    RETURN 0
END FUNCTION
FUNCTION Start() AS VOID OR Error
    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()
    IF queue IS Error THEN
        RETURN queue
    END IF
    LET t1 AS Dispatch.Ticket OR Error = queue.Async(AddOne, 41)
    IF t1 IS Error THEN
        RETURN t1
    END IF
    LET r1 AS INTEGER OR Error = AWAIT(t1, 1000)
    IF r1 IS Error THEN
        RETURN r1
    END IF
    LET e1 AS Error OR NA = t1.Error()
    LET t2 AS Dispatch.Ticket OR Error = queue.Async(FailTask)
    IF t2 IS Error THEN
        RETURN t2
    END IF
    LET r2 AS INTEGER OR Error = AWAIT(t2, 1000)
    LET e2 AS Error OR NA = t2.Error()
    PRINT r1, e1 IS NA, r2 IS Error, e2 IS Error
    t1.Close()
    t2.Close()
    RETURN queue.Close(1000)
END FUNCTION
"#;
    assert_dual_match(source, "42 TRUE TRUE TRUE\n");
}
