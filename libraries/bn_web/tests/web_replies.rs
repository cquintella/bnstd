// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Replies whose headers tell more than their body holds, as a client of
//! `BNWeb` reads them in the three execution modes (RFC 9110, sections 8.6 and
//! 9.3.2).

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against a loopback server"
)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// Answers each request with the status its path names and a `Content-Length`
/// of 1000, and never sends a body.
fn serve(listener: &TcpListener) {
    for stream in listener.incoming() {
        let mut stream = stream.expect("accept");
        let mut lines = BufReader::new(&stream).lines();
        let request = lines.next().expect("a request").expect("read the request");
        assert!(
            lines.any(|line| line.expect("read a header").is_empty()),
            "a whole head"
        );
        let status = request
            .split(['/', ' '])
            .nth(2)
            .expect("the path of the request")
            .to_owned();
        let reply =
            format!("HTTP/1.1 {status} Told\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n");
        stream.write_all(reply.as_bytes()).expect("answer");
    }
}

/// The maximum bounds the body the program receives; a reply to `HEAD` and a
/// `304` have none, so their `Content-Length` only tells a size.
#[test]
fn a_reply_without_a_body_is_not_above_the_maximum() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || serve(&listener));
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Show(what AS STRING, reply AS Web.ClientReply OR Error) AS VOID
    IF reply IS Error THEN
        PRINT what, reply.Code = Web.BODY_TOO_LARGE
        RETURN
    END IF
    LET size AS STRING OR Error = reply.Header("Content-Length")
    LET body AS STRING OR Error = reply.BodyText(100)
    IF size IS Error OR body IS Error THEN
        PRINT what, "no size or no body"
        RETURN
    END IF
    PRINT what, reply.Status(), size, LEN(body)
END FUNCTION

FUNCTION Start() AS VOID
    LET client AS Web.Client = NEW Web.Client()
    Show("head", client.Head("http://127.0.0.1:{port}/200", 100))
    Show("not modified", client.Get("http://127.0.0.1:{port}/304", 100))
    Show("a body", client.Get("http://127.0.0.1:{port}/200", 100))
END FUNCTION
"#
    );
    let label = "web-replies-bodyless";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        "head 200 1000 0\nnot modified 304 1000 0\na body TRUE\n",
    );
}
