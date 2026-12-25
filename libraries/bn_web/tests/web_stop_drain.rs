// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Server.Stop` lets a running handler answer and waits for nobody else
//! (`bnweb.md`, "Server lifecycle"), in the three execution modes.

#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "integration test runs real BN programs against loopback servers"
)]

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use bn_provider_test::{Provider, ScratchDir, assert_outputs};

const WEB: Provider = Provider::new("bn_web").with_companions(&["bn_crypto", "bn_dispatch"]);

/// Bounds a client of a server that never ends its connection.
const PATIENCE: Duration = Duration::from_secs(20);
/// Below the time the server gives a header (5 s) and a body (30 s), so a
/// `Stop` that waited for one of them would fail.
const STOP_MS: u32 = 4_000;

/// `bni`, static `bnc` and dynamic `bnc`: one run each.
const MODES: usize = 3;

/// The import and the setup of a server without a queue, and of one with it.
const SERIAL: [&str; 2] = ["", ""];
const QUEUED: [&str; 2] = [
    "IMPORT BNDispatch AS Dispatch\n",
    r"    LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(2)
    IF queue IS Error THEN
        RETURN
    END IF
    IF server.UseQueue(queue) IS Error THEN
        RETURN
    END IF
",
];

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    listener.local_addr().expect("local address").port()
}

/// When the handler of `/slow` ends.
#[derive(Clone, Copy)]
enum Handler {
    /// Once `Stop` has begun.
    DuringStop,
    /// Once `Stop` has returned.
    AfterStop,
}

/// The connections open when the program calls `Stop`.
struct Clients {
    idle: TcpStream,
    others: Vec<TcpStream>,
    /// The handler's question, while it waits for the answer.
    held: Option<TcpStream>,
}

fn connect(port: u16, request: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(PATIENCE))
        .expect("bound the wait");
    stream.write_all(request.as_bytes()).expect("send");
    stream
}

/// Reads from `stream` until it has given `last`.
fn read_past(stream: &mut TcpStream, last: &str) {
    let mut taken = Vec::new();
    let mut byte = [0_u8; 1];
    while !taken.ends_with(last.as_bytes()) {
        stream.read_exact(&mut byte).expect("the server answers");
        taken.push(byte[0]);
    }
}

/// The status and the body `stream` gives until its end.
fn told(stream: &mut TcpStream) -> String {
    let mut reply = Vec::new();
    // A connection the server cuts may end in an error; what came counts.
    drop(stream.read_to_end(&mut reply));
    let reply = String::from_utf8_lossy(&reply);
    let status = reply.split(' ').nth(1).unwrap_or("nothing");
    let body = reply.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    format!("{status} {body}").trim_end().to_owned()
}

/// Opens every client; returns once the server serves each as far as it can.
fn open(port: u16, asked: &Receiver<TcpStream>) -> Clients {
    let idle = connect(port, "");
    let half_a_head = connect(port, "GET /quick HTTP/1.1\r\nHost: loc");
    let mut kept = connect(port, "GET /quick HTTP/1.1\r\nHost: localhost\r\n\r\n");
    read_past(&mut kept, "quick");
    let mut no_body = connect(
        port,
        "POST /quick HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\nExpect: 100-continue\r\n\r\n",
    );
    // Sent when the server begins to read the body.
    read_past(&mut no_body, "100 Continue\r\n\r\n");
    let slow = connect(port, "GET /slow HTTP/1.1\r\nHost: localhost\r\n\r\n");
    let held = asked.recv().expect("the handler runs");
    Clients {
        idle,
        others: vec![half_a_head, kept, no_body, slow],
        held: Some(held),
    }
}

fn answer(mut stream: &TcpStream, body: &str) {
    let reply = format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(reply.as_bytes()).expect("answer");
}

/// Opens the clients, tells the program and ends the handler when `handler`
/// says; the clients go to who tells what they received.
fn attend(
    program: &TcpStream,
    port: u16,
    handler: Handler,
    asked: &Receiver<TcpStream>,
    opened: &Sender<Clients>,
) {
    let mut clients = open(port, asked);
    answer(program, "open");
    if let Handler::DuringStop = handler {
        // `Stop` cuts it as it begins.
        assert_eq!(told(&mut clients.idle), "nothing", "it asked for nothing");
        answer(&clients.held.take().expect("held"), "held");
    }
    opened.send(clients).expect("the test goes on");
}

