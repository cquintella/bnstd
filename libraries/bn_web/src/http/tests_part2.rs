#[test]
fn egress_policy_multi_a_none_allowlisted_fails_closed() {
    // Case (c): none allowlisted -> fails closed
    let resolver = ScriptedResolver {
        answers: HashMap::from([(
            "multi-c.test".into(),
            vec![
                bn_core_net::Address::parse("1.1.1.1").unwrap(),
                bn_core_net::Address::parse("2.2.2.2").unwrap(),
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
    let result = super::resolve_validated_addresses_with_policy(
        "multi-c.test",
        80,
        &resolver,
        &policy,
        "http",
    );
    assert!(result.is_err());
}

#[test]
fn rate_limited_http_request_returns_429_and_retry_after() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind rate-limit listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("rate-limit listener address");
    let mut state = ServerState::new();
    state
        .start_with_options(crate::web::ServerOptions {
            rate_limit_burst: 1,
            rate_limit_refill_per_second: 1,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    state.add_route("GET".into(), "/limited".into()).unwrap();
    let state = Arc::new(Mutex::new(state));
    let handler: super::Handler = Arc::new(|_, _| Ok(()));
    let server_state = Arc::clone(&state);
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (stream, _) = listener.accept().expect("accept rate-limit peer");
            super::serve_connection_with_handler(
                TcpStream::from_std(stream).expect("tcp stream"),
                Arc::clone(&server_state),
                Some(Arc::clone(&handler)),
            )
            .expect("serve rate-limit request");
        }
    });
    let request = || {
        let mut client = std::net::TcpStream::connect(endpoint).expect("connect rate-limit peer");
        client
            .write_all(b"GET /limited HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .expect("write rate-limit request");
        let mut response = String::new();
        client
            .read_to_string(&mut response)
            .expect("read rate-limit response");
        response
    };
    assert!(request().starts_with("HTTP/1.1 200 OK"));
    let limited = request();
    server.join().expect("rate-limit server thread");
    assert!(limited.starts_with("HTTP/1.1 429 Too Many Requests"));
    assert!(limited.to_ascii_lowercase().contains("retry-after: 1"));
}

#[test]
fn overloaded_http_request_returns_503_without_running_handler() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind overload listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("overload listener address");
    let mut state = ServerState::new();
    state
        .start_with_options(crate::web::ServerOptions {
            pending_work: 1,
            rate_limit_burst: 100,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    state.add_route("GET".into(), "/busy".into()).unwrap();
    let state = Arc::new(Mutex::new(state));
    let (started_sender, started_receiver) = std::sync::mpsc::channel();
    let (release_sender, release_receiver) = std::sync::mpsc::channel();
    let release_receiver = Arc::new(Mutex::new(release_receiver));
    let handler: super::Handler = Arc::new(move |_, _| {
        started_sender.send(()).unwrap();
        release_receiver.lock().unwrap().recv().unwrap();
        Ok(())
    });
    let server_state = Arc::clone(&state);
    let server_handler = Arc::clone(&handler);
    let server = std::thread::spawn(move || {
        let (first, _) = listener.accept().expect("accept first overload peer");
        let first_state = Arc::clone(&server_state);
        let first_handler = Arc::clone(&server_handler);
        let first_worker = std::thread::spawn(move || {
            super::serve_connection_with_handler(
                TcpStream::from_std(first).expect("tcp stream"),
                first_state,
                Some(first_handler),
            )
            .expect("serve first overload request");
        });
        let (second, _) = listener.accept().expect("accept second overload peer");
        super::serve_connection_with_handler(
            TcpStream::from_std(second).expect("tcp stream"),
            server_state,
            Some(server_handler),
        )
        .expect("serve second overload request");
        release_sender.send(()).unwrap();
        first_worker.join().expect("first overload worker");
    });
    let mut first_client =
        std::net::TcpStream::connect(endpoint).expect("connect first overload peer");
    first_client
        .write_all(b"GET /busy HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write first overload request");
    started_receiver.recv().expect("first handler started");
    let mut second_client =
        std::net::TcpStream::connect(endpoint).expect("connect second overload peer");
    second_client
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .expect("set overload read deadline");
    second_client
        .write_all(b"GET /busy HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .expect("write second overload request");
    let mut response = String::new();
    second_client
        .read_to_string(&mut response)
        .expect("read overload response");
    server.join().expect("overload server thread");
    first_client
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .expect("set first response deadline");
    let mut first_response = String::new();
    first_client
        .read_to_string(&mut first_response)
        .expect("read first response");
    assert!(
        response.starts_with("HTTP/1.1 503 Service Unavailable"),
        "{response}"
    );
    assert!(
        first_response.starts_with("HTTP/1.1 200 OK"),
        "{first_response}"
    );
}

#[test]
fn configured_body_timeout_returns_request_timeout() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind body-timeout listener: {error}"),
    };
    let endpoint = listener
        .local_addr()
        .expect("body-timeout listener address");
    let mut state = ServerState::new();
    state
        .start_with_options(crate::web::ServerOptions {
            body_read_ms: 1,
            connection_total_ms: 1000,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    state.add_route("POST".into(), "/body".into()).unwrap();
    let state = Arc::new(Mutex::new(state));
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept body-timeout peer");
        super::serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            state,
            Some(Arc::new(|_, _| Ok(()))),
        )
        .expect("serve body-timeout request");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect body-timeout peer");
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .expect("set body-timeout read deadline");
    client
        .write_all(b"POST /body HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\nConnection: close\r\n\r\n")
        .expect("write body-timeout headers");
    let mut response = String::new();
    client
        .read_to_string(&mut response)
        .expect("read body-timeout response");
    server.join().expect("body-timeout server thread");
    assert!(
        response.starts_with("HTTP/1.1 408 Request Timeout"),
        "{response}"
    );
}

#[test]
fn configured_header_timeout_closes_a_partial_request() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind header-timeout listener: {error}"),
    };
    let endpoint = listener
        .local_addr()
        .expect("header-timeout listener address");
    let mut state = ServerState::new();
    state
        .start_with_options(crate::web::ServerOptions {
            header_read_ms: 1,
            connection_total_ms: 1000,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    state.add_route("GET".into(), "/partial".into()).unwrap();
    let state = Arc::new(Mutex::new(state));
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept header-timeout peer");
        let result = super::serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            state,
            Some(Arc::new(|_, _| Ok(()))),
        );
        assert!(result.is_err(), "partial headers must time out");
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect header-timeout peer");
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .expect("set header-timeout read deadline");
    client
        .write_all(b"GET /partial HTTP/1.1\r\nHost: localhost\r\n")
        .expect("write partial headers");
    let mut response = Vec::new();
    let _ = client.read_to_end(&mut response);
    server.join().expect("header-timeout server thread");
    assert!(!response.starts_with(b"HTTP/1.1 200 OK"));
}

#[test]
fn configured_tls_handshake_timeout_closes_an_idle_peer() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind TLS-timeout listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("TLS-timeout listener address");
    let mut state = ServerState::new();
    state
        .start_with_options(crate::web::ServerOptions {
            tls_handshake_ms: 1,
            connection_total_ms: 1000,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    let state = Arc::new(Mutex::new(state));
    let config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(NoCertificateResolver));
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept TLS-timeout peer");
        let result = super::serve_tls_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            state,
            Arc::new(config),
            None,
        );
        assert!(result.is_err(), "idle TLS handshake must time out");
    });
    let _client = std::net::TcpStream::connect(endpoint).expect("connect TLS-timeout peer");
    server.join().expect("TLS-timeout server thread");
}

#[test]
fn configured_connection_deadline_closes_a_stalled_request() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind connection-timeout listener: {error}"),
    };
    let endpoint = listener
        .local_addr()
        .expect("connection-timeout listener address");
    let mut state = ServerState::new();
    state
        .start_with_options(crate::web::ServerOptions {
            header_read_ms: 60_000,
            connection_total_ms: 1,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    let state = Arc::new(Mutex::new(state));
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept connection-timeout peer");
        let result = super::serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            state,
            Some(Arc::new(|_, _| Ok(()))),
        );
        assert!(
            result.is_err(),
            "stalled connection must hit total deadline"
        );
    });
    let mut client =
        std::net::TcpStream::connect(endpoint).expect("connect connection-timeout peer");
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .expect("set connection-timeout read deadline");
    client
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n")
        .expect("write partial request");
    let mut response = Vec::new();
    let _ = client.read_to_end(&mut response);
    server.join().expect("connection-timeout server thread");
    assert!(!response.starts_with(b"HTTP/1.1 200 OK"));
}

