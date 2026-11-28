// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{TestDir, bnc, bni, dual_parity, workspace_root};
use std::fs;
use std::process::Command;

fn native_matches_interpreter(relative_path: &str) {
    dual_parity(relative_path, None);
}

/// `BNLog` failures carry the shared `bn_rt::log_error` report on both
/// backends; bnlog.md "Errors".
#[test]
fn log_errors_match_across_backends() {
    let path = "tests/host/log_errors.bn";
    let full_path = workspace_root().join(path);
    let output = bni()
        .args(["run".as_ref(), full_path.as_os_str()])
        .output()
        .expect("run fixture");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "1 BNLog.Logger.New\n1 BNLog.Logger.New\n1 BNLog.Logger.New\n6 BNLog.Logger.New\n\
         1 BNLog.Logger.Info\n1 BNLog.Logger.SetLevel\n1 BNLog.Logger.Flush\n\
         1 BNLog.Logger.Close\nok\n4 BNLog.Logger.Info\n4 BNLog.Logger.SetLevel\nok\n"
    );
    native_matches_interpreter(path);

    // HostSink preserves NotFound (IO_FAILED = 5) vs PermissionDenied (CAPABILITY_REQUIRED = 6)
    // across both bni and native bnc staticlib boundaries.
    let dir = TestDir::new("log-host-io-kinds").expect("create log io dir");
    let missing_log = dir
        .join("missing-parent-dir")
        .join("app.log")
        .display()
        .to_string()
        .replace('\\', "\\\\");
    let io_prog = dir.join("io_kinds.bn");
    fs::write(
        &io_prog,
        format!(
            "IMPORT BNLog AS Log\nIMPORT HOST.FileSystem AS FS\n\
             FUNCTION Start() AS VOID\n\
             LET made AS Log.Logger OR Error = Log.Logger.New(\"app\", \"JSON\", \"{missing_log}\")\n\
             IF made IS Error THEN\nPRINT made.Code, made.Operation, made.Cause\nELSE\nPRINT \"ok\"\nEND IF\n\
             END FUNCTION\n"
        ),
    )
    .expect("write io_kinds.bn");
    let built_bin = dir.join(format!("io_kinds{}", std::env::consts::EXE_SUFFIX));
    let built = bnc()
        .args([
            io_prog.to_str().expect("source"),
            "-o",
            built_bin.to_str().expect("binary"),
        ])
        .output()
        .expect("compile io_kinds");
    assert_eq!(
        built.status.code(),
        Some(0),
        "bnc io_kinds failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut outputs = Vec::new();
    for env_policy in [None, Some("deny")] {
        let mut interp = bni();
        interp.args(["run", io_prog.to_str().expect("source")]);
        let mut native = Command::new(&built_bin);
        if let Some(policy) = env_policy {
            interp.env("BN_FS_POLICY", policy);
            native.env("BN_FS_POLICY", policy);
        }
        let interp_out = interp.output().expect("run bni io_kinds");
        let native_out = native.output().expect("run bnc io_kinds");
        let interp_text = String::from_utf8_lossy(&interp_out.stdout).into_owned();
        let native_text = String::from_utf8_lossy(&native_out.stdout).into_owned();
        assert!(
            interp_text.starts_with("5 BNLog.Logger.New "),
            "bni env={env_policy:?}: {interp_text}"
        );
        assert_eq!(
            interp_text, native_text,
            "bni vs bnc mismatch for env={env_policy:?}"
        );
        outputs.push(interp_text);
    }
    assert_ne!(
        outputs[0], outputs[1],
        "NotFound cause must differ from policy-denied PermissionDenied cause"
    );
}

