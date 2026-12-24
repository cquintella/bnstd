// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bndispatch.md`, "Queue and Ticket": a ticket that ends, by `Close` or by
//! its last release, releases what its task left in it. The peak memory of a
//! real program must not grow with the number of ended tickets. It is read
//! from the system's `time -l`, so the suite runs on macOS only.
#![cfg(target_os = "macos")]
#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration tests run scratch BN programs and measure them"
)]

#[allow(
    dead_code,
    reason = "this suite measures programs, it compares no output"
)]
mod contract;

use std::path::Path;
use std::process::Command;

use bn_provider_test::{Provider, ScratchDir, bni_bin, bnstd_root, compile_bnc_static};
use contract::program;

const FEW: usize = 500;
const MANY: usize = 4000;
/// Each task leaves at least 10 KiB, so a leak grows by more than 35 MB from
/// [`FEW`] to [`MANY`] tasks.
const ALLOWED_GROWTH_BYTES: u64 = 12 * 1024 * 1024;

fn peak_bytes(command: &mut Command) -> u64 {
    let output = command.output().expect("run /usr/bin/time");
    let report = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{report}");
    report
        .lines()
        .find(|line| line.contains("maximum resident set size"))
        .and_then(|line| line.split_whitespace().next())
        .and_then(|bytes| bytes.parse().ok())
        .expect("time -l reports the peak resident set size")
}

/// The peak memory of `bni` and of the static executable.
fn peaks(dir: &ScratchDir, source: &Path, config: &Path, archives: &Path) -> [u64; 2] {
    let artifact = dir.join("measured");
    let built = compile_bnc_static(source, &artifact, archives);
    assert!(built.status.success(), "bnc: {:?}", built.status);
    let mut interpreted = Command::new("/usr/bin/time");
    interpreted
        .arg("-l")
        .arg(bni_bin())
        .arg("run")
        .arg("--module-path")
        .arg(bnstd_root().join("modules/bn"))
        .arg(source)
        .env("BN_HOST_CONFIG", config);
    let mut compiled = Command::new("/usr/bin/time");
    compiled.arg("-l").arg(&artifact);
    [peak_bytes(&mut interpreted), peak_bytes(&mut compiled)]
}

/// `worker` runs in many tasks; `end` is what the program does with `ticket`.
fn memory_does_not_grow(label: &str, worker: &str, end: &str) {
    let dir = ScratchDir::new(label);
    let (archive, shared) = Provider::new("bn_dispatch").ensure_built();
    let (config, _) = Provider::new("bn_dispatch").stage_dynamic_root(&dir, &shared);
    let archives = archive.parent().expect("archive folder");
    let source = dir.join("main.bn");
    let mut measured = [FEW, MANY].map(|tasks| {
        let text = program(
            worker,
            &format!(
                "    LET text AS STRING = \"0123456789\"
    FOR n AS INTEGER = 1 TO 10
        text = text + text
    END FOR
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    FOR n AS INTEGER = 1 TO {tasks}
        LET ticket AS Dispatch.Ticket = Sent(queue.Async(Leave, text))
        {end}
    END FOR"
            ),
        );
        std::fs::write(&source, text).expect("write main.bn");
        peaks(&dir, &source, &config, archives).into_iter()
    });
    for mode in ["bni", "static bnc"] {
        let [few, many] = &mut measured;
        let few = few.next().expect("peak");
        let many = many.next().expect("peak");
        assert!(
            many.saturating_sub(few) < ALLOWED_GROWTH_BYTES,
            "{mode}: {FEW} tasks peak at {few} bytes, {MANY} tasks at {many}"
        );
    }
}

const LEAVE_STRING: &str = "FUNCTION Leave(text AS STRING) AS STRING OR Error
    RETURN text + \"!\"
END FUNCTION";

const LEAVE_ERROR: &str = "FUNCTION Leave(text AS STRING) AS INTEGER OR Error
    RETURN NEW Error(\"App\", 1, \"App.Leave\", text + \"!\", text + \"?\")
END FUNCTION";

/// Contract: `ticket.Close()`
#[test]
fn close_releases_a_result_nobody_awaited() {
    memory_does_not_grow(
        "contract-memory-close",
        LEAVE_STRING,
        "ticket.Wait(20000)
        ticket.Close()",
    );
}

/// Contract: The queue owns the tasks
#[test]
fn the_last_release_of_a_ticket_releases_its_result() {
    memory_does_not_grow("contract-memory-drop", LEAVE_STRING, "ticket.Wait(20000)");
}

/// Contract: The queue owns the tasks
#[test]
fn the_last_release_of_a_ticket_releases_its_error() {
    memory_does_not_grow("contract-memory-error", LEAVE_ERROR, "queue.Join(20000)");
}

/// Contract: `ticket.Cancel()`
#[test]
fn a_cancelled_task_releases_its_arguments() {
    memory_does_not_grow(
        "contract-memory-cancel",
        "FUNCTION Leave(text AS STRING) AS INTEGER OR Error
    RETURN 0
END FUNCTION

FUNCTION Hide(queue AS Dispatch.Queue, text AS STRING) AS VOID
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Leave, text + \"!\"))
    ticket.Cancel()
END FUNCTION",
        "Hide(queue, text)
        queue.Join(20000)",
    );
}

/// Contract: `TASK_FAILED`
///
/// The text the task was building is released with it.
#[test]
fn a_task_a_diagnostic_ended_releases_what_it_held() {
    memory_does_not_grow(
        "contract-memory-trap",
        "CLASS Kept
    PRIVATE text AS STRING
    PUBLIC FUNCTION CONSTRUCTOR(text AS STRING)
        SELF.text = text
    END FUNCTION
    PUBLIC FUNCTION Size() AS INTEGER
        RETURN LEN(SELF.text)
    END FUNCTION
END CLASS

FUNCTION Leave(text AS STRING) AS INTEGER OR Error
    LET kept AS Kept = NEW Kept(text + \"?\")
    RETURN LEN(text + \"!\" + STR(kept.Size() % LEN(\"\")))
END FUNCTION",
        "queue.Join(20000)",
    );
}
