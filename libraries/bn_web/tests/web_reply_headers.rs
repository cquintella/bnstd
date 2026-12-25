// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A reply header with bytes outside ASCII (RFC 9110, section 5.5) reaches the
//! program as text (`bnweb.md`, "Client transfer, verbs, and reply data").

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against a loopback server"
)]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

fn request_head(stream: &mut TcpStream) -> Vec<u8> {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).expect("read the request") == 1 {
        head.push(byte[0]);
    }
    head
}

/// Answers `/start` with headers outside ASCII and a redirect, and `/<UTF-8>`
/// or anything else with the request line and cookie it received.
fn serve(listener: &TcpListener) {
    for stream in listener.incoming() {
        let mut stream = stream.expect("accept");
        let head = request_head(&mut stream);
        let mut reply = Vec::new();
        if head.starts_with(b"GET /start ") {
            reply.extend_from_slice(b"HTTP/1.1 200 OK\r\nX-Utf: a\xc3\xa7\xc3\xa3o\r\nX-Latin: caf\xe9\r\nSet-Cookie: note=\xc3\xa9; Path=/\r\n");
        } else if head.starts_with(b"GET /move ") {
            reply.extend_from_slice(b"HTTP/1.1 302 Found\r\nLocation: /caf\xc3\xa9\r\n");
        } else {
            let head = String::from_utf8_lossy(&head).to_lowercase();
            let seen = head.contains("cookie: note=\u{e9}\r\n");
            let path = head.split(' ').nth(1).expect("a target").to_owned();
            reply.extend_from_slice(
                format!("HTTP/1.1 200 OK\r\nX-Seen: {path} {seen}\r\n").as_bytes(),
            );
        }
        reply.extend_from_slice(b"Content-Length: 0\r\nConnection: close\r\n\r\n");
        stream.write_all(&reply).expect("answer");
    }
}

#[test]
fn a_reply_header_outside_ascii_reaches_the_program() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || serve(&listener));
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Show(reply AS Web.ClientReply OR Error, name AS STRING) AS VOID
    IF reply IS Error THEN
        PRINT "request: " + reply.Message
        RETURN
    END IF
    LET value AS STRING OR Error = reply.Header(name)
    IF value IS Error THEN
        PRINT name + ": " + value.Message
    ELSE
        PRINT value
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()
    PRINT client.UseCookies(NEW Web.CookieJar()) IS Error
    LET first AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{port}/start", 100)
    Show(first, "X-Utf")
    Show(first, "X-Latin")
    Show(client.Get("http://127.0.0.1:{port}/move", 100), "X-Seen")
END FUNCTION
"#
    );
    let label = "web-reply-headers";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "FALSE\na\u{e7}\u{e3}o\ncaf\u{e9}\n/caf%c3%a9 true\n",
    );
}
