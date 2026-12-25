// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A `BNWeb` server of a BN program, asked from outside it over a socket, in the
//! three execution modes.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// Bounds the wait for a server that says nothing.
const PATIENCE: Duration = Duration::from_secs(20);

/// The server of one test.
pub(crate) struct Served {
    /// The BN functions its routes name.
    pub(crate) functions: &'static str,
    /// The BN statements that prepare `server` before it starts.
    pub(crate) setup: &'static str,
    /// Requests of one client at once, with one more each second.
    pub(crate) burst: usize,
    pub(crate) trusted_proxy: bool,
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    listener.local_addr().expect("local address").port()
}

/// The whole reply to `request`, which asks for the connection to close.
pub(crate) fn ask(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(PATIENCE))
        .expect("bound the wait");
    stream.write_all(request.as_bytes()).expect("send");
    let mut reply = Vec::new();
    match stream.read_to_end(&mut reply) {
        Ok(_) => String::from_utf8_lossy(&reply).into_owned(),
        Err(error) => format!("HTTP/1.1 {:?}", error.kind()),
    }
}

/// The reply to `method` of `path` with `headers`, each one ended by CRLF.
pub(crate) fn request(port: u16, method: &str, path: &str, headers: &str) -> String {
    ask(
        port,
        &format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{headers}Connection: close\r\n\r\n"
        ),
    )
}

pub(crate) fn status(reply: &str) -> &str {
    reply.split_whitespace().nth(1).unwrap_or("none")
}

pub(crate) fn body(reply: &str) -> &str {
    reply
        .split_once("\r\n\r\n")
        .map_or("none", |(_, body)| body)
}

/// Answers every request of the program with what `asked` tells about the
/// server at `port`.
fn answer_with(asked: fn(u16) -> String, port: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let told_at = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accept");
            let mut head = [0_u8; 1024];
            let _ = stream.read(&mut head).expect("read the request");
            let told = asked(port);
            let reply = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{told}",
                told.len()
            );
            stream.write_all(reply.as_bytes()).expect("answer");
        }
    });
    told_at
}

impl Served {
    /// Runs the server and expects `asked` to tell `expected` about it.
    pub(crate) fn assert_tells(&self, label: &str, asked: fn(u16) -> String, expected: &str) {
        let port = free_port();
        let told_at = answer_with(asked, port);
        let Self {
            functions,
            setup,
            burst,
            trusted_proxy,
        } = self;
        let trusted_proxy = if *trusted_proxy { "TRUE" } else { "FALSE" };
        let program = format!(
            r#"IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

{functions}
FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
{setup}
    LET options AS Web.ServerOptions = NEW Web.ServerOptions(64, 64, 64, 8, 65536, 100, 8192, 1048576, 5000, 5000, 5000, 5000, 60000, 5000, {burst}, 1, 1000, {trusted_proxy})
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {port})
    IF place IS Error THEN
        RETURN
    END IF
    LET started AS VOID OR Error = server.StartWithOptions(place, options)
    IF started IS Error THEN
        PRINT started.Message
        RETURN
    END IF
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{told_at}/", 10000)
    IF reply IS Error THEN
        PRINT reply.Message
    ELSE
        LET told AS STRING OR Error = reply.BodyText(10000)
        IF NOT (told IS Error) THEN
            PRINT told
        END IF
    END IF
    PRINT server.Stop(5000) IS Error
END FUNCTION
"#
        );
        let dir = ScratchDir::new(label);
        let source = dir.join("main.bn");
        fs::write(&source, program).expect("write main.bn");
        assert_outputs(
            label,
            WEB.run_three_modes_in(&dir, label, &source),
            &format!("{expected}\nFALSE\n"),
        );
    }
}
