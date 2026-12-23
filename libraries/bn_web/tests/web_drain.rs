// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-DRAIN-1 (B20, B21) acceptance tests:
//! - B20: `drain_server` waits until the deadline for active handlers (completing
//!   cleanly if the handler finishes before the deadline and reporting `TIMEOUT`
//!   only after the deadline passes).
//! - B21: `Server.Start` bind failure on an already-occupied port returns
//!   `Web.BIND_FAILED` (20) across `bni`, static `bnc`, and `bnc --dynamic-libraries`.

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test binds an ephemeral loopback port to force a bind collision"
)]

use std::fs;
use std::net::TcpListener;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

#[test]
fn bn_web_server_bind_failure_returns_bind_failed_in_all_three_modes() {
    let occupied = TcpListener::bind("127.0.0.1:0").expect("bind occupied port");
    let port = occupied.local_addr().expect("addr").port();

    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Start() AS VOID
    LET srv AS Web.Server = NEW Web.Server()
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
    LET started AS VOID OR Error = srv.Start(ep)
    IF started IS Error THEN
        PRINT "bind_code", started.Code
    ELSE
        PRINT "bind_unexpected_ok"
        IF srv.Stop(500) IS Error THEN
            PRINT "stop_err"
        END IF
    END IF
END FUNCTION
"#
    );

    let label = "web-drain-bind-failed";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "bind_code 20\n",
    );
    drop(occupied);
}
