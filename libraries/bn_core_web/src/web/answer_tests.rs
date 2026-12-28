// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Answers larger than the sockets hold, to clients that do not read them
//! (`bnweb.md`, "Server lifecycle").

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use super::{ServerOptions, ServerState};

const REQUEST: &[u8] = b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n";

/// A time that ends within a test, and one that does not.
const SHORT_MS: u64 = 300;
const LONG_MS: u64 = 20_000;

/// A running server that answers `size` bytes and tells of each answer it makes.
struct Large {
    state: Arc<Mutex<ServerState>>,
    port: u16,
    made: mpsc::Receiver<()>,
}

impl Large {
    fn start(size: usize, options: ServerOptions) -> Self {
        let address = bn_core_net::Address::parse("127.0.0.1").unwrap();
        let endpoint = bn_core_net::Endpoint::new(address, 0);
        let listener =
            bn_core_net::TcpListener::bind_with_backlog(endpoint, options.backlog).unwrap();
        let port = listener.local_endpoint().unwrap().port();
        let state = Arc::new(Mutex::new(ServerState::new()));
        {
            let mut server = state.lock().unwrap();
            server.add_route("GET".into(), "/".into()).unwrap();
            server.start_with_options(options).unwrap();
        }
        let (makes, made) = mpsc::channel();
        let body = "x".repeat(size);
        let handler: crate::http::Handler = Arc::new(move |_, response| {
            makes.send(()).unwrap();
            response.set_status(200)?;
            response.write(&body)
        });
        super::spawn_listener_thread(&state, listener, handler, None).unwrap();
        Self { state, port, made }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let patience = Some(Duration::from_millis(LONG_MS));
        stream.set_read_timeout(patience).unwrap();
        stream
    }

    /// The answers made until none comes for a while.
    fn answers_made(&self) -> usize {
        let quiet = Duration::from_millis(SHORT_MS * 2);
        std::iter::from_fn(|| self.made.recv_timeout(quiet).ok()).count()
    }

    fn stop(self) {
        super::drain_server(&self.state, 5000, false).unwrap();
    }
}

/// The bytes of the body the server sends on `stream`, up to `size`.
fn body_bytes(stream: &mut TcpStream, size: usize) -> usize {
    let mut reply = Vec::new();
    let mut part = vec![0_u8; 64 * 1024];
    let mut body_starts = None;
    loop {
        if body_starts.is_none() {
            let head = reply.windows(4).position(|end| end == b"\r\n\r\n");
            body_starts = head.map(|head| head + 4);
        }
        let received = body_starts.map_or(0, |start| reply.len() - start);
        if received >= size {
            return received;
        }
        match stream.read(&mut part) {
            Ok(count) if count > 0 => reply.extend_from_slice(&part[..count]),
            _ => return received,
        }
    }
}

/// Asks for a large answer, sends `early` and reads nothing for longer than the
/// short time, then reads: the whole answer has to come.
fn a_late_reader_gets_the_whole_answer(options: ServerOptions, early: &[u8]) {
    let size = crate::web_limits().max_body_bytes;
    let server = Large::start(size, options);
    let mut client = server.connect();
    client.write_all(REQUEST).unwrap();
    server.made.recv().unwrap();
    client.write_all(early).unwrap();
    assert_eq!(server.answers_made(), 0, "one request, one answer");
    assert_eq!(body_bytes(&mut client, size), size);
    drop(client);
    server.stop();
}

#[test]
fn an_answer_being_sent_is_no_idle_connection() {
    let options = ServerOptions {
        idle_keep_alive_ms: SHORT_MS,
        ..ServerOptions::default()
    };
    a_late_reader_gets_the_whole_answer(options, b"");
}

#[test]
fn the_start_of_a_next_request_does_not_cut_the_answer_being_sent() {
    let options = ServerOptions {
        header_read_ms: SHORT_MS,
        idle_keep_alive_ms: LONG_MS,
        ..ServerOptions::default()
    };
    a_late_reader_gets_the_whole_answer(options, b"G");
}

