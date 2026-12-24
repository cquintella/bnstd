// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A `HEAD` request without a route of its own is answered by the `GET` route,
//! with the length of the body it leaves out (`bnweb.md`, "Routes").

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against loopback servers"
)]

mod served;

use served::{Served, body, request, status};

const FUNCTIONS: &str = r#"FUNCTION Text(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(203) IS Error OR resp.SetHeader("X-Kind", "get " + req.Method()) IS Error OR resp.Write("héllo") IS Error THEN
        STOP 1
    END IF
END FUNCTION

FUNCTION Own(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(202) IS Error OR resp.SetHeader("X-Kind", "head " + req.Method()) IS Error THEN
        STOP 1
    END IF
END FUNCTION

FUNCTION Nothing(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(204) IS Error THEN
        STOP 1
    END IF
END FUNCTION
"#;

const SETUP: &str = r#"    IF server.Route("GET", "/text", Text) IS Error OR server.Route("GET", "/own", Text) IS Error OR server.Route("HEAD", "/own", Own) IS Error THEN
        STOP 1
    END IF
    IF server.Route("GET", "/nothing", Nothing) IS Error OR server.Route("GET", "/items/:id", Text) IS Error THEN
        STOP 1
    END IF"#;

/// The status, the length, the kind and the body of the reply to `HEAD`.
fn heads(port: u16) -> String {
    ["/text", "/items/7", "/own", "/nothing", "/missing"]
        .map(|path| {
            let reply = request(port, "HEAD", path, "");
            let header = |name: &str| {
                let found = reply
                    .lines()
                    .filter_map(|line| line.split_once(": "))
                    .find(|(key, _)| key.eq_ignore_ascii_case(name));
                found.map_or("-", |(_, value)| value)
            };
            format!(
                "{} {} {} [{}]",
                status(&reply),
                header("content-length"),
                header("x-kind"),
                body(&reply)
            )
        })
        .join("; ")
}

#[test]
fn head_is_answered_by_the_get_route_without_its_body() {
    let server = Served {
        functions: FUNCTIONS,
        setup: SETUP,
        burst: 1_000,
        trusted_proxy: false,
    };
    server.assert_tells(
        "web-head",
        heads,
        "203 6 get HEAD []; 203 6 get HEAD []; 202 - head HEAD []; 204 - - []; 404 9 - []",
    );
}
