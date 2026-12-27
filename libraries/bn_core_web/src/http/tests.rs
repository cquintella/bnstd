use std::{
    collections::HashMap,
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::Duration,
};

use super::{Handler, serve_connection, serve_connection_with_handler};
use bn_core_net::TcpStream;

use crate::web::{RouteOutcome, ServerState};
use crate::web_error::WebFailure;
use http_body_util::Full;
use hyper::{Request, StatusCode, body::Bytes};
use hyper_util::rt::{TokioExecutor, TokioIo};

struct ScriptedResolver {
    answers: HashMap<String, Vec<bn_core_net::Address>>,
}

#[derive(Debug)]
struct NoCertificateResolver;

impl rustls::server::ResolvesServerCert for NoCertificateResolver {
    fn resolve(
        &self,
        _client_hello: rustls::server::ClientHello<'_>,
    ) -> Option<std::sync::Arc<rustls::sign::CertifiedKey>> {
        None
    }
}

impl super::AddressResolver for ScriptedResolver {
    fn resolve(
        &self,
        host: &str,
        _port: u16,
        maximum: usize,
        _timeout: std::time::Duration,
    ) -> Result<Vec<bn_core_net::Address>, WebFailure> {
        self.answers
            .get(host)
            .map(|addresses| addresses.iter().copied().take(maximum).collect())
            .ok_or_else(|| WebFailure::HttpFailed(format!("missing scripted answer for {host}")))
    }
}

#[test]
fn serves_local_http11_route_over_host_net_stream() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind test listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("listener address");
    let mut state = ServerState::new();
    state.add_route("GET".into(), "/health".into()).unwrap();
    state.start().unwrap();
    let state = Arc::new(Mutex::new(state));
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept test connection");
        serve_connection(
            TcpStream::from_std(stream).expect("tcp stream"),
            server_state,
        )
        .expect("serve connection");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect test server");
    client
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write request");
    let mut response = String::new();
    client.read_to_string(&mut response).expect("read response");
    server.join().expect("server thread");
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
}

#[test]
fn default_security_headers_are_transport_aware() {
    let mut cleartext = hyper::Response::new(Full::new(Bytes::new()));
    super::apply_default_security_headers(&mut cleartext, false);
    assert_eq!(
        cleartext.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert!(
        cleartext
            .headers()
            .get("strict-transport-security")
            .is_none()
    );

    let mut tls = hyper::Response::new(Full::new(Bytes::new()));
    tls.headers_mut().insert(
        "x-content-type-options",
        hyper::header::HeaderValue::from_static("unsafe"),
    );
    super::apply_default_security_headers(&mut tls, true);
    assert_eq!(
        tls.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert_eq!(
        tls.headers().get("strict-transport-security").unwrap(),
        "max-age=31536000"
    );
}

#[test]
fn projects_callback_response_over_local_http11() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind test listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("listener address");
    let mut state = ServerState::new();
    state.add_route("GET".into(), "/callback".into()).unwrap();
    state.start().unwrap();
    let state = Arc::new(Mutex::new(state));
    let callback: Handler = Arc::new(|_, response| {
        response.set_status(201)?;
        response.write("created")?;
        Ok(())
    });
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept test connection");
        serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            server_state,
            Some(callback),
        )
        .expect("serve callback connection");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect test server");
    client
        .write_all(b"GET /callback HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write request");
    let mut response = String::new();
    client.read_to_string(&mut response).expect("read response");
    server.join().expect("server thread");
    assert!(response.starts_with("HTTP/1.1 201 Created"), "{response}");
    assert!(response.ends_with("created"), "{response}");
}

#[test]
fn serves_cookie_and_session_headers_over_http11() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind test listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("listener address");
    let mut state = ServerState::new();
    state.add_route("GET".into(), "/session".into()).unwrap();
    state.start().unwrap();
    let state = Arc::new(Mutex::new(state));
    let callback: Handler = Arc::new(|_, response| {
        let options = crate::web_state::CookieOptions {
            secure: false,
            http_only: true,
            same_site: crate::web_state::SameSite::Lax,
        };
        response.set_cookie(
            "pref",
            "dark",
            None,
            "/",
            Some(Duration::from_hours(1)),
            options,
        )?;
        response.write("session-ok")?;
        Ok(())
    });
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept test connection");
        serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            server_state,
            Some(callback),
        )
        .expect("serve callback connection");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect test server");
    client
        .write_all(b"GET /session HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write request");
    let mut response = String::new();
    client.read_to_string(&mut response).expect("read response");
    server.join().expect("server thread");
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(
        response.contains("set-cookie: pref=dark; Path=/; Max-Age=3600; HttpOnly; SameSite=Lax"),
        "{response}"
    );
    assert!(response.ends_with("session-ok"), "{response}");
}