/// One HTTP/2 frame (RFC 9113, section 4.1).
fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap().to_be_bytes();
    let mut frame = length[1..].to_vec();
    frame.extend_from_slice(&[kind, flags]);
    frame.extend_from_slice(&stream.to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const SETTINGS: u8 = 4;
const WINDOW_UPDATE: u8 = 8;
/// `END_STREAM` and `END_HEADERS`.
const WHOLE_REQUEST: u8 = 0x5;
/// `SETTINGS_INITIAL_WINDOW_SIZE`: the bytes a stream may send at first.
const INITIAL_WINDOW: u16 = 4;

fn stream_window(bytes: u32) -> Vec<u8> {
    let setting = [&INITIAL_WINDOW.to_be_bytes()[..], &bytes.to_be_bytes()[..]].concat();
    frame(SETTINGS, 0, 0, &setting)
}

const SIZE: usize = 256 * 1024;

/// A server that holds four answers of `SIZE` for its clients.
fn small_limit() -> Large {
    let server = Large::start(SIZE, ServerOptions::default());
    server.state.lock().unwrap().answers_limit = 4 * SIZE;
    server
}

/// An HTTP/2 connection that asks `requests` times and takes no body yet.
fn ask_over_http2(server: &Large, requests: u32) -> TcpStream {
    let mut client = server.connect();
    let mut asked = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
    asked.extend(stream_window(0));
    // `:method GET`, `:scheme http`, `:path /`, then `:authority localhost`.
    let head = [&[0x82, 0x86, 0x84, 0x41, 9][..], b"localhost"].concat();
    for request in 0..requests {
        asked.extend(frame(HEADERS, WHOLE_REQUEST, request * 2 + 1, &head));
    }
    // At once: the server may close the connection after some of them.
    client.write_all(&asked).unwrap();
    client
}

#[test]
fn an_http2_client_that_takes_no_answer_is_closed_at_the_limit() {
    let server = small_limit();
    let mut greedy = ask_over_http2(&server, 20);
    // Ends with the connection, by its end or an error.
    let ended = std::io::copy(&mut greedy, &mut std::io::sink());
    let timed_out = |error: &std::io::Error| {
        use std::io::ErrorKind::{TimedOut, WouldBlock};
        matches!(error.kind(), TimedOut | WouldBlock)
    };
    assert!(
        !ended.as_ref().is_err_and(timed_out),
        "still open: {ended:?}"
    );
    // The others are served.
    let mut client = server.connect();
    client.write_all(REQUEST).unwrap();
    assert_eq!(body_bytes(&mut client, SIZE), SIZE);
    server.stop();
}

#[test]
fn an_http2_client_under_the_limit_gets_every_answer() {
    const REQUESTS: u32 = 4;
    let server = small_limit();
    let mut client = ask_over_http2(&server, REQUESTS);
    for _ in 0..REQUESTS {
        server.made.recv().unwrap();
    }
    client.write_all(&stream_window(1 << 20)).unwrap();
    let more = (1_u32 << 30).to_be_bytes();
    client
        .write_all(&frame(WINDOW_UPDATE, 0, 0, &more))
        .unwrap();
    let mut bodies = 0;
    let mut head = [0_u8; 9];
    while bodies < SIZE * REQUESTS as usize {
        client.read_exact(&mut head).unwrap();
        let length = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
        client.read_exact(&mut vec![0; length]).unwrap();
        if head[3] == DATA {
            bodies += length;
        }
    }
    drop(client);
    server.stop();
}

#[test]
fn downloads_past_the_limit_are_all_served_whole() {
    const CLIENTS: usize = 12;
    let size = 4 * 1024 * 1024;
    let server = Large::start(size, ServerOptions::default());
    server.state.lock().unwrap().answers_limit = size;
    let mut clients: Vec<_> = (0..CLIENTS).map(|_| server.connect()).collect();
    for client in &mut clients {
        client.write_all(REQUEST).unwrap();
    }
    // Every answer is made before the first client reads.
    for _ in 0..CLIENTS {
        server.made.recv().unwrap();
    }
    for client in &mut clients {
        assert_eq!(body_bytes(client, size), size);
    }
    server.stop();
}