#[test]
fn configured_http2_idle_keep_alive_closes_a_peer_that_ignores_ping() {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind HTTP/2 idle-timeout listener: {error}"),
    };
    let endpoint = listener
        .local_addr()
        .expect("HTTP/2 idle-timeout listener address");
    let mut state = ServerState::new();
    state
        .start_with_options(crate::web::ServerOptions {
            idle_keep_alive_ms: 10,
            connection_total_ms: 60_000,
            ..crate::web::ServerOptions::default()
        })
        .unwrap();
    let state = Arc::new(Mutex::new(state));
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept HTTP/2 idle-timeout peer");
        let result = super::serve_connection_with_handler(
            TcpStream::from_std(stream).expect("tcp stream"),
            state,
            Some(Arc::new(|_, _| Ok(()))),
        );
        assert!(
            result.is_err(),
            "an unanswered HTTP/2 keep-alive ping must close the connection"
        );
    });
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect HTTP/2 peer");
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(1)))
        .expect("set HTTP/2 idle-timeout read deadline");
    client
        .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n")
        .expect("write HTTP/2 preface");
    client
        .write_all(&[0, 0, 0, 4, 0, 0, 0, 0, 0])
        .expect("write HTTP/2 settings");
    let mut buffer = [0_u8; 1024];
    let mut reached_eof = false;
    loop {
        match client.read(&mut buffer) {
            Ok(0) => {
                reached_eof = true;
                break;
            }
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(error) => panic!("read HTTP/2 idle-timeout result: {error}"),
        }
    }
    let _ = client.shutdown(std::net::Shutdown::Both);
    server.join().expect("HTTP/2 idle-timeout server thread");
    assert!(
        reached_eof,
        "server must close an idle HTTP/2 peer after unanswered ping"
    );
}

