// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use bn_provider_test::{
    ScratchDir, compile_bnc_dynamic, compile_bnc_static, run_bni, run_executable,
};
use std::fs;

const PROGRAM: &str = r#"IMPORT BNLog AS Log

FUNCTION Start() AS VOID
    LET log AS Log.Logger = Log.Logger.ToPipe("app", "host", Log.FORMAT_SYSLOG, Log.PIPE_STDOUT)
    LET newline AS STRING OR Error = CHAR(10)
    IF newline IS Error THEN
        RETURN
    END IF
    LET failure AS Error = NEW Error("APP.Store", 42, "put\"\\]", "line" + newline + "break", "private")
    log.LogError(Log.Level.DEBUG, failure)
    log.LogError(Log.Level.ERROR, failure)
    LET options AS VOID OR Error = log.SetSyslogOptions(16, 32473, FALSE)
    IF options IS Error THEN
        PRINT options
        RETURN
    END IF
    log.LogError(Log.Level.ERROR, failure)
    LET bad AS VOID OR Error = log.SetSyslogOptions(24, 0, TRUE)
    IF bad IS Error THEN
        PRINT bad.Domain, bad.Code, bad.Operation
    END IF
    LET badPen AS VOID OR Error = log.SetSyslogOptions(1, -1, TRUE)
    IF badPen IS Error THEN
        PRINT badPen.Domain, badPen.Code, badPen.Operation
    END IF
    log.Info("plain")
    log.SetSyslogOptions(16, 32473, TRUE)
    log.LogError(Log.Level.ERROR, failure)
    LET big AS STRING = "😀"
    WHILE SIZEOF(big) < 131072
        big = big + big
    END WHILE
    LET large AS Error = NEW Error(big, 7, big, big, big)
    log.LogError(Log.Level.ERROR, large)
    log.Close()
    log.LogError(Log.Level.ERROR, failure)
    LET apache AS Log.Logger = Log.Logger.ToPipe("app", "host", Log.FORMAT_APACHE, Log.PIPE_STDOUT)
    apache.LogError(Log.Level.ERROR, failure)
    LET file AS Log.Logger OR Error = Log.Logger.ToFile("app", "host", Log.FORMAT_SYSLOG, "error.log")
    IF file IS Error THEN
        PRINT file
        RETURN
    END IF
    file.SetSyslogOptions(23, 0, TRUE)
    file.LogError(Log.Level.ERROR, failure)
    file.Close()
    LET closed AS VOID OR Error = file.LogError(Log.Level.ERROR, failure)
    IF closed IS Error THEN
        PRINT closed.Domain
    END IF
END FUNCTION
"#;

#[test]
fn log_error_writes_bounded_syslog_records_to_a_real_pipe() {
    let dir = ScratchDir::new("log-error");
    let config = dir.join("bnconfig.toml");
    fs::write(&config, "").expect("write host configuration");
    let source = dir.join("main.bn");
    fs::write(&source, PROGRAM).expect("write program");
    let static_exe = dir.join(format!("static{}", std::env::consts::EXE_SUFFIX));
    let dynamic_exe = dir.join(format!("dynamic{}", std::env::consts::EXE_SUFFIX));
    for (mode, result) in [
        (
            "static",
            compile_bnc_static(&source, &static_exe, dir.path()),
        ),
        ("dynamic", compile_bnc_dynamic(&source, &dynamic_exe)),
    ] {
        assert!(
            result.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    for mode in ["bni", "static", "dynamic"] {
        let runtime = ScratchDir::new(mode);
        let result = match mode {
            "bni" => run_bni(&source, runtime.path(), &config),
            "static" => run_executable(&static_exe, runtime.path(), Some(&config)),
            _ => run_executable(&dynamic_exe, runtime.path(), Some(&config)),
        };
        let file = fs::read_to_string(runtime.join("error.log")).expect("read the real file sink");
        let file = file.trim_end_matches(['\r', '\n']);
        assert!(
            file.starts_with("<187>1 ") && file.ends_with(" host app - APP.Store.42 - line break"),
            "{mode}: {file}"
        );
        assert_eq!(file.lines().count(), 1, "{mode} file records");
        assert!(
            result.status.success() && result.stderr.is_empty(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stdout = String::from_utf8(result.stdout).expect("valid UTF-8");
        let lines = stdout.lines().collect::<Vec<_>>();
        let [
            default,
            structured,
            invalid,
            invalid_pen,
            plain,
            disclosed,
            bounded,
            closed,
        ] = lines.as_slice()
        else {
            panic!("{mode}: expected exactly eight lines, got {}", lines.len());
        };
        assert_eq!(*closed, "HOST.FileSystem", "{mode} closed file");
        let validation_error = "BNLog 1 BNLog.Logger.SetSyslogOptions";
        assert_eq!(*invalid, validation_error, "{mode}");
        assert_eq!(*invalid_pen, validation_error, "{mode}");
        assert!(
            default.starts_with("<11>1 ")
                && default.ends_with(" host app - APP.Store.42 - line break"),
            "{mode}: {default}"
        );
        let fields = r#"[error@32473 domain="APP.Store" code="42" operation="put\"\\\]""#;
        assert!(
            structured.starts_with("<131>1 ")
                && structured.ends_with(&format!(" host app - APP.Store.42 {fields}] line break")),
            "{mode}: {structured}"
        );
        assert!(
            plain.starts_with("<134>1 ") && plain.ends_with(" host app - - - plain"),
            "{mode}: {plain}"
        );
        assert!(
            disclosed.ends_with(&format!(r#"{fields} cause="private"] line break"#)),
            "{mode}: {disclosed}"
        );
        let prefix = format!(" host app - {}.7 ", "_".repeat(30));
        let emoji = "😀".repeat(256);
        let data = format!(
            r#"[error@32473 domain="{emoji}" code="7" operation="{emoji}" cause="{emoji}"] "#
        );
        let tail = bounded.split_once(&prefix).expect("bounded MSGID").1;
        let message = tail.strip_prefix(&data).expect("complete structured data");
        assert!(
            (65_533..=65_536).contains(&bounded.len()),
            "{mode}: {} bytes",
            bounded.len()
        );
        assert!(
            message.chars().all(|ch| ch == '😀'),
            "{mode}: complete message scalars"
        );
    }
}