#[test]
fn a_handler_without_a_queue_runs_off_the_transport_thread() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind concurrent-handler listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("concurrent-handler address");
    let mut state = ServerState::new();
    state.add_route("GET".into(), "/concurrent".into()).unwrap();
    state
        .start_with_options(crate::web::ServerOptions {
            worker_count: 1,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    let state = Arc::new(Mutex::new(state));
    let handler: Handler = Arc::new(|_, response| {
        assert!(
            std::thread::current()
                .name()
                .is_some_and(|name| name.contains("tokio"))
        );
        response.write("concurrent")
    });
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept concurrent-handler peer");
        serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            server_state,
            Some(handler),
        )
        .expect("serve concurrent handler");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect concurrent handler");
    client
        .write_all(b"GET /concurrent HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write concurrent-handler request");
    let mut response = String::new();
    client
        .read_to_string(&mut response)
        .expect("read concurrent-handler response");
    server.join().expect("concurrent-handler server thread");
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(response.ends_with("concurrent"), "{response}");
}

#[test]
fn a_request_waits_for_the_serial_turn_until_its_deadline() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind concurrent-overload listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("concurrent-overload address");
    let mut state = ServerState::new();
    state.add_route("GET".into(), "/busy".into()).unwrap();
    state
        .start_with_options(crate::web::ServerOptions {
            worker_count: 1,
            connection_total_ms: 200,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    let state = Arc::new(Mutex::new(state));
    let gate = state.lock().expect("server lock").serial_gate();
    let slot = gate.try_acquire().expect("occupy the serial turn");
    let called = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handler_called = Arc::clone(&called);
    let handler: Handler = Arc::new(move |_, _| {
        handler_called.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    });
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept concurrent-overload peer");
        serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            server_state,
            Some(handler),
        )
        .expect("serve concurrent overload");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect concurrent overload");
    client
        .write_all(b"GET /busy HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write concurrent-overload request");
    let mut response = String::new();
    client
        .read_to_string(&mut response)
        .expect("read concurrent-overload response");
    server.join().expect("concurrent-overload server thread");
    drop(slot);
    assert!(
        response.starts_with("HTTP/1.1 408 Request Timeout"),
        "{response}"
    );
    assert!(!called.load(std::sync::atomic::Ordering::SeqCst));
    let mut state = state.lock().expect("server lock");
    state.begin_stop(1000).expect("stop the server");
}

#[test]
fn a_failing_handler_maps_to_internal_error() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind concurrent-failure listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("concurrent-failure address");
    let mut state = ServerState::new();
    state.add_route("GET".into(), "/failure".into()).unwrap();
    state
        .start_with_options(crate::web::ServerOptions {
            worker_count: 1,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    let state = Arc::new(Mutex::new(state));
    let handler: Handler = Arc::new(|_, _| Err(WebFailure::RequestDispatchFailed));
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept concurrent-failure peer");
        serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            server_state,
            Some(handler),
        )
        .expect("serve concurrent failure");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect concurrent failure");
    client
        .write_all(b"GET /failure HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write concurrent-failure request");
    let mut response = String::new();
    client
        .read_to_string(&mut response)
        .expect("read concurrent-failure response");
    server.join().expect("concurrent-failure server thread");
    assert!(
        response.starts_with("HTTP/1.1 500 Internal Server Error"),
        "{response}"
    );
}

#[test]
fn callback_response_strips_body_for_head_requests() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind test listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("listener address");
    let mut state = ServerState::new();
    state.add_route("GET".into(), "/callback".into()).unwrap();
    state.start().unwrap();
    let state = Arc::new(Mutex::new(state));
    let callback: Handler = Arc::new(|_, response| {
        response.write("hidden")?;
        Ok(())
    });
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept test connection");
        serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            server_state,
            Some(callback),
        )
        .expect("serve callback connection");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect test server");
    client
        .write_all(b"HEAD /callback HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write request");
    let mut response = String::new();
    client.read_to_string(&mut response).expect("read response");
    server.join().expect("server thread");
    assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
    assert!(!response.ends_with("hidden"), "{response}");
}

