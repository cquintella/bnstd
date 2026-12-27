// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The connections of a server over real sockets, with and without TLS: a full
//! server, and the times a connection may wait (`bnweb.md`, "Server lifecycle").

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};

use super::{ServerOptions, ServerState};

const REQUEST: &[u8] = b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n";
const ANSWER: &[u8] = b"served";

const ROOT: &str = include_str!("../../tests/tls/root.pem");
const CHAIN: &str = include_str!("../../tests/tls/ec-chain.pem");
const KEY: &str = include_str!("../../tests/tls/ec-pkcs8.pem");

/// A running server with two places, whose handler says that it began and waits
/// for a word to answer.
struct Slow {
    state: Arc<Mutex<ServerState>>,
    port: u16,
    began: mpsc::Receiver<()>,
    answer: mpsc::Sender<()>,
}

impl Slow {
    fn start(tls: Option<Arc<rustls::ServerConfig>>) -> Self {
        let options = ServerOptions {
            active_connections: 2,
            ..ServerOptions::default()
        };
        Self::start_with(options, tls)
    }

    fn start_with(options: ServerOptions, tls: Option<Arc<rustls::ServerConfig>>) -> Self {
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
        let (begins, began) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        let answers = Mutex::new(answers);
        let handler: crate::http::Handler = Arc::new(move |_, response| {
            begins.send(()).unwrap();
            answers.lock().unwrap().recv().unwrap();
            response.set_status(200)?;
            response.write(std::str::from_utf8(ANSWER).unwrap())
        });
        super::spawn_listener_thread(&state, listener, handler, tls).unwrap();
        Self {
            state,
            port,
            began,
            answer,
        }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let patience = Some(Duration::from_secs(20));
        stream.set_read_timeout(patience).unwrap();
        stream
    }

    fn stop(self) {
        super::drain_server(&self.state, 5000, false).unwrap();
    }
}

fn is_answered(stream: &mut impl Read) -> bool {
    let mut reply = Vec::new();
    let mut part = [0_u8; 512];
    while !reply.ends_with(ANSWER) {
        match stream.read(&mut part) {
            Ok(count) if count > 0 => reply.extend_from_slice(&part[..count]),
            _ => return false,
        }
    }
    true
}

/// Whether the server ended `stream`, which it answers nothing.
fn is_ended(stream: &mut TcpStream) -> bool {
    match stream.read(&mut [0_u8; 1]) {
        Ok(count) => count == 0,
        Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
    }
}

#[test]
fn a_request_being_answered_keeps_its_connection_on_a_full_server() {
    let server = Slow::start(None);
    let mut answered = server.connect();
    answered.write_all(REQUEST).unwrap();
    server.began.recv().unwrap();
    let mut silent = server.connect();
    // Takes the place of the silent one, though the other is older.
    let mut next = server.connect();
    assert!(is_ended(&mut silent));
    server.answer.send(()).unwrap();
    assert!(is_answered(&mut answered));
    next.write_all(REQUEST).unwrap();
    server.began.recv().unwrap();
    server.answer.send(()).unwrap();
    assert!(is_answered(&mut next));
    server.stop();
}

#[test]
fn a_full_server_that_owes_every_answer_refuses_the_next_connection() {
    let server = Slow::start(None);
    let mut owed = [server.connect(), server.connect()];
    for stream in &mut owed {
        stream.write_all(REQUEST).unwrap();
    }
    // One handler runs at a time; the other request waits for its turn.
    server.began.recv().unwrap();
    while server.state.lock().unwrap().pending_requests() < owed.len() {
        std::thread::yield_now();
    }
    assert!(is_ended(&mut server.connect()));
    for _ in 0..owed.len() {
        server.answer.send(()).unwrap();
    }
    assert!(owed.iter_mut().all(is_answered));
    server.stop();
}

