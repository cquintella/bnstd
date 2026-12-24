// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-LOG-1 (B373) acceptance test:
//! `Web.Client.New(logger)` and `Web.Server.New(logger)` deliver structured
//! access records to a real pure-BN `BNLog.Logger.ToFile(...)` in all three
//! execution modes (`bni`, static `bnc`, `bnc --dynamic-libraries`), stripping
//! query strings and without resolving `BNLog.Logger` as a native payload.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::too_many_lines,
    reason = "integration test embeds a BN program, reserves an ephemeral loopback port, and inspects output log files"
)]

use std::fs;
use std::net::TcpListener;

use bn_provider_test::{Provider, ScratchDir};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

#[test]
fn bn_web_client_and_server_log_to_real_bnlog_file_in_all_three_modes() {
    let port = free_port();
    let label = "web-logger-parity";
    let dir = ScratchDir::new(label);
    let server_log = dir.join("server.log");
    let client_log = dir.join("client.log");
    let quoted = |path: &std::path::Path| {
        let path = path.to_str().expect("a UTF-8 log path");
        path.replace('\\', "\\\\")
    };
    let (server_log_str, client_log_str) = (quoted(&server_log), quoted(&client_log));

    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT BNLog AS Log
IMPORT HOST.Net AS Net
IMPORT HOST.FileSystem AS FS

FUNCTION HandleHello(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.Write("hello-logged") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET sPath AS STRING = "{server_log_str}"
    LET cPath AS STRING = "{client_log_str}"
    IF FS.Exists(sPath) IS BOOLEAN THEN
        LET ig1 AS VOID OR Error = FS.DeleteFile(sPath)
        IF ig1 IS Error THEN
            PRINT "del_s_err"
        END IF
    END IF
    IF FS.Exists(cPath) IS BOOLEAN THEN
        LET ig2 AS VOID OR Error = FS.DeleteFile(cPath)
        IF ig2 IS Error THEN
            PRINT "del_c_err"
        END IF
    END IF

    LET sLog AS Log.Logger OR Error = Log.Logger.ToFile("websrv", "localhost", Log.FORMAT_APACHE, sPath)
    IF sLog IS Error THEN
        PRINT "slog_err", sLog.Code
        STOP 1
    END IF
    LET cLog AS Log.Logger OR Error = Log.Logger.ToFile("webcli", "localhost", Log.FORMAT_SYSLOG, cPath)
    IF cLog IS Error THEN
        PRINT "clog_err", cLog.Code
        STOP 1
    END IF

    LET srv AS Web.Server OR Error = Web.Server.New(sLog)
    IF srv IS Error THEN
        PRINT "srv_new_err", srv.Code
        STOP 1
    END IF
    IF srv.Route("GET", "/hello", HandleHello) IS Error THEN
        PRINT "route_err"
        STOP 1
    END IF
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        STOP 1
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {port})
    IF ep IS Error THEN
        STOP 1
    END IF
    IF srv.Start(ep) IS Error THEN
        PRINT "start_err"
        STOP 1
    END IF

    LET cli AS Web.Client OR Error = Web.Client.New(cLog)
    IF cli IS Error THEN
        PRINT "cli_new_err", cli.Code
        STOP 1
    END IF
    LET reply AS Web.ClientReply OR Error = cli.Get("http://127.0.0.1:{port}/hello?secret=do-not-log", 4096)
    IF reply IS Error THEN
        PRINT "get_err", reply.Code
        STOP 1
    END IF
    PRINT "status", reply.Status()
    IF cli.Close() IS Error THEN
        PRINT "cli_close_err"
    END IF
    IF srv.Close(2000) IS Error THEN
        PRINT "srv_close_err"
    END IF
    IF sLog.Close() IS Error THEN
        PRINT "slog_close_err"
    END IF
    IF cLog.Close() IS Error THEN
        PRINT "clog_close_err"
    END IF

    LET sf AS FS.File OR Error = FS.Open(sPath, FS.READ)
    IF sf IS Error THEN
        PRINT "sf_open_err"
        STOP 1
    END IF
    LET sText AS STRING OR Error = sf.ReadAll()
    LET ig3 AS VOID OR Error = sf.Close()
    IF ig3 IS Error THEN
        PRINT "sf_close_err"
    END IF
    IF sText IS Error THEN
        PRINT "sf_read_err"
        STOP 1
    END IF

    LET cf AS FS.File OR Error = FS.Open(cPath, FS.READ)
    IF cf IS Error THEN
        PRINT "cf_open_err"
        STOP 1
    END IF
    LET cText AS STRING OR Error = cf.ReadAll()
    LET ig4 AS VOID OR Error = cf.Close()
    IF ig4 IS Error THEN
        PRINT "cf_close_err"
    END IF
    IF cText IS Error THEN
        PRINT "cf_read_err"
        STOP 1
    END IF

    PRINT "SLOG_BEGIN"
    PRINT sText
    PRINT "SLOG_END"
    PRINT "CLOG_BEGIN"
    PRINT cText
    PRINT "CLOG_END"
END FUNCTION
"#
    );

    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    let (bni, bnc_static, bnc_dynamic) = WEB.run_three_modes_in(&dir, label, &source);
    for (mode, output) in [
        ("bni", bni),
        ("static bnc", bnc_static),
        ("dynamic bnc", bnc_dynamic),
    ] {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "{mode} failed: status={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
            output.status
        );
        assert!(
            stderr.is_empty(),
            "{mode} produced unexpected stderr:\n{stderr}"
        );
        assert!(
            stdout.contains("status 200\n"),
            "{mode}: expected status 200, got:\n{stdout}"
        );
        let slog = stdout
            .split("SLOG_BEGIN\n")
            .nth(1)
            .and_then(|s| s.split("SLOG_END").next())
            .expect("SLOG markers");
        let clog = stdout
            .split("CLOG_BEGIN\n")
            .nth(1)
            .and_then(|s| s.split("CLOG_END").next())
            .expect("CLOG markers");
        assert!(
            slog.contains("\"GET /hello HTTP/1.1\" 200 12"),
            "{mode}: server log missing access record:\n{slog}"
        );
        assert!(
            !slog.contains("secret"),
            "{mode}: server log leaked query string:\n{slog}"
        );
        assert!(
            clog.contains("\"GET /hello HTTP/1.1\" 200 12") && clog.contains("webcli"),
            "{mode}: client log missing syslog access record:\n{clog}"
        );
        assert!(
            !clog.contains("secret"),
            "{mode}: client log leaked query string:\n{clog}"
        );
    }
}
