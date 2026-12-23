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