#[test]
fn redirect_destination_is_revalidated_with_the_same_resolver_policy() {
    let resolver = ScriptedResolver {
        answers: HashMap::from([
            (
                "public.test".into(),
                vec![bn_core_net::Address::parse("8.8.8.8").unwrap()],
            ),
            (
                "blocked.test".into(),
                vec![bn_core_net::Address::parse("169.254.169.254").unwrap()],
            ),
        ]),
    };
    let redirect =
        super::resolve_redirect("http://public.test/start", "http://blocked.test/metadata")
            .unwrap();
    assert_eq!(redirect, "http://blocked.test/metadata");
    let policy = crate::web::EgressPolicy::from_csv("http", "8.8.8.0/24", "80", 2, 1000).unwrap();
    assert!(
        super::resolve_validated_addresses_with_policy(
            "public.test",
            80,
            &resolver,
            &policy,
            "http"
        )
        .is_ok()
    );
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

fn assert_static_refusals_and_conditional(send_raw: &impl Fn(&str) -> String, etag_val: &str) {
    let res_dot =
        send_raw("GET /assets/.secret HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(res_dot.starts_with("HTTP/1.1 404 Not Found"), "{res_dot}");

    let res_traversal = send_raw(
        "GET /assets/../hello.txt HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    );
    assert!(
        res_traversal.starts_with("HTTP/1.1 400 Bad Request"),
        "{res_traversal}"
    );

    let res_post = send_raw(
        "POST /assets/hello.txt HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
    );
    assert!(
        res_post.starts_with("HTTP/1.1 405 Method Not Allowed"),
        "{res_post}"
    );
    assert!(res_post.contains("allow: GET, HEAD"), "{res_post}");

    let conditional = format!(
        "GET /assets/hello.txt HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nIf-None-Match: {etag_val}\r\n\r\n"
    );
    let not_modified = send_raw(&conditional);
    assert!(
        not_modified.starts_with("HTTP/1.1 304 Not Modified"),
        "{not_modified}"
    );
    assert!(not_modified.ends_with("\r\n\r\n"), "{not_modified}");
}

fn sample_static_tree() -> std::path::PathBuf {
    let temp_dir = std::env::temp_dir().join(format!("bnweb-static-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(temp_dir.join("sub")).expect("create test dirs");
    std::fs::write(temp_dir.join("index.html"), "<html>index</html>").unwrap();
    std::fs::write(temp_dir.join("hello.txt"), "hello static").unwrap();
    std::fs::write(
        temp_dir.join("sub").join("style.css"),
        "body { color: red; }",
    )
    .unwrap();
    std::fs::write(temp_dir.join(".secret"), "shh").unwrap();
    temp_dir
}

#[test]
fn serves_static_files_with_mime_etag_conditional_and_sanitization() {
    let temp_dir = sample_static_tree();

    let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) => panic!("bind test listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("listener address");

    let mut state = ServerState::new();
    state
        .add_static(
            "/assets",
            temp_dir.to_str().unwrap(),
            Arc::new(crate::web::policy_opener::TestFsOpener),
        )
        .expect("add static mount");
    state
        .add_route("GET".into(), "/assets/override".into())
        .expect("add explicit route");
    state.start().expect("start server");

    let state = Arc::new(Mutex::new(state));
    let override_handler: super::Handler = Arc::new(|_, res| {
        let _ = res.write("explicit route wins");
        Ok(())
    });

    let server_state = Arc::clone(&state);
    let server_handler = Arc::clone(&override_handler);
    let server = std::thread::spawn(move || {
        for _ in 0..8 {
            let (stream, _) = listener.accept().expect("accept connection");
            let _ = super::serve_connection_with_handler(
                TcpStream::from_std(stream).expect("tcp stream"),
                Arc::clone(&server_state),
                Some(Arc::clone(&server_handler)),
            );
        }
    });

    let send_raw = |req: &str| -> String {
        let mut client = std::net::TcpStream::connect(endpoint).expect("connect");
        client.write_all(req.as_bytes()).expect("write request");
        let mut response = String::new();
        client.read_to_string(&mut response).expect("read response");
        response
    };

    // 1. GET static file: 200 OK, mime type, content, ETag, Last-Modified
    let res =
        send_raw("GET /assets/hello.txt HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(res.starts_with("HTTP/1.1 200 OK"), "{res}");
    assert!(
        res.contains("content-type: text/plain; charset=utf-8"),
        "{res}"
    );
    assert!(res.contains("content-length: 12"), "{res}");
    assert!(res.contains("etag: "), "{res}");
    assert!(res.contains("last-modified: "), "{res}");
    assert!(res.ends_with("\r\n\r\nhello static"), "{res}");

    // Extract ETag for conditional test
    let etag_line = res
        .lines()
        .find(|l| l.to_lowercase().starts_with("etag: "))
        .unwrap();
    let etag_val = etag_line.split_once(':').unwrap().1.trim();

    // 2. HEAD static file: 200 OK, same headers, empty body
    let res_head =
        send_raw("HEAD /assets/hello.txt HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(res_head.starts_with("HTTP/1.1 200 OK"), "{res_head}");
    assert!(res_head.contains("content-length: 12"), "{res_head}");
    assert!(res_head.ends_with("\r\n\r\n"), "{res_head}");

    // 3. Explicit route wins over static
    let res_override =
        send_raw("GET /assets/override HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(
        res_override.starts_with("HTTP/1.1 200 OK"),
        "{res_override}"
    );
    assert!(
        res_override.contains("explicit route wins"),
        "{res_override}"
    );

    // 4. Directory root serves index.html
    let res_dir = send_raw("GET /assets/ HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    assert!(res_dir.starts_with("HTTP/1.1 200 OK"), "{res_dir}");
    assert!(
        res_dir.contains("content-type: text/html; charset=utf-8"),
        "{res_dir}"
    );
    assert!(res_dir.ends_with("<html>index</html>"), "{res_dir}");

    assert_static_refusals_and_conditional(&send_raw, etag_val);

    server.join().expect("server thread");
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn safe_address_binding_connects_to_exact_validated_address_without_dns_rebinding() {
    struct CountingResolver {
        calls: std::sync::atomic::AtomicUsize,
        addresses: Vec<bn_core_net::Address>,
    }

    impl super::AddressResolver for CountingResolver {
        fn resolve(
            &self,
            _host: &str,
            _port: u16,
            maximum: usize,
            _timeout: std::time::Duration,
        ) -> Result<Vec<bn_core_net::Address>, WebFailure> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(self.addresses.iter().copied().take(maximum).collect())
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            let _ = stream.flush();
        }
    });

    let resolver = CountingResolver {
        calls: std::sync::atomic::AtomicUsize::new(0),
        addresses: vec![bn_core_net::Address::parse("127.0.0.1").unwrap()],
    };

    // 1. Policy allows 127.0.0.0/8: exactly one DNS resolution occurs, and connect dials the validated address.
    let allowed_policy =
        crate::web::EgressPolicy::from_csv("http", "127.0.0.0/8", &port.to_string(), 0, 5000)
            .unwrap();
    let url = format!("http://rebind.test:{port}/");
    let res =
        super::client_request_with_resolver_and_policy("GET", &url, "", &resolver, &allowed_policy)
            .expect("request success");
    assert_eq!(res.status, 200);
    assert_eq!(resolver.calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    // 2. Policy rejecting destination: fails before connect without any second lookup or stream dial.
    let denied_policy =
        crate::web::EgressPolicy::from_csv("http", "192.168.0.0/16", &port.to_string(), 0, 5000)
            .unwrap();
    let err =
        super::client_request_with_resolver_and_policy("GET", &url, "", &resolver, &denied_policy)
            .expect_err("policy rejection");
    assert!(matches!(err, WebFailure::EgressDenied(_)), "{err:?}");
    assert_eq!(resolver.calls.load(std::sync::atomic::Ordering::SeqCst), 2);

    server.join().expect("server thread join");
}