#[test]
fn serves_local_http2_route_over_host_net_stream() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind test listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("listener address");
    let mut state = ServerState::new();
    state.add_route("GET".into(), "/health".into()).unwrap();
    state.start().unwrap();
    let state = Arc::new(Mutex::new(state));
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept test connection");
        serve_connection(
            TcpStream::from_std(stream).expect("tcp stream"),
            server_state,
        )
        .expect("serve connection");
    });
    let client = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .expect("client runtime");
        runtime.block_on(async move {
            let stream = std::net::TcpStream::connect(endpoint).expect("connect test server");
            stream.set_nonblocking(true).expect("nonblocking stream");
            let io = TokioIo::new(tokio::net::TcpStream::from_std(stream).expect("tokio stream"));
            let (mut sender, connection) =
                hyper::client::conn::http2::handshake(TokioExecutor::new(), io)
                    .await
                    .expect("HTTP/2 handshake");
            tokio::spawn(async move {
                let _ = connection.await;
            });
            let request = Request::builder()
                .method("GET")
                .uri("http://localhost/health")
                .body(Full::new(Bytes::new()))
                .expect("request");
            let response = sender.send_request(request).await.expect("HTTP/2 response");
            assert_eq!(response.status(), StatusCode::OK);
        });
    });
    client.join().expect("client thread");
    server.join().expect("server thread");
}