/// Answers the program (`/open`, `/told`) and its handler (`/hold`).
fn serve(listener: &TcpListener, port: u16, handler: Handler) {
    let (asks, asked) = channel();
    let (opens, opened) = channel();
    let mut attendant = Some((asked, opens));
    for stream in listener.incoming() {
        let stream = stream.expect("accept");
        let mut head = [0_u8; 1024];
        let count = (&stream).read(&mut head).expect("read the request");
        let head = String::from_utf8_lossy(&head[..count]).into_owned();
        if head.starts_with("GET /hold") {
            asks.send(stream).expect("the clients are being opened");
        } else if head.starts_with("GET /open") {
            let (asked, opens) = attendant.take().expect("one run");
            std::thread::spawn(move || attend(&stream, port, handler, &asked, &opens));
        } else {
            let mut clients: Clients = opened.recv().expect("the clients");
            let all: Vec<String> = clients.others.iter_mut().map(told).collect();
            answer(&stream, &all.join(", "));
            if let Some(held) = &clients.held {
                answer(held, "held");
            }
            return;
        }
    }
}

/// Stops a server with every client open and checks what `Stop` gave and what
/// each client was told: half a head, a connection kept after its answer, a
/// body that does not come, and the slow handler.
fn assert_stop(label: &str, queue: [&str; 2], handler: Handler, stop_ms: u32, expected: &str) {
    let port = free_port();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback port");
    let asker = listener.local_addr().expect("local address").port();
    std::thread::spawn(move || {
        for _ in 0..MODES {
            serve(&listener, port, handler);
        }
    });
    let [import, setup] = queue;
    let program = format!(
        r#"{import}IMPORT BNWeb AS Web
IMPORT HOST.Net AS Net

FUNCTION Ask(path AS STRING) AS STRING
    LET client AS Web.Client = NEW Web.Client()
    LET reply AS Web.ClientReply OR Error = client.Get("http://127.0.0.1:{asker}" + path, 1000)
    IF reply IS Error THEN
        RETURN reply.Message
    END IF
    LET body AS STRING OR Error = reply.BodyText(1000)
    IF body IS Error THEN
        RETURN body.Message
    END IF
    RETURN body
END FUNCTION

FUNCTION Slow(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error OR resp.Write(Ask("/hold")) IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Quick(req AS Web.Request, resp AS Web.Response) AS VOID
    IF resp.SetStatus(200) IS Error OR resp.Write("quick") IS Error THEN
        RETURN
    END IF
END FUNCTION

FUNCTION Start() AS VOID
    LET server AS Web.Server = NEW Web.Server()
{setup}    PRINT server.Route("GET", "/slow", Slow) IS Error, server.Route("GET", "/quick", Quick) IS Error
    PRINT server.Route("POST", "/quick", Quick) IS Error
    LET address AS Net.Address OR Error = Net.Address.Parse("127.0.0.1")
    IF address IS Error THEN
        RETURN
    END IF
    LET place AS Net.Endpoint OR Error = Net.Endpoint.Create(address, {port})
    IF place IS Error THEN
        RETURN
    END IF
    PRINT server.Start(place) IS Error, Ask("/open")
    LET stopped AS VOID OR Error = server.Stop({stop_ms})
    IF stopped IS Error THEN
        PRINT "timeout", stopped.Code = Web.TIMEOUT
    ELSE
        PRINT "stopped"
    END IF
    PRINT Ask("/told")
END FUNCTION
"#
    );
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    fs::write(&source, program).expect("write main.bn");
    assert_outputs(
        label,
        WEB.run_three_modes_in(&dir, label, &source),
        &format!("FALSE FALSE\nFALSE\nFALSE open\n{expected}\n"),
    );
}

#[test]
fn a_running_handler_answers_before_stop_returns() {
    assert_stop(
        "web-stop-answer",
        SERIAL,
        Handler::DuringStop,
        STOP_MS,
        "stopped\nnothing, nothing, 503 server is stopping, 200 held",
    );
}

#[test]
fn a_queued_handler_answers_before_stop_returns() {
    assert_stop(
        "web-stop-queue",
        QUEUED,
        Handler::DuringStop,
        STOP_MS,
        "stopped\nnothing, nothing, 503 server is stopping, 200 held",
    );
}

#[test]
fn a_handler_past_the_timeout_is_cut_and_stop_says_so() {
    assert_stop(
        "web-stop-timeout",
        SERIAL,
        Handler::AfterStop,
        300,
        "timeout TRUE\nnothing, nothing, 503 server is stopping, nothing",
    );
}
