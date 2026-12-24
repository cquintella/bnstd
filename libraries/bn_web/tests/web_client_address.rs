// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Who the client is behind a trusted proxy (`bnweb.md`, "The client behind a
//! proxy"): the address the proxy wrote, for the program and for the rate limit.

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against loopback servers"
)]

mod served;

use served::{Served, body, request, status};

const WHO: &str = r#"FUNCTION Who(req AS Web.Request, resp AS Web.Response) AS VOID
    LET peer AS Net.Address OR Error = req.PeerAddress()
    LET client AS Net.Address OR Error = req.EffectiveClientAddress()
    IF peer IS Error OR client IS Error THEN
        STOP 1
    END IF
    IF resp.Write(peer.ToString() + " " + client.ToString()) IS Error THEN
        STOP 1
    END IF
END FUNCTION
"#;

const SETUP: &str = r#"    IF server.Route("GET", "/", Who) IS Error THEN
        STOP 1
    END IF"#;

const BURST: usize = 3;
const TRIES: usize = 12;

/// What the program is told for each `X-Forwarded-For` a proxy can send.
fn seen(port: u16) -> String {
    [
        "",
        "X-Forwarded-For: 203.0.113.7\r\n",
        "X-Forwarded-For: 9.9.9.9, 203.0.113.7\r\n",
        "X-Forwarded-For: 9.9.9.9\r\nX-Forwarded-For: 2001:db8::7\r\n",
        "X-Forwarded-For: 9.9.9.9, nobody\r\n",
        "X-Forwarded-For: 9.9.9.9,\r\n",
        "X-Forwarded-For: 203.0.113.7:4711\r\n",
    ]
    .map(|headers| body(&request(port, "GET", "/", headers)).to_owned())
    .join("; ")
}

#[test]
fn the_program_sees_the_address_the_proxy_wrote() {
    let server = Served {
        functions: WHO,
        setup: SETUP,
        burst: 1_000,
        trusted_proxy: true,
    };
    server.assert_tells(
        "web-client-address-proxy",
        seen,
        "127.0.0.1 127.0.0.1; 127.0.0.1 203.0.113.7; 127.0.0.1 203.0.113.7; \
         127.0.0.1 2001:db8::7; 127.0.0.1 127.0.0.1; 127.0.0.1 127.0.0.1; 127.0.0.1 127.0.0.1",
    );
}

#[test]
fn without_a_trusted_proxy_the_header_says_nothing() {
    let server = Served {
        functions: WHO,
        setup: SETUP,
        burst: 1_000,
        trusted_proxy: false,
    };
    server.assert_tells(
        "web-client-address-direct",
        |port| {
            body(&request(
                port,
                "GET",
                "/",
                "X-Forwarded-For: 203.0.113.7\r\n",
            ))
            .to_owned()
        },
        "127.0.0.1 127.0.0.1",
    );
}

/// One client, through its proxy, says that it is another one each time.
fn forged(port: u16) -> String {
    let refused = (0..TRIES).any(|at| {
        let header = format!("X-Forwarded-For: 198.51.100.{at}, 203.0.113.7\r\n");
        status(&request(port, "GET", "/", &header)) == "429"
    });
    let other = request(port, "GET", "/", "X-Forwarded-For: 203.0.113.8\r\n");
    format!("{refused} {}", status(&other))
}

#[test]
fn a_client_does_not_choose_the_address_the_rate_limit_counts() {
    let server = Served {
        functions: WHO,
        setup: SETUP,
        burst: BURST,
        trusted_proxy: true,
    };
    server.assert_tells("web-client-address-forged", forged, "true 200");
}