#[test]
fn method_not_allowed_response_carries_allow_header() {
    let response = super::own_answer(super::OwnAnswer::OtherMethods("GET, HEAD".into()));
    assert_eq!(response.status(), hyper::StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(response.headers()["allow"], "GET, HEAD");
}

#[test]
fn options_uses_no_content_and_allow() {
    let outcome = RouteOutcome::MethodNotAllowed(vec!["GET".into(), "HEAD".into()]);
    let answer = super::OwnAnswer::without_route("OPTIONS", &outcome).expect("no route takes it");
    let response = super::own_answer(answer);
    assert_eq!(response.status(), hyper::StatusCode::NO_CONTENT);
    assert_eq!(response.headers()["allow"], "GET, HEAD");
}

#[test]
fn authority_parser_handles_default_and_ipv6_ports() {
    assert_eq!(
        super::parse_authority("example.test").unwrap(),
        ("example.test".into(), 80)
    );
    assert_eq!(
        super::parse_authority("[2001:db8::1]:8080").unwrap(),
        ("2001:db8::1".into(), 8080)
    );
}

#[test]
fn redirects_resolve_relative_paths_and_drop_fragments() {
    assert_eq!(
        super::resolve_redirect("http://example.test/a", "/next").unwrap(),
        "http://example.test/next"
    );
    assert_eq!(
        super::resolve_redirect("http://example.test/a", "?page=2").unwrap(),
        "http://example.test/a?page=2"
    );
    assert_eq!(
        super::resolve_redirect("http://example.test/dir/a", "next").unwrap(),
        "http://example.test/dir/next"
    );
    assert_eq!(
        super::resolve_redirect("http://example.test/a", "/next#x").unwrap(),
        "http://example.test/next"
    );
}

/// The examples of RFC 3986, section 5.4, with the fragment left out.
#[test]
fn a_redirect_resolves_as_the_examples_of_rfc_3986() {
    for (reference, expected) in [
        ("g", "http://a/b/c/g"),
        ("./g", "http://a/b/c/g"),
        ("g/", "http://a/b/c/g/"),
        ("/g", "http://a/g"),
        ("//g", "http://g/"),
        ("?y", "http://a/b/c/d;p?y"),
        ("g?y", "http://a/b/c/g?y"),
        ("#s", "http://a/b/c/d;p?q"),
        ("g#s", "http://a/b/c/g"),
        ("g?y#s", "http://a/b/c/g?y"),
        (";x", "http://a/b/c/;x"),
        ("g;x", "http://a/b/c/g;x"),
        ("g;x?y#s", "http://a/b/c/g;x?y"),
        ("", "http://a/b/c/d;p?q"),
        (".", "http://a/b/c/"),
        ("./", "http://a/b/c/"),
        ("..", "http://a/b/"),
        ("../", "http://a/b/"),
        ("../g", "http://a/b/g"),
        ("../..", "http://a/"),
        ("../../", "http://a/"),
        ("../../g", "http://a/g"),
        ("../../../g", "http://a/g"),
        ("../../../../g", "http://a/g"),
        ("/./g", "http://a/g"),
        ("/../g", "http://a/g"),
        ("g.", "http://a/b/c/g."),
        (".g", "http://a/b/c/.g"),
        ("g..", "http://a/b/c/g.."),
        ("..g", "http://a/b/c/..g"),
        ("./../g", "http://a/b/g"),
        ("./g/.", "http://a/b/c/g/"),
        ("g/./h", "http://a/b/c/g/h"),
        ("g/../h", "http://a/b/c/h"),
        ("g;x=1/./y", "http://a/b/c/g;x=1/y"),
        ("g;x=1/../y", "http://a/b/c/y"),
    ] {
        assert_eq!(
            super::resolve_redirect("http://a/b/c/d;p?q", reference).unwrap(),
            expected,
            "{reference:?}"
        );
    }
}

#[test]
fn a_redirect_goes_to_http_and_https_only() {
    let base = "http://a.test/b";
    for reference in [
        "g:h",
        "mailto:x",
        "ftp://a.test/",
        "http:g",
        "http://u@a.test/",
        "//",
        "/a\nb",
    ] {
        assert!(
            super::resolve_redirect(base, reference).is_err(),
            "{reference:?}"
        );
    }
    for (reference, expected) in [
        ("HTTPS://a.test/x", "https://a.test/x"),
        ("//c.test:81/x", "http://c.test:81/x"),
        ("/a//b/../c", "http://a.test/a//c"),
        ("/%2e%2e/x", "http://a.test/%2e%2e/x"),
        (
            "/x?u=http://c.test/../y",
            "http://a.test/x?u=http://c.test/../y",
        ),
    ] {
        assert_eq!(super::resolve_redirect(base, reference).unwrap(), expected);
    }
}

#[test]
fn compressed_responses_are_rejected_without_decoder_limits() {
    let mut reply = crate::web::ClientReply::new();
    reply.headers.push(("Content-Encoding".into(), "br".into()));
    assert!(matches!(
        reply.body_decoded_bytes(1024),
        Err(crate::WebFailure::UnsupportedEncoding(_))
    ));
}

#[test]
fn client_resolver_filters_mixed_dns_answers_under_rule_i() {
    let resolver = ScriptedResolver {
        answers: HashMap::from([
            (
                "mixed.test".into(),
                vec![
                    bn_core_net::Address::parse("8.8.8.8").unwrap(),
                    bn_core_net::Address::parse("::ffff:127.0.0.1").unwrap(),
                ],
            ),
            (
                "public.test".into(),
                vec![bn_core_net::Address::parse("8.8.8.8").unwrap()],
            ),
            (
                "blocked.test".into(),
                vec![bn_core_net::Address::parse("100.64.0.1").unwrap()],
            ),
        ]),
    };
    // Without policy restriction, resolved destinations are allowed by default.
    assert_eq!(
        super::resolve_validated_addresses("mixed.test", 80, &resolver).unwrap(),
        vec![
            "8.8.8.8".parse::<std::net::IpAddr>().unwrap(),
            "::ffff:127.0.0.1".parse::<std::net::IpAddr>().unwrap(),
        ]
    );
    // Under configured EgressPolicy, candidates outside the allowed CIDRs are filtered.
    let policy = crate::web::EgressPolicy::from_csv("http", "8.8.8.0/24", "80", 2, 1000).unwrap();
    assert_eq!(
        super::resolve_validated_addresses_with_policy(
            "mixed.test",
            80,
            &resolver,
            &policy,
            "http"
        )
        .unwrap(),
        vec!["8.8.8.8".parse::<std::net::IpAddr>().unwrap()]
    );
    assert_eq!(
        super::resolve_validated_addresses_with_policy(
            "public.test",
            80,
            &resolver,
            &policy,
            "http"
        )
        .unwrap(),
        vec!["8.8.8.8".parse::<std::net::IpAddr>().unwrap()]
    );
    // If all candidates are outside CIDR, resolve_validated_addresses_with_policy fails closed.
    assert!(
        super::resolve_validated_addresses_with_policy(
            "blocked.test",
            80,
            &resolver,
            &policy,
            "http"
        )
        .is_err()
    );
}

#[test]
fn explicit_egress_policy_is_applied_after_resolution() {
    let resolver = ScriptedResolver {
        answers: HashMap::from([(
            "allowed.test".into(),
            vec![bn_core_net::Address::parse("93.184.216.34").unwrap()],
        )]),
    };
    let policy = crate::web::EgressPolicy::new(
        Some(vec!["http".into()]),
        Some(vec![bn_core_net::Cidr::parse("93.184.216.0/24").unwrap()]),
        Some(vec![80]),
        2,
        1000,
    )
    .unwrap();
    assert!(
        super::resolve_validated_addresses_with_policy(
            "allowed.test",
            80,
            &resolver,
            &policy,
            "http"
        )
        .is_ok()
    );
    assert!(
        super::resolve_validated_addresses_with_policy(
            "allowed.test",
            8080,
            &resolver,
            &policy,
            "http"
        )
        .is_err()
    );
}

#[test]
fn https_resolution_uses_tls_scheme_and_default_port() {
    let resolver = ScriptedResolver {
        answers: HashMap::from([(
            "secure.test".into(),
            vec![bn_core_net::Address::parse("93.184.216.34").unwrap()],
        )]),
    };
    let policy =
        crate::web::EgressPolicy::new(Some(vec!["https".into()]), None, Some(vec![443]), 2, 1000)
            .unwrap();
    assert!(
        super::resolve_validated_addresses_with_policy(
            "secure.test",
            443,
            &resolver,
            &policy,
            "https"
        )
        .is_ok()
    );
    assert!(
        super::resolve_validated_addresses_with_policy(
            "secure.test",
            80,
            &resolver,
            &policy,
            "http"
        )
        .is_err()
    );
}

#[test]
fn egress_policy_multi_a_first_out_of_cidr_later_allowlisted() {
    // Case (a): first candidate is out-of-CIDR, second is allowlisted -> only allowlisted survives
    let resolver = ScriptedResolver {
        answers: HashMap::from([(
            "multi-a.test".into(),
            vec![
                bn_core_net::Address::parse("1.1.1.1").unwrap(), // out of CIDR
                bn_core_net::Address::parse("93.184.216.34").unwrap(), // in CIDR
            ],
        )]),
    };
    let policy = crate::web::EgressPolicy::new(
        Some(vec!["http".into()]),
        Some(vec![bn_core_net::Cidr::parse("93.184.216.0/24").unwrap()]),
        Some(vec![80]),
        2,
        1000,
    )
    .unwrap();
    let addresses = super::resolve_validated_addresses_with_policy(
        "multi-a.test",
        80,
        &resolver,
        &policy,
        "http",
    )
    .expect("surviving allowlisted address");
    assert_eq!(
        addresses,
        vec!["93.184.216.34".parse::<std::net::IpAddr>().unwrap()]
    );
}

#[test]
fn egress_policy_multi_a_first_allowlisted_later_out_of_cidr() {
    // Case (b): first candidate is allowlisted, second is out-of-CIDR -> only allowlisted survives, does not include non-allowlisted
    let resolver = ScriptedResolver {
        answers: HashMap::from([(
            "multi-b.test".into(),
            vec![
                bn_core_net::Address::parse("93.184.216.34").unwrap(), // in CIDR
                bn_core_net::Address::parse("1.1.1.1").unwrap(),       // out of CIDR
            ],
        )]),
    };
    let policy = crate::web::EgressPolicy::new(
        Some(vec!["http".into()]),
        Some(vec![bn_core_net::Cidr::parse("93.184.216.0/24").unwrap()]),
        Some(vec![80]),
        2,
        1000,
    )
    .unwrap();
    let addresses = super::resolve_validated_addresses_with_policy(
        "multi-b.test",
        80,
        &resolver,
        &policy,
        "http",
    )
    .expect("surviving allowlisted address");
    assert_eq!(
        addresses,
        vec!["93.184.216.34".parse::<std::net::IpAddr>().unwrap()]
    );
}

include!("tests_part2.rs");
