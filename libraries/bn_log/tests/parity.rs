// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! End-to-end 3-mode parity tests for `BNLog` across `bni` (shared object),
//! static `bnc`, and `bnc --dynamic-libraries`.

#[allow(
    dead_code,
    reason = "shared test harness used by multiple integration suites"
)]
mod harness;

use std::fs;

use harness::{
    ScratchDir, bnstd_root, check_bni, compile_bnc_dynamic, compile_bnc_static,
    ensure_bn_log_built, escape_bn_path, run_bni, run_executable, stage_dynamic_root,
    stage_dynamic_root_with_extra, stage_static_home,
};

fn run_three_modes(
    label: &str,
    program_for_log_path: impl Fn(&str) -> String,
    extra_toml: &str,
) -> [(String, String); 3] {
    let (static_lib, shared_lib) = ensure_bn_log_built();
    let scratch = ScratchDir::new(label);
    let (_, config) = stage_dynamic_root_with_extra(&scratch, &shared_lib, extra_toml);
    let static_home = stage_static_home(&scratch, &static_lib);

    let mut results: Vec<(String, String)> = Vec::with_capacity(3);
    for (mode, kind) in [("bni", 0), ("bnc-static", 1), ("bnc-dyn", 2)] {
        let log_file = scratch.join(format!("{mode}.jsonl"));
        let source_path = scratch.join(format!("{mode}.bn"));
        let source = program_for_log_path(&escape_bn_path(&log_file));
        assert!(
            fs::write(&source_path, &source).is_ok(),
            "write {mode} source"
        );

        let output = match kind {
            0 => run_bni(&source_path, Some(&config), &[]),
            1 => {
                let exe = scratch.join(format!("{mode}{}", std::env::consts::EXE_SUFFIX));
                let built = compile_bnc_static(&source_path, &static_home, &exe);
                assert!(
                    built.status.success(),
                    "{label} bnc static failed: {}",
                    String::from_utf8_lossy(&built.stderr)
                );
                let cfg = if extra_toml.is_empty() {
                    None
                } else {
                    Some(config.as_path())
                };
                run_executable(&exe, cfg, &[], &[])
            }
            _ => {
                let exe = scratch.join(format!("{mode}{}", std::env::consts::EXE_SUFFIX));
                let built = compile_bnc_dynamic(&source_path, &exe);
                assert!(
                    built.status.success(),
                    "{label} bnc dynamic failed: {}",
                    String::from_utf8_lossy(&built.stderr)
                );
                run_executable(&exe, Some(&config), &[], &[])
            }
        };
        assert_eq!(
            output.status.code(),
            Some(0),
            "{label} {mode} exited non-zero: stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let file_contents = fs::read_to_string(&log_file).unwrap_or_default();
        results.push((stdout, file_contents));
    }

    let r2 = results.pop().unwrap_or_default();
    let r1 = results.pop().unwrap_or_default();
    let r0 = results.pop().unwrap_or_default();
    [r0, r1, r2]
}

#[test]
fn bnlog_tour_example_runs_and_matches_across_all_three_modes() {
    let tour_template = fs::read_to_string(bnstd_root().join("examples/bnlog_tour.bn"))
        .unwrap_or_else(|error| unreachable!("read examples/bnlog_tour.bn: {error}"));
    let modes = run_three_modes(
        "tour",
        |log_path| tour_template.replace("/tmp/basicnext-bnlog-tour.jsonl", log_path),
        "",
    );
    for (idx, (stdout, file_contents)) in modes.iter().enumerate() {
        assert!(
            stdout.contains("\"message\":\"hello-console\"")
                && stdout.contains("\"service\":\"bnlog-tour\"")
                && stdout.contains("\"user\":\"ana\"")
                && stdout.contains("\"code\":\"200\""),
            "mode {idx} missing console JSON record: {stdout}"
        );
        assert!(
            !stdout.contains("not written"),
            "mode {idx} should filter DEBUG record: {stdout}"
        );
        assert!(
            stdout.contains("PASS  console Info, Debug filtered:  FALSE"),
            "mode {idx} console Info/Debug check failed: {stdout}"
        );
        assert!(
            stdout.contains("127.0.0.1 - - [") && stdout.contains("\"GET /tour HTTP/1.1\" 200 12"),
            "mode {idx} missing Apache access line: {stdout}"
        );
        assert!(
            stdout.contains("PASS  BNLog tour complete"),
            "mode {idx} did not complete tour: {stdout}"
        );
        assert!(
            file_contents.contains("\"message\":\"hello-file\"")
                && file_contents.contains("\"level\":\"WARN\""),
            "mode {idx} missing file JSONL record: {file_contents}"
        );
    }
}

#[test]
fn formats_query_stripping_defaults_levels_and_null_match_all_three_modes() {
    let modes = run_three_modes(
        "formats",
        |log_path| {
            format!(
                r#"IMPORT BNLog AS Log
IMPORT HOST.Console AS CON
IMPORT HOST.FileSystem AS FS

FUNCTION Start() AS VOID
    // NULL destination discards silently.
    LET n AS Log.Logger OR Error = Log.Logger.New("null-app", "JSON", "NULL")
    IF n IS Error THEN
        STOP 1
    END IF
    LET ev AS Log.Event
    ev.user = "nobody"
    PRINT "null_write:", n.Info("discarded", ev) IS Error
    PRINT "null_close:", n.Close(100) IS Error

    // SYSLOG to file with defaults, level change, and newline sanitization.
    LET s AS Log.Logger OR Error = Log.Logger.New("sysapp", "SYSLOG", "{log_path}")
    IF s IS Error THEN
        STOP 1
    END IF
    LET defEv AS Log.Event
    defEv.service = "billing"
    LET _d1 AS VOID OR Error = s.SetDefaults(defEv)
    LET e1 AS Log.Event
    e1.route = "/pay"
    e1.detail = "a:b:\"c\"\\d ação"
    LET _w1 AS VOID OR Error = s.Error("disk full", e1)
    LET _lv AS VOID OR Error = s.SetLevel(Log.Level.DEBUG)
    LET _w2 AS VOID OR Error = s.Debug("trace", e1)

    // APACHE access logger with query stripping & defaults.
    LET a AS Log.Logger OR Error = Log.Logger.New("web", "APACHE", "{log_path}")
    IF a IS Error THEN
        STOP 1
    END IF
    LET levelErr AS VOID OR Error = a.Info("nope", e1)
    IF levelErr IS Error THEN
        PRINT "apache_level_err:", levelErr.Code, levelErr.Operation
    END IF
    LET defAp AS Log.Apache
    defAp.protocol = "HTTP/1.1"
    LET _d2 AS VOID OR Error = a.SetAccessDefaults(defAp)
    LET req AS Log.Apache
    req.remote = "203.0.113.7"
    req.method = "GET"
    req.path = "/items?token=secret123"
    req.status = 200
    req.bytes = 512
    req.referrer = "https://ref.test/?session=abc"
    req.agent = "agent-1"
    LET _wa AS VOID OR Error = a.Access(req)
    LET _cs AS VOID OR Error = s.Close(500)
    LET _ca AS VOID OR Error = a.Close(500)
    PRINT "done"
END FUNCTION
"#
            )
        },
        "",
    );

    let expected_stdout = "\
null_write: FALSE
null_close: FALSE
apache_level_err: 1 BNLog.Logger.Info
done
";
    for (idx, (stdout, file_contents)) in modes.iter().enumerate() {
        assert_eq!(stdout, expected_stdout, "mode {idx} stdout mismatch");
        let lines: Vec<&str> = file_contents.lines().collect();
        assert_eq!(
            lines.len(),
            3,
            "mode {idx} expected 3 log lines, got: {file_contents}"
        );
        assert!(
            lines[0].starts_with("<11>1 ")
                && lines[0].contains(" sysapp ")
                && lines[0].contains("disk full")
                && lines[0].contains("detail=a:b:\"c\"\\d ação")
                && lines[0].contains("service=billing"),
            "mode {idx} bad syslog error line: {}",
            lines[0]
        );
        assert!(
            lines[1].starts_with("<15>1 ") && lines[1].contains("trace"),
            "mode {idx} bad syslog debug line: {}",
            lines[1]
        );
        assert!(
            lines[2].starts_with("203.0.113.7 - - [")
                && lines[2]
                    .contains("\"GET /items HTTP/1.1\" 200 512 \"https://ref.test/\" \"agent-1\"")
                && !lines[2].contains("secret123")
                && !lines[2].contains("session=abc"),
            "mode {idx} bad apache line: {}",
            lines[2]
        );
    }
}

fn error_contract_program(log_path: &str) -> String {
    format!(
        r#"IMPORT BNLog AS Log
IMPORT HOST.Console AS CON
IMPORT HOST.FileSystem AS FS

FUNCTION Start() AS VOID
    LET badFmt AS Log.Logger OR Error = Log.Logger.New("app", "XML", "NULL")
    IF badFmt IS Error THEN
        PRINT "badFmt:", badFmt.Code, badFmt.Operation
    END IF

    LET badLbl AS Log.Logger OR Error = Log.Logger.New("", "JSON", "NULL")
    IF badLbl IS Error THEN
        PRINT "badLbl:", badLbl.Code
    END IF

    LET badDst AS Log.Logger OR Error = Log.Logger.New("app", "JSON", "")
    IF badDst IS Error THEN
        PRINT "badDst:", badDst.Code
    END IF

    LET logger AS Log.Logger OR Error = Log.Logger.New("app", "JSON", "{log_path}")
    IF logger IS Error THEN
        STOP 1
    END IF
    PRINT "is_logger:", logger IS Log.Logger

    LET badLvl AS VOID OR Error = logger.SetLevel(7)
    IF badLvl IS Error THEN
        PRINT "badLvl:", badLvl.Code, badLvl.Operation
    END IF
    LET badFlush AS VOID OR Error = logger.Flush(0)
    IF badFlush IS Error THEN
        PRINT "badFlush:", badFlush.Code, badFlush.Operation
    END IF
    LET badFlushHi AS VOID OR Error = logger.Flush(60001)
    IF badFlushHi IS Error THEN
        PRINT "badFlushHi:", badFlushHi.Code
    END IF

    LET block AS STRING = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    LET chunk AS STRING = block + block + block + block + block + block + block + block
    LET over AS STRING = chunk + chunk + chunk + chunk + chunk + chunk + chunk + chunk + "x"
    LET ev AS Log.Event
    ev.detail = over
    LET tooLongField AS VOID OR Error = logger.Info("reject", ev)
    IF tooLongField IS Error THEN
        PRINT "fieldOver:", tooLongField.Code
    END IF

    LET msg AS STRING = over + over + over + over + over + over + over + over + over + over + over + over + over + over + over + over
    LET emptyEv AS Log.Event
    LET tooLongLine AS VOID OR Error = logger.Info(msg, emptyEv)
    IF tooLongLine IS Error THEN
        PRINT "lineOver:", tooLongLine.Code
    END IF

    PRINT "close1:", logger.Close(100) IS Error
    PRINT "close2:", logger.Close(100) IS Error
    LET afterWrite AS VOID OR Error = logger.Info("after", emptyEv)
    IF afterWrite IS Error THEN
        PRINT "afterWrite:", afterWrite.Code
    END IF
    LET afterFlush AS VOID OR Error = logger.Flush(100)
    IF afterFlush IS Error THEN
        PRINT "afterFlush:", afterFlush.Code
    END IF
    LET afterLvl AS VOID OR Error = logger.SetLevel(1)
    IF afterLvl IS Error THEN
        PRINT "afterLvl:", afterLvl.Code
    END IF

    LET w AS WEAK Log.Logger OR NULL = logger
    PRINT "weak_before:", w IS NULL
    RELEASE logger
    PRINT "weak_after:", w IS NULL
END FUNCTION
"#
    )
}

#[test]
fn error_contracts_limits_closed_and_arc_weak_match_all_three_modes() {
    let modes = run_three_modes("errors-arc", error_contract_program, "");

    let expected_stdout = "\
badFmt: 1 BNLog.Logger.New
badLbl: 1
badDst: 1
is_logger: TRUE
badLvl: 1 BNLog.Logger.SetLevel
badFlush: 1 BNLog.Logger.Flush
badFlushHi: 1
fieldOver: 1
lineOver: 3
close1: FALSE
close2: FALSE
afterWrite: 4
afterFlush: 4
afterLvl: 4
weak_before: FALSE
weak_after: TRUE
";
    for (idx, (stdout, file_contents)) in modes.iter().enumerate() {
        assert_eq!(stdout, expected_stdout, "mode {idx} stdout mismatch");
        assert!(
            file_contents.is_empty(),
            "mode {idx} rejected records must write nothing, got: {file_contents}"
        );
    }
}

#[test]
fn readonly_filesystem_policy_returns_io_failed_on_all_three_modes() {
    let modes = run_three_modes(
        "policy-ro",
        |log_path| {
            format!(
                r#"IMPORT BNLog AS Log
IMPORT HOST.FileSystem AS FS

FUNCTION Start() AS VOID
    LET l AS Log.Logger OR Error = Log.Logger.New("app", "JSON", "{log_path}")
    IF l IS Error THEN
        PRINT "policy_err:", l.Code, l.Operation
    ELSE
        PRINT "unexpected_ok"
    END IF
END FUNCTION
"#
            )
        },
        "[host.filesystem]\nmode = \"read-only\"\n",
    );

    let expected = "policy_err: 5 BNLog.Logger.New\n";
    for (idx, (stdout, _)) in modes.iter().enumerate() {
        assert_eq!(stdout, expected, "mode {idx} read-only policy mismatch");
    }
}

#[test]
fn console_and_file_work_without_host_imports_and_deny_policy_returns_capability_required() {
    let allowed_modes = run_three_modes(
        "no-host-import",
        |log_path| {
            format!(
                r#"IMPORT BNLog AS Log

FUNCTION Start() AS VOID
    LET con AS Log.Logger OR Error = Log.Logger.New("con", "JSON", "CONSOLE")
    IF con IS Error THEN
        PRINT "con_err:", con.Code, con.Cause
        STOP 1
    END IF
    LET file AS Log.Logger OR Error = Log.Logger.New("file", "JSON", "{log_path}")
    IF file IS Error THEN
        PRINT "file_err:", file.Code, file.Cause
        STOP 2
    END IF
    LET ev AS Log.Event
    ev.service = "no-import"
    LET _w1 AS VOID OR Error = con.Info("console-no-import", ev)
    LET _w2 AS VOID OR Error = file.Warn("file-no-import", ev)
    LET _c1 AS VOID OR Error = con.Close(500)
    LET _c2 AS VOID OR Error = file.Close(500)
    PRINT "ok"
END FUNCTION
"#
            )
        },
        "",
    );

    for (idx, (stdout, file_contents)) in allowed_modes.iter().enumerate() {
        assert!(
            stdout.contains("\"message\":\"console-no-import\"") && stdout.ends_with("\nok\n"),
            "mode {idx} console logger without IMPORT HOST.Console failed: {stdout}"
        );
        assert!(
            file_contents.contains("\"message\":\"file-no-import\"")
                && file_contents.contains("\"level\":\"WARN\""),
            "mode {idx} file logger without IMPORT HOST.FileSystem failed: {file_contents}"
        );
    }

    let denied_modes = run_three_modes(
        "policy-deny",
        |log_path| {
            format!(
                r#"IMPORT BNLog AS Log

FUNCTION Start() AS VOID
    LET file AS Log.Logger OR Error = Log.Logger.New("file", "JSON", "{log_path}")
    IF file IS Error THEN
        PRINT "deny_err:", file.Code, file.Operation, file.Cause
    ELSE
        PRINT "unexpected_ok"
    END IF
END FUNCTION
"#
            )
        },
        "[host.filesystem]\nmode = \"deny\"\n",
    );

    let expected_deny =
        "deny_err: 6 BNLog.Logger.New the effective HOST policy refuses HOST.FileSystem\n";
    for (idx, (stdout, file_contents)) in denied_modes.iter().enumerate() {
        assert_eq!(stdout, expected_deny, "mode {idx} deny policy mismatch");
        assert!(
            file_contents.is_empty(),
            "mode {idx} denied logger must not create or write file"
        );
    }
}

#[test]
fn direct_new_logger_is_rejected_statically_with_private_access() {
    let (_, shared_lib) = ensure_bn_log_built();
    let scratch = ScratchDir::new("private-ctor");
    let _ = stage_dynamic_root(&scratch, &shared_lib);
    let source = scratch.join("bad_new.bn");
    assert!(
        fs::write(
            &source,
            "IMPORT BNLog AS Log\nFUNCTION Start() AS VOID\n    LET l AS Log.Logger = NEW Log.Logger()\nEND FUNCTION\n"
        )
        .is_ok(),
        "write private-ctor source"
    );
    let checked = check_bni(&source);
    assert!(
        !checked.status.success(),
        "NEW Log.Logger() must fail static check"
    );
    let stderr = String::from_utf8_lossy(&checked.stderr);
    assert!(
        stderr.contains("PRIVATE_ACCESS"),
        "expected PRIVATE_ACCESS diagnostic, got: {stderr}"
    );
}