/// A logger created inside an `ASYNC` task writes the same record on both
/// backends. The task's copy owns the logger.
#[test]
fn a_task_logger_matches_on_both_backends() {
    for backend in ["bni", "bnc"] {
        let dir = TestDir::new("task-log").expect("create task log dir");
        let log_path = dir.join(format!("task-{backend}.jsonl"));
        let log = log_path.display().to_string().replace('\\', "\\\\");
        let source_path = dir.join(format!("task-{backend}.bn"));
        fs::write(
            &source_path,
            format!(
                "IMPORT BNLog AS Log\nIMPORT BNDispatch AS Dispatch\n\
                 IMPORT HOST.FileSystem AS FS\nASYNC FUNCTION Work() AS VOID\n\
                 LET made AS Log.Logger OR Error = Log.Logger.New(\"task\", \"JSON\", \"{log}\")\n\
                 IF made IS Error THEN\nPRINT made.Code\nELSE\n\
                 LET logger AS Log.Logger = made\nLET event AS Log.Event\n\
                 event.detail = \"from-task\"\n\
                 LET wrote AS VOID OR Error = logger.Info(\"inside\", event)\n\
                 PRINT wrote IS Error\nEND IF\nEND FUNCTION\nFUNCTION Start() AS VOID\n\
                 LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Serial()\n\
                 IF queue IS Error THEN\nPRINT \"queue\"\nELSE\n\
                 LET ticket AS Dispatch.Ticket OR Error = ASYNC queue Work()\n\
                 IF ticket IS Error THEN\nPRINT \"ticket\"\nELSE\n\
                 LET result AS VOID OR Error = AWAIT ticket(1000)\n\
                 PRINT result IS Error\nEND IF\nEND IF\nEND FUNCTION\n"
            ),
        )
        .expect("write task logger");
        let source = source_path.to_str().expect("source path");
        let (stdout, stderr, status) = if backend == "bni" {
            let output = bni()
                .args(["run", source])
                .output()
                .expect("run task logger");
            (output.stdout, output.stderr, output.status.code())
        } else {
            let binary = dir.join(format!("task-bin{}", std::env::consts::EXE_SUFFIX));
            let built = bnc()
                .args([source, "-o", binary.to_str().expect("binary path")])
                .output()
                .expect("compile task logger");
            assert_eq!(
                built.status.code(),
                Some(0),
                "build failed: {}",
                String::from_utf8_lossy(&built.stderr)
            );
            let output = Command::new(&binary)
                .output()
                .expect("run compiled task logger");
            (output.stdout, output.stderr, output.status.code())
        };
        let text = String::from_utf8_lossy(&stdout);
        assert_eq!(
            status,
            Some(0),
            "{backend} stdout {text} stderr {}",
            String::from_utf8_lossy(&stderr)
        );
        assert_eq!(text, "FALSE\nFALSE\n", "{backend}");
        let record = fs::read_to_string(&log_path).unwrap_or_default();
        assert!(
            record.contains("\"message\":\"inside\""),
            "{backend} log {record}"
        );
        assert!(
            record.contains("\"detail\":\"from-task\""),
            "{backend} log {record}"
        );
    }
}

/// A second `RELEASE` of a `BNLog.Logger` stops the program with
/// `DOUBLE_RELEASE`, the core's uniform text, on both backends (the core
/// owns a library handle's count).
#[test]
fn a_logger_released_twice_is_double_release_on_both_backends() {
    let dir = TestDir::new("log-double-release").expect("create test directory");
    let program = dir.join("double_release.bn");
    fs::write(
        &program,
        "IMPORT BNLog AS Log\n\
         FUNCTION Start() AS VOID\n\
             LET made AS Log.Logger OR Error = Log.Logger.New(\"app\", \"JSON\", \"NULL\")\n\
             IF made IS Log.Logger THEN\n\
                 RELEASE made\n\
                 RELEASE made\n\
             END IF\n\
         END FUNCTION\n",
    )
    .expect("write double_release.bn");
    let interpreted = bni()
        .args(["run".as_ref(), program.as_os_str()])
        .output()
        .expect("run bni");
    let stderr = String::from_utf8_lossy(&interpreted.stderr);
    assert!(!interpreted.status.success(), "bni: {stderr}");
    assert!(stderr.contains("DOUBLE_RELEASE"), "bni: {stderr}");

    let native = super::support::compile_native(&program, &dir);
    let compiled = Command::new(&native).output().expect("run native");
    let stderr = String::from_utf8_lossy(&compiled.stderr);
    assert!(!compiled.status.success(), "bnc: {stderr}");
    assert!(stderr.contains("DOUBLE_RELEASE"), "bnc: {stderr}");
}
