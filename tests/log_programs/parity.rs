// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{bnc, bni, workspace_root};
use std::fs;
use std::process::Command;

fn native_matches_interpreter(relative_path: &str) {
    let path = workspace_root().join(relative_path);
    let output_path = std::env::temp_dir().join(format!(
        "basicnext-parity-{}-{}",
        std::process::id(),
        relative_path.replace(['/', '.'], "_")
    ));
    let _ = fs::remove_file(&output_path);
    let built = bnc()
        .args([path.as_os_str(), "-o".as_ref(), output_path.as_os_str()])
        .output()
        .expect("run bnc");
    assert_eq!(
        built.status.code(),
        Some(0),
        "build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let compiled = Command::new(&output_path)
        .output()
        .expect("run compiled artifact");
    let interpreted = bni()
        .args(["run".as_ref(), path.as_os_str()])
        .output()
        .expect("run interpreter");
    let _ = fs::remove_file(&output_path);
    assert_eq!(
        compiled.status.code(),
        interpreted.status.code(),
        "status code"
    );
    assert_eq!(compiled.stdout, interpreted.stdout, "stdout");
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
}

/// A logger created inside an `ASYNC` task writes the same record on both
/// backends. The task's copy owns the logger.
#[test]
fn a_task_logger_matches_on_both_backends() {
    for backend in ["bni", "bnc"] {
        let log_path = std::env::temp_dir().join(format!(
            "basicnext-task-log-{}-{}.jsonl",
            std::process::id(),
            backend
        ));
        let _ = fs::remove_file(&log_path);
        let log = log_path.display().to_string().replace('\\', "\\\\");
        let source_path = std::env::temp_dir().join(format!(
            "basicnext-task-log-{}-{}.bn",
            std::process::id(),
            backend
        ));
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
            let binary =
                std::env::temp_dir().join(format!("basicnext-task-log-bin-{}", std::process::id()));
            let _ = fs::remove_file(&binary);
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
            let _ = fs::remove_file(&binary);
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
        let _ = fs::remove_file(&log_path);
        let _ = fs::remove_file(&source_path);
    }
}