#[test]
fn a_full_server_over_tls_closes_the_session_that_waits_longest() {
    crate::tls::install_ring_provider().unwrap();
    let config = crate::tls::server_config_from_pem(CHAIN, KEY).unwrap();
    let server = Slow::start(Some(Arc::new(config)));
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(ROOT.as_bytes()).unwrap())
        .unwrap();
    let client = Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    let session = || {
        let name = ServerName::try_from("localhost").unwrap();
        let session = rustls::ClientConnection::new(Arc::clone(&client), name).unwrap();
        rustls::StreamOwned::new(session, server.connect())
    };
    let ask = |stream: &mut rustls::StreamOwned<rustls::ClientConnection, TcpStream>| {
        stream.write_all(REQUEST).unwrap();
        server.began.recv().unwrap();
        server.answer.send(()).unwrap();
        is_answered(stream)
    };
    let mut sessions = [session(), session()];
    assert!(sessions.iter_mut().all(ask));
    let [mut first, mut second] = sessions;
    assert!(ask(&mut first), "the first is heard after the second");
    let mut third = session();
    assert!(ask(&mut third));
    assert!(!is_answered(&mut second), "the second waited longest");
    assert!(ask(&mut first));
    server.stop();
}

/// A time that ends within a test, and one that does not.
const SHORT_MS: u64 = 300;
const LONG_MS: u64 = 20_000;

/// A server with these times and a client of it that got one answer.
fn after_an_answer(header_read_ms: u64, idle_keep_alive_ms: u64) -> (Slow, TcpStream) {
    let options = ServerOptions {
        header_read_ms,
        idle_keep_alive_ms,
        ..ServerOptions::default()
    };
    let server = Slow::start_with(options, None);
    let mut client = server.connect();
    client.write_all(REQUEST).unwrap();
    server.answer.send(()).unwrap();
    assert!(is_answered(&mut client));
    (server, client)
}

/// Whether the server ends `stream` well before the long time.
fn ends_soon(stream: &mut TcpStream) -> bool {
    let wait = Some(Duration::from_millis(LONG_MS / 2));
    stream.set_read_timeout(wait).unwrap();
    is_ended(stream)
}

#[test]
fn a_connection_idle_past_idle_keep_alive_ms_is_closed() {
    let (server, mut client) = after_an_answer(LONG_MS, SHORT_MS);
    assert!(ends_soon(&mut client));
    assert_eq!(server.state.lock().unwrap().stats().timed_out, 0);
    server.stop();
}

#[test]
fn a_connection_may_be_idle_for_longer_than_a_request_may_take_to_arrive() {
    let (server, mut client) = after_an_answer(SHORT_MS, LONG_MS);
    let wait = Some(Duration::from_millis(SHORT_MS * 3));
    client.set_read_timeout(wait).unwrap();
    assert!(!is_ended(&mut client), "still open");
    client
        .set_read_timeout(Some(Duration::from_millis(LONG_MS)))
        .unwrap();
    client.write_all(REQUEST).unwrap();
    server.answer.send(()).unwrap();
    assert!(is_answered(&mut client));
    server.stop();
}

#[test]
fn a_later_request_that_does_not_arrive_whole_is_closed() {
    let (server, mut client) = after_an_answer(SHORT_MS, LONG_MS);
    client.write_all(&REQUEST[..REQUEST.len() / 2]).unwrap();
    assert!(ends_soon(&mut client));
    server.stop();
}

#[test]
fn a_request_is_active_until_its_answer_is_made() {
    const HANDLER: Duration = Duration::from_millis(30);
    let server = Slow::start(None);
    let mut client = server.connect();
    client.write_all(REQUEST).unwrap();
    server.began.recv().unwrap();
    let running = server.state.lock().unwrap().stats();
    assert_eq!((running.accepted, running.active), (1, 1));
    assert_eq!(running.completed, 0, "its handler still runs");
    // The handler takes this long: no other request comes.
    assert!(server.began.recv_timeout(HANDLER).is_err());
    server.answer.send(()).unwrap();
    assert!(is_answered(&mut client));
    let done = server.state.lock().unwrap().stats();
    assert_eq!((done.active, done.completed), (0, 1));
    let handler_ms = u64::try_from(HANDLER.as_millis()).unwrap();
    assert!(done.duration_max_ms >= handler_ms, "{done:?}");
    assert_eq!(done.duration_total_ms, done.duration_max_ms);
    server.stop();
}
