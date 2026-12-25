// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What a client asks for after a redirect (`bnweb.md`, "Redirects a client
//! follows"), in the three execution modes.

#![allow(
    clippy::expect_used,
    reason = "integration test runs real BN programs against a loopback server"
)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// Answers `/<status>/...` with that redirect to `location`, and any other path
/// with what the request asked: method, target, body and type of the body.
fn serve(listener: &TcpListener, location: &str) {
    for stream in listener.incoming() {
        let mut stream = stream.expect("accept");
        let mut reader = BufReader::new(&stream);
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("read a line");
            if line.trim_end().is_empty() {
                break;
            }
            head.push(line.trim_end().to_owned());
        }
        let header = |name: &str| {
            let found = head
                .iter()
                .filter_map(|line| line.split_once(':'))
                .find(|(key, _)| key.eq_ignore_ascii_case(name));
            found.map_or("-", |(_, value)| value.trim()).to_owned()
        };
        let mut body = vec![0; header("content-length").parse().unwrap_or(0)];
        reader.read_exact(&mut body).expect("read the body");
        let mut line = head[0].split(' ');
        let (method, target) = (line.next().expect("method"), line.next().expect("target"));
        let redirect: Option<u16> = target.split('/').nth(1).and_then(|part| part.parse().ok());
        let reply = if let Some(status) = redirect {
            format!(
                "HTTP/1.1 {status} Moved\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
        } else {
            let seen = format!(
                "{method} {target} [{}] {}",
                String::from_utf8_lossy(&body),
                header("content-type")
            );
            format!(
                "HTTP/1.1 200 OK\r\nX-Seen: {seen}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
        };
        stream.write_all(reply.as_bytes()).expect("answer");
    }
}

/// Runs `asks`, the end of `Start`, against a server that redirects to
/// `location`; `{port}` in both is the port of the server.
fn assert_seen(label: &str, location: &str, asks: &str, expected: &str) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let port = listener
        .local_addr()
        .expect("local address")
        .port()
        .to_string();
    let location = location.replace("{port}", &port);
    std::thread::spawn(move || serve(&listener, &location));
    let program = format!(
        r#"IMPORT BNWeb AS Web

FUNCTION Ask(method AS STRING, path AS STRING, body AS STRING) AS VOID
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.RequestMethod(method, "http://127.0.0.1:{port}" + path, body, "text/plain", NEW Web.Headers(), 100)
    IF reply IS Error THEN
        PRINT reply.Code = Web.REDIRECT_FAILED, reply.Message
        RETURN
    END IF
    LET seen AS STRING OR Error = reply.Header("X-Seen")
    IF seen IS Error THEN
        PRINT seen.Message
        RETURN
    END IF
    PRINT path, seen
END FUNCTION

FUNCTION Start() AS VOID
{asks}END FUNCTION
"#
    );
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        expected,
    );
}

const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];

#[test]
fn a_redirect_keeps_the_method_its_status_says() {
    use std::fmt::Write as _;
    let (mut asks, mut expected) = (String::new(), String::new());
    for status in [301, 302, 303, 307, 308] {
        for method in METHODS {
            let body = match method {
                "GET" | "HEAD" => "",
                _ => "data",
            };
            let is_get = match status {
                301 | 302 => method == "POST",
                303 => method != "HEAD",
                _ => false,
            };
            writeln!(asks, "    Ask(\"{method}\", \"/{status}/a\", \"{body}\")")
                .expect("write to a string");
            let seen = if is_get && method != "GET" {
                "GET /end [] -".to_owned()
            } else {
                format!("{method} /end [{body}] text/plain")
            };
            writeln!(expected, "/{status}/a {seen}").expect("write to a string");
        }
    }
    assert_seen("web-redirects-methods", "/end", &asks, &expected);
}

#[test]
fn a_location_is_read_as_a_url_reference() {
    for (label, location, expected) in [
        ("network", "//127.0.0.1:{port}/net", "GET /net"),
        ("fragment", "/end?a=1#part", "GET /end?a=1"),
        ("scheme", "HTTP://127.0.0.1:{port}/upper", "GET /upper"),
        ("dots", "../../x/./y/../z?q=../w", "GET /x/z?q=../w"),
    ] {
        assert_seen(
            &format!("web-redirects-{label}"),
            location,
            "    Ask(\"GET\", \"/302/a/b\", \"\")\n",
            &format!("/302/a/b {expected} [] text/plain\n"),
        );
    }
}
