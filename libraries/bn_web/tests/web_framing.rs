// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The server frames each reply: a handler sets neither the headers that say
//! where a reply ends nor the status of an interim one (`bnweb.md`, "Request
//! and response").

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against loopback servers"
)]

mod served;

use served::{Served, body, request, status};

const FUNCTIONS: &str = r#"FUNCTION Told(result AS VOID OR Error) AS STRING
    IF result IS Error THEN
        IF result.Code = Web.INVALID_ARGUMENT THEN
            RETURN "refused "
        END IF
        RETURN "other error "
    END IF
    RETURN "set "
END FUNCTION

FUNCTION Headers(req AS Web.Request, resp AS Web.Response) AS VOID
    LET told AS STRING = Told(resp.SetHeader("Content-Length", "3")) + Told(resp.SetHeader("transfer-encoding", "chunked"))
    LET more AS STRING = Told(resp.SetHeader("CONNECTION", "close")) + Told(resp.SetHeader("Keep-Alive", "timeout=5"))
    LET last AS STRING = Told(resp.SetHeader("Proxy-Connection", "close")) + Told(resp.SetHeader("Upgrade", "websocket"))
    IF resp.Write(told + more + last + Told(resp.SetHeader("X-Own", "1"))) IS Error THEN
        STOP 1
    END IF
END FUNCTION

FUNCTION Statuses(req AS Web.Request, resp AS Web.Response) AS VOID
    LET low AS STRING = Told(resp.SetStatus(100)) + Told(resp.SetStatus(101)) + Told(resp.SetStatus(199))
    LET high AS STRING = Told(resp.SetStatus(600)) + Told(resp.SetStatus(599)) + Told(resp.SetStatus(200))
    IF resp.Write(low + high) IS Error THEN
        STOP 1
    END IF
END FUNCTION
"#;

const SETUP: &str = r#"    IF server.Route("GET", "/headers", Headers) IS Error OR server.Route("GET", "/statuses", Statuses) IS Error THEN
        STOP 1
    END IF"#;

/// The status of the reply, whether its length is that of its body, and the
/// body.
fn told(port: u16, path: &str) -> String {
    let reply = request(port, "GET", path, "");
    let (head, body) = (
        reply.split("\r\n\r\n").next().unwrap_or("none"),
        body(&reply),
    );
    let length = format!("content-length: {}", body.len());
    let framed = head
        .to_ascii_lowercase()
        .lines()
        .filter(|line| line.starts_with("content-length") || line.starts_with("transfer-encoding"))
        .eq([length]);
    format!("{} {framed} {}", status(&reply), body.trim_end())
}

fn assert_told(label: &str, asked: fn(u16) -> String, expected: &str) {
    let server = Served {
        functions: FUNCTIONS,
        setup: SETUP,
        burst: 1_000,
        trusted_proxy: false,
    };
    server.assert_tells(label, asked, expected);
}

#[test]
fn a_handler_does_not_say_where_its_reply_ends() {
    assert_told(
        "web-framing-headers",
        |port| told(port, "/headers"),
        "200 true refused refused refused refused refused refused set",
    );
}

#[test]
fn a_handler_does_not_answer_with_an_interim_status() {
    assert_told(
        "web-framing-status",
        |port| told(port, "/statuses"),
        "200 true refused refused refused refused set set",
    );
}
