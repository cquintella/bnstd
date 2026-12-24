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
