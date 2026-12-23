// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-CB-1 (B398, B399) acceptance tests: live HTTP server filter failure /
//! `STOP` short-circuits with HTTP 500 without running the route handler,
//! keeps the server alive for subsequent requests, and releases callback error
//! strings cleanly across `bni`, static `bnc`, and `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test runs real BN programs on ephemeral loopback ports"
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
fn bn_web_live_filter_stop_returns_500_without_running_route_and_keeps_server_alive() {
    let port = free_port();
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION GuardFilter(req AS Web.Request, resp AS Web.Response) AS VOID
    IF req.Target() = "/boom" THEN
        STOP 1
    END IF
END FUNCTION

FUNCTION HandleBoom(req AS Web.Request, resp AS Web.Response) AS VOID
    PRINT "ROUTE_SHOULD_NOT_RUN"
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.Write("bad") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION HandleOk(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.Write("still-alive") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    IF srv.AddFilter(GuardFilter) IS Error THEN
        PRINT "use_err"
        STOP 1
    END IF
    IF srv.Route("GET", "/boom", HandleBoom) IS Error THEN
        PRINT "route_boom_err"
        STOP 1
    END IF
    IF srv.Route("GET", "/ok", HandleOk) IS Error THEN
        PRINT "route_ok_err"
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
    LET r1 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/boom", 4096)
    IF r1 IS Error THEN
        PRINT "r1_err"
        STOP 1
    END IF
    LET s1 AS INTEGER = r1.Status()

    LET r2 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/ok", 4096)
    IF r2 IS Error THEN
        PRINT "r2_err"
        STOP 1
    END IF
    LET s2 AS INTEGER = r2.Status()
    LET b2 AS STRING OR Error = r2.BodyText(4096)
    IF b2 IS Error THEN
        PRINT "b2_err"
        STOP 1
    END IF

    IF srv.Stop(1000) IS Error THEN
        PRINT "stop_err"
        STOP 1
    END IF

    PRINT s1
    PRINT s2
    PRINT b2
END FUNCTION
"#
    );

    let label = "web-callbacks-filter-stop";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "500\n200\nstill-alive\n",
    );
}
