// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `bnlog.md`, "Access data": `Logger.Access` writes the duration, the request
//! id and the headers of a request as one structured element of a syslog
//! record, only with an enterprise number, and never in an Apache line.

#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "integration test reports the record that breaks the contract"
)]

use std::fs;

use bn_provider_test::{
    ScratchDir, compile_bnc_dynamic, compile_bnc_static, run_bni, run_executable,
};

const PROGRAM: &str = r#"IMPORT BNLog AS Log

FUNCTION Start() AS VOID
    LET log AS Log.Logger = Log.Logger.ToPipe("app", "host", Log.FORMAT_SYSLOG, Log.PIPE_STDOUT)
    LET lf AS STRING OR Error = CHAR(10)
    LET bell AS STRING OR Error = CHAR(7)
    IF lf IS Error OR bell IS Error THEN
        RETURN
    END IF
    LET request AS Log.Apache
    request.remote = "h"
    request.method = "GET"
    request.path = "/p"
    request.protocol = "HTTP/1.1"
    request.status = 200
    request.bytes = 2
    log.SetSyslogOptions(1, 32473, FALSE)
    log.Access(request)

    request.durationMs = 12
    request.requestId = "r1\"]"
    request.headers = "content-type: text/plain" + lf + lf + "x-odd: a\"b]c\\d" + bell + lf
    log.SetSyslogOptions(1, 0, FALSE)
    log.Access(request)
    log.SetSyslogOptions(1, 32473, FALSE)
    log.Access(request)

    LET many AS STRING = ""
    FOR i AS INTEGER = 1 TO 40
        many = many + "h" + STR(i) + ": v" + lf
    END FOR
    request.durationMs = 0
    request.requestId = ""
    request.headers = many
    log.Access(request)

    LET big AS STRING = "x"
    WHILE SIZEOF(big) < 4096
        big = big + big
    END WHILE
    request.headers = "big: " + big + lf + "after: 1"
    log.Access(request)

    LET apache AS Log.Logger = Log.Logger.ToPipe("app", "host", Log.FORMAT_APACHE, Log.PIPE_STDOUT)
    apache.SetSyslogOptions(1, 32473, FALSE)
    apache.Access(request)
END FUNCTION
"#;

/// The structured data of a syslog access record: what follows the empty
/// PROCID and MSGID, up to the Apache summary.
fn structured(line: &str) -> &str {
    line.split_once(" host app - - ")
        .and_then(|(_, rest)| rest.split_once(" h - - ["))
        .map_or_else(|| panic!("no access record: {line}"), |(data, _)| data)
}

fn check(mode: &str, stdout: &str) {
    let lines = stdout.lines().collect::<Vec<_>>();
    let [nothing_set, no_number, full, many, big, apache] = lines.as_slice() else {
        panic!("{mode}: expected six lines, got {}", lines.len());
    };
    assert_eq!(structured(nothing_set), "-", "{mode}");
    assert_eq!(structured(no_number), "-", "{mode}");
    assert_eq!(
        structured(full),
        r#"[http@32473 duration_ms="12" request_id="r1\"\]" header="content-type: text/plain" header="x-odd: a\"b\]c\\d?"]"#,
        "{mode}"
    );
    let headers = (1..=32).fold(String::new(), |text, index| {
        text + &format!(r#" header="h{index}: v""#)
    });
    assert_eq!(structured(many), format!("[http@32473{headers}]"), "{mode}");
    let cut = "x".repeat(1024 - "big: ".len());
    assert_eq!(
        structured(big),
        format!(r#"[http@32473 header="big: {cut}" header="after: 1"]"#),
        "{mode}"
    );
    assert!(
        apache.starts_with("h - - [") && apache.ends_with(r#""GET /p HTTP/1.1" 200 2 "-" "-""#),
        "{mode}: {apache}"
    );
}

#[test]
fn access_data_is_one_bounded_element_of_a_syslog_record() {
    let dir = ScratchDir::new("log-access-data");
    let config = dir.join("bnconfig.toml");
    fs::write(&config, "").expect("write host configuration");
    let source = dir.join("main.bn");
    fs::write(&source, PROGRAM).expect("write program");
    let static_exe = dir.join(format!("static{}", std::env::consts::EXE_SUFFIX));
    let dynamic_exe = dir.join(format!("dynamic{}", std::env::consts::EXE_SUFFIX));
    for built in [
        compile_bnc_static(&source, &static_exe, dir.path()),
        compile_bnc_dynamic(&source, &dynamic_exe),
    ] {
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
    }
    for (mode, output) in [
        ("bni", run_bni(&source, dir.path(), &config)),
        (
            "static",
            run_executable(&static_exe, dir.path(), Some(&config)),
        ),
        (
            "dynamic",
            run_executable(&dynamic_exe, dir.path(), Some(&config)),
        ),
    ] {
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{mode}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        check(mode, &String::from_utf8_lossy(&output.stdout));
    }
}
