// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The body and rate limits of a server hold before the work they bound
//! (`bnweb.md`, "What the server refuses before it reads a body"), in the three
//! execution modes.

#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "integration test runs real BN programs against loopback servers"
)]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

const MAX_BODY: usize = 1_024;
/// How long the server waits for a body, and so what a refusal must not take.
const BODY_READ_MS: u64 = 60_000;
const ANSWER_LIMIT: Duration = Duration::from_secs(20);
/// Requests in a row that pass any burst here, whatever is refilled meanwhile.
const PAST_BURST: usize = 60;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    listener.local_addr().expect("local address").port()
}

/// The head of the answer to `request`, or why there was none in time.
fn ask(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(ANSWER_LIMIT))
        .expect("bound the wait");
    stream.write_all(request.as_bytes()).expect("send");
    let mut reply = [0_u8; 1024];
    match stream.read(&mut reply) {
        Ok(count) => String::from_utf8_lossy(&reply[..count]).into_owned(),
        Err(error) => format!("HTTP/1.1 {:?}", error.kind()),
    }
}

fn status(reply: &str) -> &str {
    reply.split_whitespace().nth(1).unwrap_or("none")
}

fn get(port: u16, path: &str) -> String {
    ask(
        port,
        &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
    )
}

/// Asks this server at `port`: bodies never sent whole.
fn unfinished_bodies(port: u16) -> String {
    let head = "POST / HTTP/1.1\r\nHost: localhost\r\n";
    let announced = ask(
        port,
        &format!("{head}Content-Length: {}\r\n\r\n", MAX_BODY + 1),
    );
    let body = "x".repeat(MAX_BODY + 1);
    let unknown = ask(
        port,
        &format!(
            "{head}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n",
            body.len()
        ),
    );
    let whole = "x".repeat(MAX_BODY);
    let bound = ask(
        port,
        &format!("{head}Content-Length: {MAX_BODY}\r\n\r\n{whole}"),
    );
    [&announced, &unknown, &bound]
        .map(|reply| status(reply))
        .join(" ")
}

/// Asks this server at `port` past its burst: a route, a static file, paths it
/// never saw, and a body that does not come.
fn past_the_burst(port: u16) -> String {
    let kinds: [&dyn Fn(usize) -> String; 4] = [
        &|_| get(port, "/"),
        &|_| get(port, "/files/a.txt"),
        &|at| get(port, &format!("/new/{at}")),
        &|_| {
            let body = "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 9\r\n\r\n";
            ask(port, body)
        },
    ];
    let mut told = Vec::new();
    for kind in kinds {
        let refused = (0..PAST_BURST)
            .map(kind)
            // A kind the limit does not reach before the body waits for it.
            .take_while(|reply| !reply.contains("WouldBlock") && !reply.contains("TimedOut"))
            .find(|reply| status(reply) == "429");
        told.push(refused.map_or("served", |reply| {
            if reply.to_ascii_lowercase().contains("retry-after: 1\r\n") {
                "429"
            } else {
                "429 without Retry-After"
            }
        }));
    }
    told.join(" ")
}

/// Runs a server with `burst`, asked by `attack` from outside the program.
fn assert_answers(label: &str, burst: usize, attack: fn(u16) -> String, expected: &str) {
    let port = free_port();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let asker = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accept");
            let mut head = [0_u8; 1024];
            let _ = stream.read(&mut head).expect("read the request");
            let told = attack(port);
            let reply = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{told}",
                told.len()
            );
            stream.write_all(reply.as_bytes()).expect("answer");
        }
    });
    let dir = ScratchDir::new(label);
    fs::create_dir(dir.join("files")).expect("create files");
    fs::write(dir.join("files/a.txt"), "static").expect("write a.txt");
    let files = dir.join("files").display().to_string().replace('\\', "/");
    let program = format!(
        r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Take(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error OR resp.Write(req.Method()) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
    PRINT server.Route("POST", "/", Take) IS Error, server.Route("GET", "/", Take) IS Error
    PRINT server.Static("/files", "{files}") IS Error
    LET options AS Web.ServerOptions = NEW Web.ServerOptions(64, 64, 64, 8, 65536, 100, 8192, {MAX_BODY}, 5000, 5000, {BODY_READ_MS}, 60000, 120000, 5000, {burst}, 1, 1000, FALSE)
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {port})
    IF place IS Error THEN
        RETURN
    END IF
    PRINT server.StartWithOptions(place, options) IS Error
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{asker}/", 100)
    IF reply IS Error THEN
        PRINT reply.Message
    ELSE
        LET body AS STRING OR Error = reply.BodyText(100)
        IF NOT (body IS Error) THEN
            PRINT body
        END IF
    END IF
    PRINT server.Stop(5000) IS Error
END FUNCTION
"#
    );
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        &format!("FALSE FALSE\nFALSE\nFALSE\n{expected}\nFALSE\n"),
    );
}

#[test]
fn a_body_past_its_limit_is_refused_before_it_is_read() {
    assert_answers("web-limits-body", 1_000, unfinished_bodies, "413 413 200");
}

#[test]
fn past_the_burst_every_request_of_the_client_is_refused() {
    assert_answers("web-limits-rate", 5, past_the_burst, "429 429 429 429");
}
