// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `0.7.md`, `HOST.Net`, and `bnweb.md`, `Web.LIMIT`: the socket-handle quota
//! is one for the process. A socket BNWeb opens takes a place of it, and a
//! socket closed on either side gives its place to the other.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration tests run BN servers on ephemeral loopback ports"
)]

use std::fs;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// 255 sockets of the program leave one place, which the server's listener
/// and a socket of the program take in turn.
const PROGRAM: &str = r#"IMPORT HOST.Net AS Net
IMPORT BNWeb AS Web

FUNCTION Serve(srv AS Web.Server, ep AS Net.Endpoint, what AS STRING) AS VOID
    LET done AS VOID OR Error = srv.Start(ep)
    IF done IS Error THEN
        PRINT what, done.Code = Web.LIMIT
    ELSE
        PRINT what, "serving"
    END IF
END FUNCTION

FUNCTION Turn(ep AS Net.Endpoint) AS VOID
    LET srv AS Web.Server = NEW Web.Server()
    Serve(srv, ep, "one place left:")
    LET refused AS Net.UDPSocket OR Error = Net.UDPBind(ep)
    PRINT "taken by the server:", refused IS Error
    IF srv.Stop(1000) IS Error THEN
        PRINT "stop failed"
    END IF
    LET last AS Net.UDPSocket OR Error = Net.UDPBind(ep)
    IF last IS Error THEN
        PRINT "the server kept its place:", last.Message
        RETURN
    END IF
    LET late AS Web.Server = NEW Web.Server()
    Serve(late, ep, "no place left:")
    last.Close()
    Serve(late, ep, "given back:")
    IF late.Stop(1000) IS Error THEN
        PRINT "stop failed"
    END IF
END FUNCTION

FUNCTION Fill(ep AS Net.Endpoint, count AS INTEGER) AS VOID
    IF count = 0 THEN
        Turn(ep)
        RETURN
    END IF
    LET held AS Net.UDPSocket OR Error = Net.UDPBind(ep)
    IF held IS Error THEN
        PRINT "bind failed:", held.Message
        RETURN
    END IF
    Fill(ep, count - 1)
END FUNCTION

FUNCTION Start() AS VOID
    LET addr AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF addr IS Error THEN
        STOP 1
    END IF
    LET ep AS Net.Endpoint OR Error = Net.Endpoint.Create(addr, 0)
    IF ep IS Error THEN
        STOP 1
    END IF
    Fill(ep, 255)
END FUNCTION
"#;

#[test]
fn a_place_goes_from_the_program_to_the_server_and_back() {
    let label = "web-socket-quota";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, PROGRAM).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "one place left: serving\ntaken by the server: TRUE\nno place left: TRUE\ngiven back: serving\n",
    );
}
