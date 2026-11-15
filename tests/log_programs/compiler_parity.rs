// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::support::{TestDir, bni, compile_native, run, workspace_root};
use std::process::Command;
use std::time::Duration;

const PROCESS_TIMEOUT: Duration = Duration::from_secs(30);

fn execute(command: &mut Command, input: Option<&[u8]>) -> super::support::ProcessOutput {
    run(command, input, PROCESS_TIMEOUT).expect("run child process")
}

/// A log file the filesystem policy denies is `Error(Log.IO_FAILED)` from
/// `Logger.New` on both backends, and the program goes on (bnlog.md "Errors").
#[test]
fn denied_log_file_is_io_failed_on_both_backends() {
    let path = workspace_root().join("tests/host/log_denied.bn");
    let build = TestDir::new("log-denied").expect("create directory");
    let artifact = compile_native(&path, &build);
    for policy in ["deny", "read-only"] {
        let interpreted = execute(
            bni()
                .arg("run")
                .arg(&path)
                .current_dir(build.path())
                .env("BN_FS_POLICY", policy),
            None,
        );
        let compiled = execute(
            Command::new(&artifact)
                .current_dir(build.path())
                .env("BN_FS_POLICY", policy),
            None,
        );
        for (backend, output) in [("bni", &interpreted), ("native", &compiled)] {
            assert_eq!(output.status.code(), Some(0), "{policy} {backend}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "TRUE BNLog.Logger.New\nwent on\n",
                "{policy} {backend}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        assert!(
            !build.join("bn-log-denied.log").exists(),
            "{policy}: a denied log file was created"
        );
    }
}

/// The `BNLog` API (bnlog.md, "API (0.6.5)"): JSON, SYSLOG and APACHE
/// records from `Log.Event` and `Log.Apache`, defaults, the minimum level,
/// the null destination and `Close`, on both backends. Only the record time,
/// the host name and the process identifier may differ.
#[test]
fn bnlog_api_matches_on_both_backends() {
    let path = workspace_root().join("tests/host/log_api.bn");
    let build = TestDir::new("log-api").expect("create directory");
    let artifact = compile_native(&path, &build);
    let event =
        "\"fields\":{\"code\":\"7\",\"route\":\"/signin\",\"service\":\"users\",\"user\":\"ana\"}";
    let expected = format!(
        "{{{event},\"label\":\"app\",\"level\":\"INFO\",\"message\":\"signed in\",\"timestamp\":\"T\"}}\n\
         {{{event},\"label\":\"app\",\"level\":\"DEBUG\",\"message\":\"written now\",\"timestamp\":\"T\"}}\n\
         <12>1 T H app P - - slow code=7 route=/signin user=ana\n\
         10.0.0.1 - - [T] \"GET /items HTTP/1.1\" 200 - \"-\" \"curl\"\n\
         {{\"fields\":{{\"http.method\":\"GET\",\"http.path\":\"/items\",\
         \"http.protocol\":\"HTTP/1.1\",\"http.remote\":\"10.0.0.1\",\"http.status\":\"200\"}},\
         \"label\":\"app\",\"level\":\"HTTP\",\"message\":\"\",\"timestamp\":\"T\"}}\n\
         FALSE FALSE FALSE FALSE FALSE\nFALSE FALSE FALSE FALSE FALSE\nFALSE FALSE FALSE\n"
    );
    let masked = |stdout: &[u8]| {
        String::from_utf8_lossy(stdout)
            .lines()
            .map(|line| {
                if let (Some(start), Some(end)) = (line.find("\"timestamp\":\""), line.rfind("\"}"))
                {
                    format!("{}\"timestamp\":\"T{}", &line[..start], &line[end..])
                } else if let (Some(start), Some(end)) = (line.find(" ["), line.find(" +0000]")) {
                    format!("{} [T{}", &line[..start], &line[end + " +0000".len()..])
                } else if line.starts_with('<') {
                    // SYSLOG: PRI and VERSION, TIMESTAMP, HOSTNAME, APP-NAME, PROCID.
                    let mut parts = line.splitn(6, ' ').collect::<Vec<_>>();
                    parts[1] = "T";
                    parts[2] = "H";
                    parts[4] = "P";
                    parts.join(" ")
                } else {
                    line.to_owned()
                }
            })
            .map(|line| line + "\n")
            .collect::<String>()
    };
    let interpreted = execute(bni().arg("run").arg(&path), None);
    let compiled = execute(&mut Command::new(&artifact), None);
    for (backend, output) in [("bni", &interpreted), ("native", &compiled)] {
        assert_eq!(output.status.code(), Some(0), "{backend}");
        assert_eq!(masked(&output.stdout), expected, "{backend}");
    }
}
