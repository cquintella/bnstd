// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-HARDEN-1 (B396) acceptance tests: cross-provider ARC handles
//! (`BNCrypto.Bytes` and `BNDispatch.Queue`) shared between isolated `cdylib`
//! providers without raw Rust-repr type-punning, across `bni`, static `bnc`,
//! and `bnc --dynamic-libraries`.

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
fn bn_web_crypto_bytes_round_trip_across_providers_in_all_three_modes() {
    let port = free_port();
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT BNCrypto AS Crypto
IMPORT HOST.Net AS Net

FUNCTION HandleEcho(req AS Web.Request, resp AS Web.Response) AS VOID
    LET body AS STRING OR Error = req.Body(4096)
    IF body IS Error THEN
        RETURN
    END IF
    LET digest AS Crypto.Bytes = Crypto.Hash(Crypto.FromText(body))
    LET hex AS STRING = digest.ToHex()
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.Write(hex) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    IF srv.Route("POST", "/echo", HandleEcho) IS Error THEN
        PRINT "route_err"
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

    LET payload AS Crypto.Bytes = Crypto.FromText("hello-crypto-web")
    LET expected AS STRING = Crypto.Hash(payload).ToHex()

    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.PostBytes("http://127.0.0.1:{port}/echo", payload, "application/octet-stream", 4096)
    IF reply IS Error THEN
        PRINT "post_err"
        IF srv.Stop(1000) IS Error THEN
            PRINT "stop_err"
        END IF
        STOP 1
    END IF

    LET status AS INTEGER = reply.Status()
    LET respBytes AS Crypto.Bytes OR Error = reply.BodyBytes(4096)
    IF respBytes IS Error THEN
        PRINT "body_bytes_err"
        IF srv.Stop(1000) IS Error THEN
            PRINT "stop_err"
        END IF
        STOP 1
    END IF

    LET lenBefore AS INTEGER = respBytes.Length()
    LET text AS STRING OR Error = respBytes.ToText()
    IF text IS Error THEN
        PRINT "to_text_err"
        IF srv.Stop(1000) IS Error THEN
            PRINT "stop_err"
        END IF
        STOP 1
    END IF

    respBytes.Zeroize()
    LET lenAfter AS INTEGER = respBytes.Length()
    LET hexAfter AS STRING = respBytes.ToHex()

    IF srv.Stop(1000) IS Error THEN
        PRINT "stop_err"
        STOP 1
    END IF

    PRINT status
    PRINT lenBefore
    PRINT lenAfter
    IF text = expected AND hexAfter = "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000" THEN
        PRINT "MATCH"
    ELSE
        PRINT "MISMATCH:" + text + ":" + hexAfter
    END IF
END FUNCTION
"#
    );

    let label = "web-cross-crypto-bytes";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "200\n64\n64\nMATCH\n",
    );
}

#[test]
fn bn_web_dispatch_queue_round_trip_across_providers_in_all_three_modes() {
    let port = free_port();
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT BNDispatch AS Dispatch
IMPORT HOST.Net AS Net

FUNCTION HandleQueued(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error THEN
        RETURN
    END IF
    IF resp.Write("queued:" + req.Target()) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET q AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(2)
    IF q IS Error THEN
        PRINT "queue_err"
        STOP 1
    END IF

    LET srv AS Web.Server = NEW Web.Server()
    IF srv.UseQueue(q) IS Error THEN
        PRINT "use_queue_err"
        STOP 1
    END IF
    IF srv.Route("GET", "/queued", HandleQueued) IS Error THEN
        PRINT "route_err"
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
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/queued", 4096)
    IF reply IS Error THEN
        PRINT "get_err"
        IF srv.Stop(1000) IS Error THEN
            PRINT "stop_err"
        END IF
        STOP 1
    END IF

    LET status AS INTEGER = reply.Status()
    LET body AS STRING OR Error = reply.BodyText(4096)
    IF body IS Error THEN
        PRINT "body_err"
        IF srv.Stop(1000) IS Error THEN
            PRINT "stop_err"
        END IF
        STOP 1
    END IF

    IF srv.Stop(1000) IS Error THEN
        PRINT "stop_err"
        STOP 1
    END IF
    IF q.Close(1000) IS Error THEN
        PRINT "close_err"
        STOP 1
    END IF

    PRINT status
    PRINT body
END FUNCTION
"#
    );

    let label = "web-cross-dispatch-queue";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "200\nqueued:/queued\n",
    );
}
