// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-STOP-1 (B164) acceptance tests: a `STOP` inside a `BNWeb.Server` route
//! handler fails only that request with HTTP 500 without terminating the server,
//! and a subsequent request completes normally across `bni`, static `bnc`, and
//! `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test binds an ephemeral loopback port"
)]

use std::fs;
use std::net::TcpListener;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    listener.local_addr().expect("local_addr").port()
}

#[test]
fn bn_web_handler_stop_fails_request_without_ending_server_in_all_three_modes() {
    let port = free_port();
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION HandleStop(req AS Web.Request, resp AS Web.Response) AS VOID
    STOP 1
END FUNCTION

FUNCTION HandleAlive(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.Write("after-stop-ok") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    IF srv.Route("GET", "/stop", HandleStop) IS Error THEN
        PRINT "route1_err"
        STOP 1
    END IF
    IF srv.Route("GET", "/alive", HandleAlive) IS Error THEN
        PRINT "route2_err"
        STOP 1
    END IF

    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        PRINT "addr_err"
        STOP 1
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, {port})
    IF ep IS Error THEN
        PRINT "ep_err"
        STOP 1
    END IF
    IF srv.Start(ep) IS Error THEN
        PRINT "start_err"
        STOP 1
    END IF

    LET client AS Web.Client = NEW Web.Client()
    LET r1 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/stop", 1024)
    IF r1 IS Error THEN
        PRINT "r1_err"
        STOP 1
    END IF
    LET r2 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/alive", 1024)
    IF r2 IS Error THEN
        PRINT "r2_err"
        STOP 1
    END IF
    LET b2 AS STRING OR Error = r2.BodyText(1024)
    IF b2 IS Error THEN
        PRINT "b2_err"
        STOP 1
    END IF

    IF srv.Stop(1000) IS Error THEN
        PRINT "stop_err"
        STOP 1
    END IF

    PRINT r1.Status(), r2.Status(), b2
END FUNCTION
"#
    );

    let label = "web-stop-handler";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "500 200 after-stop-ok\n",
    );
}

/// A run-time diagnostic in a handler (`0.7.md`, "Isolation and conformance")
/// fails its request only. The client learns nothing of it: the diagnostic,
/// which names the source, goes to the server's standard error.
#[test]
fn a_diagnostic_in_a_handler_fails_its_request_and_stays_out_of_the_reply() {
    let port = free_port();
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION HandleBad(req AS Web.Request, resp AS Web.Response) AS VOID
    PRINT 7 % LEN("")
END FUNCTION

FUNCTION HandleGood(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.Write("good") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Get(client AS Web.Client, path AS STRING) AS VOID
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}" + path, 4096)
    IF reply IS Error THEN
        PRINT "no reply", reply.Message
        STOP 1
    END IF
    LET body AS STRING OR Error = reply.BodyText(4096)
    IF body IS Error THEN
        PRINT "no body", body.Message
        STOP 1
    END IF
    PRINT reply.Status(), "[" + body + "]"
END FUNCTION

FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    IF srv.Route("GET", "/bad", HandleBad) IS Error THEN
        STOP 2
    END IF
    IF srv.Route("GET", "/good", HandleGood) IS Error THEN
        STOP 2
    END IF
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        STOP 2
    END IF
    LET endpoint AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {port})
    IF endpoint IS Error THEN
        STOP 2
    END IF
    IF srv.Start(endpoint) IS Error THEN
        STOP 3
    END IF
    LET client AS Web.Client = NEW Web.Client()
    Get(client, "/bad")
    Get(client, "/good")
    Get(client, "/bad")
    Get(client, "/good")
    IF srv.Stop(5000) IS Error THEN
        STOP 4
    END IF
END FUNCTION
"#
    );
    let label = "web-handler-diagnostic";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    let (bni, fixed, dynamic) = WEB.run_three_modes_in(&dir, label, &source);
    for (mode, output) in [
        ("bni", bni),
        ("bnc static", fixed),
        ("bnc dynamic", dynamic),
    ] {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
        let replies: Vec<_> = stdout.lines().collect();
        assert!(output.status.success(), "{mode}: {stdout}\n{stderr}");
        assert_eq!(replies.len(), 4, "{mode}: {stdout}\n{stderr}");
        for bad in [replies[0], replies[2]] {
            assert!(bad.starts_with("500 "), "{mode}: {bad}");
            for detail in ["DIVISION", "Division", "main.bn", "TASK_FAILED"] {
                assert!(!bad.contains(detail), "{mode}: {bad}");
            }
        }
        assert_eq!([replies[1], replies[3]], ["200 [good]"; 2], "{mode}");
        let written = stderr.matches("error[DIVISION_BY_ZERO]: ").count();
        assert_eq!(written, 2, "{mode}: {stderr}");
    }
}
