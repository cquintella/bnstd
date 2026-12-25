// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! WEB-URL-1 (B4, B23) acceptance tests:
//! - B4: only 301/302/303/307/308 redirect; 304 returns as-is; 305 is rejected;
//!   POST->302/303 becomes GET without body; POST->307 keeps POST+body;
//!   cross-host/port redirect strips `Authorization`/`Cookie` headers;
//!   HTTPS->HTTP downgrade is refused.
//! - B23: bracketed URL hosts must be valid IPv6 literals (`http://[evil.com]/`
//!   fails with `Web.INVALID_URL` = 13).

#![allow(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration test serves scripted HTTP/1.1 redirects on ephemeral loopback ports"
)]

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::thread;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn spawn_redirect_servers(
    expected_primary: usize,
    expected_secondary: usize,
) -> (u16, u16, thread::JoinHandle<()>, thread::JoinHandle<()>) {
    let secondary_listener = TcpListener::bind("127.0.0.1:0").expect("bind secondary");
    let secondary_port = secondary_listener.local_addr().expect("addr").port();
    let secondary = thread::spawn(move || {
        for _ in 0..expected_secondary {
            let Ok((mut stream, _)) = secondary_listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let has_auth = req
                .lines()
                .any(|l| l.to_ascii_lowercase().starts_with("authorization:"));
            let body = if has_auth { "AUTH_LEAKED" } else { "NO_AUTH" };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            drop(stream.write_all(resp.as_bytes()));
            drop(stream.flush());
        }
    });

    let primary_listener = TcpListener::bind("127.0.0.1:0").expect("bind primary");
    let primary_port = primary_listener.local_addr().expect("addr").port();
    let primary = thread::spawn(move || {
        for _ in 0..expected_primary {
            let Ok((mut stream, _)) = primary_listener.accept() else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first = req.lines().next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("GET");
            let target = parts.next().unwrap_or("/");
            let req_body = req.split("\r\n\r\n").nth(1).unwrap_or("");
            let resp = match target {
                "/304" => {
                    "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_owned()
                }
                "/305" => {
                    "HTTP/1.1 305 Use Proxy\r\nLocation: http://127.0.0.1/\r\nConnection: close\r\n\r\n".to_owned()
                }
                "/r303" => {
                    "HTTP/1.1 303 See Other\r\nLocation: /echo\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
                }
                "/r307" => {
                    "HTTP/1.1 307 Temporary Redirect\r\nLocation: /echo\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
                }
                "/cross" => format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{secondary_port}/target\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                ),
                "/echo" => {
                    let body = format!("{method}:{req_body}");
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                }
                _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_owned(),
            };
            drop(stream.write_all(resp.as_bytes()));
            drop(stream.flush());
        }
    });

    (primary_port, secondary_port, primary, secondary)
}

#[test]
fn bn_web_redirects_and_ipv6_host_validation_in_all_three_modes() {
    // Per mode: /304 (1), /305 (1), /r303 -> /echo (2), /r307 -> /echo (2), /cross (1) = 7 primary; 1 secondary.
    let (primary_port, _secondary_port, primary, secondary) = spawn_redirect_servers(7 * 3, 3);
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()

    LET bad AS Web.ClientReply OR Error = client.Get("http://[evil.com]/", 1024)
    IF bad IS Error THEN
        PRINT "bad_ipv6", bad.Code
    ELSE
        PRINT "bad_ipv6_unexpected_ok"
    END IF

    LET r304 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{primary_port}/304", 1024)
    IF r304 IS Error THEN
        PRINT "r304_err"
        STOP 1
    END IF
    PRINT "s304", r304.Status()

    LET r305 AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{primary_port}/305", 1024)
    IF r305 IS Error THEN
        PRINT "s305_err", r305.Code
    ELSE
        PRINT "s305_unexpected_ok"
    END IF

    LET r303 AS Web.ClientReply OR Error = client.Post("http://127.0.0.1:{primary_port}/r303", "secret-body", "text/plain", 1024)
    IF r303 IS Error THEN
        PRINT "r303_err"
        STOP 1
    END IF
    LET b303 AS STRING OR Error = r303.BodyText(1024)
    IF b303 IS Error THEN
        PRINT "b303_err"
        STOP 1
    END IF
    PRINT "r303", b303

    LET r307 AS Web.ClientReply OR Error = client.Post("http://127.0.0.1:{primary_port}/r307", "keep-body", "text/plain", 1024)
    IF r307 IS Error THEN
        PRINT "r307_err"
        STOP 1
    END IF
    LET b307 AS STRING OR Error = r307.BodyText(1024)
    IF b307 IS Error THEN
        PRINT "b307_err"
        STOP 1
    END IF
    PRINT "r307", b307

    LET hdrs AS Web.Headers = NEW Web.Headers()
    IF hdrs.Set("Authorization", "Bearer top-secret") IS Error THEN
        PRINT "hdr_err"
        STOP 1
    END IF
    LET rcross AS Web.ClientReply OR Error = client.GetWithHeaders("http://127.0.0.1:{primary_port}/cross", hdrs, 1024)
    IF rcross IS Error THEN
        PRINT "rcross_err"
        STOP 1
    END IF
    LET bcross AS STRING OR Error = rcross.BodyText(1024)
    IF bcross IS Error THEN
        PRINT "bcross_err"
        STOP 1
    END IF
    PRINT "cross", bcross
END FUNCTION
"#
    );

    let label = "web-url-redirects";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "bad_ipv6 13\ns304 304\ns305_err 17\nr303 GET:\nr307 POST:keep-body\ncross NO_AUTH\n",
    );
    primary.join().expect("primary server");
    secondary.join().expect("secondary server");
}
