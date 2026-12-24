// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.


#[test]
fn server_reaps_finished_connection_workers() {
    let mut server = ServerState::new();
    let worker = std::thread::spawn(|| {});
    server.track_connection_worker(worker);
    std::thread::yield_now();
    server.reap_finished_workers();
    assert_eq!(server.active_connections(), 0);
}

/// A started server that serves each of `streams` on a thread.
fn serving(streams: Vec<bn_core_net::TcpStream>) -> std::sync::Arc<std::sync::Mutex<ServerState>> {
    let state = std::sync::Arc::new(std::sync::Mutex::new(ServerState::new()));
    state.lock().unwrap().start().unwrap();
    for stream in streams {
        state.lock().unwrap().admit_connection().unwrap();
        let served = std::sync::Arc::clone(&state);
        let worker = std::thread::spawn(move || {
            ServerState::run_connection_worker(&served, || {
                crate::http::serve_connection(stream, std::sync::Arc::clone(&served)).unwrap();
            });
        });
        state.lock().unwrap().track_connection_worker(worker);
    }
    state
}

#[test]
fn server_stop_cancels_an_admitted_socket_without_sleep() {
    let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind cancellation listener: {error}"),
    };
    let endpoint = listener
        .local_addr()
        .expect("cancellation listener address");
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect cancellation peer");
    let (accepted, _) = listener.accept().expect("accept cancellation peer");
    let accepted = bn_core_net::TcpStream::from_std(accepted).expect("tcp stream");
    let state = serving(vec![accepted]);
    state.lock().unwrap().begin_stop(1000).unwrap();
    let mut buffer = [0_u8; 1];
    assert_eq!(client.read(&mut buffer).unwrap(), 0);
    super::drain_server(&state, 1000, false).unwrap();
}

#[test]
fn a_listener_that_panics_leaves_the_server_failed() {
    let state = std::sync::Arc::new(std::sync::Mutex::new(ServerState::new()));
    state.lock().unwrap().start().unwrap();
    let listener = |panics: bool| {
        let guard = super::server::ListenerGuard(std::sync::Arc::clone(&state));
        std::thread::spawn(move || {
            let _guard = guard;
            assert!(!panics, "controlled listener failure");
        })
        .join()
    };
    listener(false).expect("the listener ends");
    assert_eq!(state.lock().unwrap().status(), ServerStatus::Accepting);
    listener(true).expect_err("the listener panics");
    assert_eq!(state.lock().unwrap().status(), ServerStatus::Failed);
}

#[test]
fn server_stop_is_idempotent_after_drain() {
    let mut server = ServerState::new();
    server.start().unwrap();
    server.stop(1000).unwrap();
    server.stop(1000).unwrap();
    server.close(1000).unwrap();
    server.close(1000).unwrap();
}

#[test]
fn failed_connection_worker_is_reaped_without_leaking_admission() {
    let state = std::sync::Arc::new(std::sync::Mutex::new(ServerState::new()));
    {
        let mut server = state.lock().unwrap();
        server.start().unwrap();
        server.admit_connection().unwrap();
    }
    let worker_state = std::sync::Arc::clone(&state);
    let (failed_sender, failed_receiver) = std::sync::mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || {
        ServerState::run_connection_worker(&worker_state, || {
            panic!("controlled connection worker failure");
        });
        failed_sender.send(()).unwrap();
    });
    state.lock().unwrap().track_connection_worker(worker);
    failed_receiver.recv().unwrap();
    let mut server = state.lock().unwrap();
    for _ in 0..1000 {
        server.reap_finished_workers();
        if server.tracked_worker_count() == 0 {
            assert_eq!(server.active_connections(), 0);
            return;
        }
        drop(server);
        std::thread::yield_now();
        server = state.lock().unwrap();
    }
    panic!("failed connection worker was not reaped");
}

#[test]
fn server_stop_cancels_multiple_admitted_sockets() {
    let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind multi-cancellation listener: {error}"),
    };
    let endpoint = listener
        .local_addr()
        .expect("multi-cancellation listener address");
    let mut clients = Vec::new();
    let mut accepted = Vec::new();
    for _ in 0..2 {
        clients
            .push(std::net::TcpStream::connect(endpoint).expect("connect multi-cancellation peer"));
        accepted.push(
            bn_core_net::TcpStream::from_std(
                listener.accept().expect("accept multi-cancellation peer").0,
            )
            .expect("tcp stream"),
        );
    }
    let state = serving(accepted);
    state.lock().unwrap().begin_stop(1000).unwrap();
    for mut client in clients {
        let mut buffer = [0_u8; 1];
        assert_eq!(client.read(&mut buffer).unwrap(), 0);
    }
    super::drain_server(&state, 1000, false).unwrap();
}

#[test]
fn server_stop_drains_a_slow_http_worker() {
    let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => return,
        Err(error) => panic!("bind slow-worker listener: {error}"),
    };
    let endpoint = listener.local_addr().expect("slow-worker listener address");
    let mut client = std::net::TcpStream::connect(endpoint).expect("connect slow-worker peer");
    let (accepted, _) = listener.accept().expect("accept slow-worker peer");
    let accepted = bn_core_net::TcpStream::from_std(accepted).expect("tcp stream");
    let state = std::sync::Arc::new(std::sync::Mutex::new(ServerState::new()));
    {
        let mut server = state.lock().unwrap();
        server.start().unwrap();
        server.admit_connection().unwrap();
    }
    let worker_state = std::sync::Arc::clone(&state);
    let (worker_done_sender, worker_done_receiver) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let result = crate::http::serve_connection(accepted, worker_state)
            .map_err(|error| error.to_string());
        worker_done_sender
            .send(result)
            .expect("slow worker completion receiver");
    });
    client
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n")
        .expect("write partial request");
    {
        let mut server = state.lock().unwrap();
        server.track_connection_worker(worker);
        server.begin_stop(1000).unwrap();
    }

    let worker_result = worker_done_receiver
        .recv_timeout(std::time::Duration::from_secs(1))
        .expect("slow HTTP worker did not stop after socket cancellation");
    let mut server = state.lock().unwrap();
    server.reap_finished_workers();
    let expected_cancellation = worker_result.as_ref().err().is_none_or(|error| {
        error.contains("IncompleteMessage")
            || error.contains("connection closed before message completed")
            // Windows reports the cancelled socket as WSAECONNABORTED.
            || error.contains("(os error 10053)")
    });
    assert!(
        expected_cancellation,
        "unexpected slow worker result: {worker_result:?}"
    );
    server.release_connection();
    assert_eq!(server.active_connections(), 0);
    server.finish_stop().unwrap();
}

#[test]
fn server_dispatch_releases_queue_and_returns_route_outcomes() {
    let mut server = ServerState::new();
    server.add_route("GET".into(), "/health".into()).unwrap();
    server.start().unwrap();
    let mut matched = false;
    server
        .dispatch("GET", "/health", |outcome| {
            matched = matches!(outcome, RouteOutcome::Matched(_, _));
        })
        .unwrap();
    assert!(matched);
    let mut method_not_allowed = false;
    server
        .dispatch("POST", "/health", |outcome| {
            method_not_allowed = matches!(outcome, RouteOutcome::MethodNotAllowed(_));
        })
        .unwrap();
    assert!(method_not_allowed);
    server.stop(1000).unwrap();
    assert_eq!(
        server.dispatch("GET", "/health", |_| {}),
        Err("server is not accepting requests")
    );
}

#[test]
fn head_reuses_get_route() {
    let routes = vec![Route {
        method: "GET".into(),
        pattern: "/health".into(),
        order: 0,
    }];
    let (route, _) = route_for_request(&routes, "HEAD", "/health").unwrap();
    assert_eq!(route.method, "GET");
}

#[test]
fn dispatch_distinguishes_not_found_and_method_not_allowed() {
    let routes = vec![Route {
        method: "GET".into(),
        pattern: "/health".into(),
        order: 0,
    }];
    assert!(matches!(
        dispatch_route(&routes, "GET", "/health"),
        RouteOutcome::Matched(_, _)
    ));
    assert_eq!(
        dispatch_route(&routes, "POST", "/health"),
        RouteOutcome::MethodNotAllowed(vec!["GET".into()])
    );
    assert_eq!(
        dispatch_route(&routes, "GET", "/missing"),
        RouteOutcome::NotFound
    );
}

#[test]
fn query_preserves_duplicates_and_plus() {
    assert_eq!(query_values("a=1&a=2&x=a+b", "a").unwrap(), vec!["1", "2"]);
    assert_eq!(query_values("x=a+b", "x").unwrap(), vec!["a+b"]);
    let values = super::QueryValues::from_query("a=1&a=2", "a").unwrap();
    assert_eq!(values.count(), 2);
    assert_eq!(values.get(1), Some("2"));
    assert_eq!(values.get(2), None);
}

#[test]
fn headers_are_case_insensitive_and_preserve_duplicates() {
    let headers = vec![
        ("X-Test".into(), "one".into()),
        ("x-test".into(), "two".into()),
    ];
    assert_eq!(
        header_values(&headers, "X-TEST").unwrap(),
        vec!["one", "two"]
    );
    assert!(header_values(&headers, "bad:name").is_err());
    let values = super::HeaderValues::from_headers(&headers, "x-test").unwrap();
    assert_eq!(values.count(), 2);
    assert_eq!(values.get(0), Some("one"));
}

#[test]
fn body_limit_rejects_truncation_and_invalid_bounds() {
    assert_eq!(bounded_body("abc", 3).unwrap(), "abc");
    assert!(bounded_body("abcd", 3).is_err());
    assert!(bounded_body("", -1).is_err());
}

#[test]
fn request_canonicalizes_target_and_exposes_bounded_collections() {
    let request = super::Request::new(
        "GET",
        "/x?a=1&a=2",
        vec![("X-ID".into(), "7".into())],
        "body",
        "192.0.2.1".parse().unwrap(),
    )
    .unwrap();
    assert_eq!(request.target.path, "/x");
    assert_eq!(request.method(), "GET");
    assert_eq!(request.target(), "/x");
    assert_eq!(request.body(4).unwrap(), "body");
    assert_eq!(
        request.peer_address(),
        "192.0.2.1".parse::<IpAddr>().unwrap()
    );
    assert_eq!(
        request.effective_client_address(false),
        "192.0.2.1".parse::<IpAddr>().unwrap()
    );
    assert_eq!(request.query("a").unwrap().count(), 2);
    assert_eq!(request.header("x-id").unwrap().get(0), Some("7"));
    assert!(super::Request::new("get", "/", Vec::new(), "", "192.0.2.1".parse().unwrap()).is_err());
    assert!(
        super::Request::new(
            "GET",
            "/",
            Vec::new(),
            &"x".repeat(8 * 1024 * 1024 + 1),
            "192.0.2.1".parse().unwrap()
        )
        .is_err()
    );
}

#[test]
fn request_enforces_header_and_query_bounds() {
    let headers = vec![("x-test".into(), "a".repeat(64 * 1024))];
    assert!(super::Request::new("GET", "/", headers, "", "127.0.0.1".parse().unwrap()).is_err());
    let query = (0..1_001)
        .map(|index| format!("k{index}=v"))
        .collect::<Vec<_>>()
        .join("&");
    assert!(query_values(&query, "missing").is_err());
}

#[test]
fn client_url_validation_rejects_unsafe_forms() {
    assert!(validate_client_url("https://example.test/path").is_ok());
    for url in [
        "ftp://example.test",
        "https:///path",
        "https://u:p@example.test",
        "https://example.test/#frag",
    ] {
        assert!(validate_client_url(url).is_err());
    }
}

#[test]
fn ssrf_guard_rejects_private_and_empty_resolution_by_default() {
    let default_policy = super::EgressPolicy::default();
    assert!(
        default_policy
            .filter_allowed_addresses("http", 80, &[])
            .is_err()
    );
    // Default client policy allows loopback and private destinations without error.
    assert!(
        default_policy
            .filter_allowed_addresses("http", 80, &["127.0.0.1".parse().unwrap()])
            .is_ok()
    );
    assert!(
        default_policy
            .filter_allowed_addresses("http", 80, &["192.168.1.1".parse().unwrap()])
            .is_ok()
    );
    // Restrictive policy rejects private destinations outside its CIDRs.
    let restricted =
        super::EgressPolicy::from_csv("http", "93.184.216.0/24", "80", 1, 1000).unwrap();
    assert!(
        restricted
            .filter_allowed_addresses("http", 80, &["127.0.0.1".parse().unwrap()])
            .is_err()
    );
}

#[test]
fn ssrf_guard_reclassifies_ipv4_mapped_ipv6_as_ipv4() {
    let policy =
        super::EgressPolicy::from_csv("http", "10.0.0.0/8,127.0.0.0/8", "80", 1, 1000).unwrap();
    for address in ["::ffff:127.0.0.1", "::ffff:10.0.0.1"] {
        assert!(
            policy
                .filter_allowed_addresses("http", 80, &[address.parse().unwrap()])
                .is_ok(),
            "{address} must match IPv4 CIDRs"
        );
    }
    for address in ["::ffff:169.254.169.254", "::ffff:100.64.0.1", "::1"] {
        assert!(
            policy
                .filter_allowed_addresses("http", 80, &[address.parse().unwrap()])
                .is_err(),
            "{address} outside CIDR must be rejected"
        );
    }
    let all_ipv4 = super::EgressPolicy::from_csv("http", "0.0.0.0/0", "80", 1, 1000).unwrap();
    assert!(
        all_ipv4
            .filter_allowed_addresses("http", 80, &["::1".parse().unwrap()])
            .is_err(),
        "::1 must not be reclassified as IPv4"
    );
    assert!(
        all_ipv4
            .filter_allowed_addresses("http", 80, &["::ffff:127.0.0.1".parse().unwrap()])
            .is_ok(),
        "::ffff:127.0.0.1 must match 0.0.0.0/0"
    );
}

#[test]
fn ssrf_guard_rejects_special_ipv4_ranges_but_allows_global_ipv4() {
    let policy = super::EgressPolicy::from_csv("http", "8.8.8.0/24", "80", 1, 1000).unwrap();
    for address in [
        "100.64.0.1",
        "100.127.255.254",
        "192.0.2.1",
        "198.18.0.1",
        "198.51.100.1",
        "203.0.113.1",
    ] {
        assert!(
            policy
                .filter_allowed_addresses("http", 80, &[address.parse().unwrap()])
                .is_err(),
            "{address} outside CIDRs must be rejected"
        );
    }
    assert!(
        policy
            .filter_allowed_addresses("http", 80, &["8.8.8.8".parse().unwrap()])
            .is_ok()
    );
}

#[test]
fn egress_policy_is_immutable_and_fail_closed() {
    let policy = super::EgressPolicy::new(
        Some(vec!["http".into()]),
        Some(vec![bn_core_net::Cidr::parse("93.184.216.0/24").unwrap()]),
        Some(vec![80]),
        2,
        1000,
    )
    .unwrap();
    assert!(
        policy
            .filter_allowed_addresses("http", 80, &["93.184.216.34".parse().unwrap()])
            .map(|_| ())
            .is_ok()
    );
    assert!(
        policy
            .filter_allowed_addresses("http", 443, &["93.184.216.34".parse().unwrap()])
            .map(|_| ())
            .is_err()
    );
    assert!(
        policy
            .filter_allowed_addresses("http", 80, &["100.64.0.1".parse().unwrap()])
            .map(|_| ())
            .is_err()
    );
    assert!(super::EgressPolicy::new(Some(vec!["ftp".into()]), None, None, 1, 1000).is_err());
    let empty = super::EgressPolicy::from_csv("http", "", "", 1, 1000).unwrap();
    assert!(
        empty
            .filter_allowed_addresses("http", 80, &["93.184.216.34".parse().unwrap()])
            .map(|_| ())
            .is_err()
    );
    let too_many = std::iter::repeat_n("http", crate::web_limits().egress_list_max + 1)
        .collect::<Vec<_>>()
        .join(",");
    assert!(super::EgressPolicy::from_csv(&too_many, "", "", 1, 1000).is_err());

    // Multi-candidate filtering checks on EgressPolicy directly
    let multi_ips = [
        "100.64.0.1".parse::<IpAddr>().unwrap(),
        "93.184.216.34".parse::<IpAddr>().unwrap(),
        "1.1.1.1".parse::<IpAddr>().unwrap(),
    ];
    let filtered = policy
        .filter_allowed_addresses("http", 80, &multi_ips)
        .unwrap();
    assert_eq!(filtered, vec!["93.184.216.34".parse::<IpAddr>().unwrap()]);
    assert!(
        policy
            .filter_allowed_addresses("http", 80, &["100.64.0.1".parse::<IpAddr>().unwrap()])
            .is_err()
    );
    assert!(policy.filter_allowed_addresses("http", 80, &[]).is_err());
}

#[test]
fn ssrf_policy_can_be_exercised_with_the_local_fake_resolver() {
    let policy = super::EgressPolicy::from_csv("http", "93.184.216.0/24", "80", 1, 1000).unwrap();
    let resolver = crate::test_support::FakeResolver::default();
    resolver.insert(
        "metadata.test",
        vec!["::ffff:169.254.169.254".parse().unwrap()],
    );
    let addresses = resolver
        .resolve(
            "metadata.test",
            crate::web_limits().resolved_addresses_max,
        )
        .unwrap();
    let addresses = addresses
        .into_iter()
        .map(bn_core_net::Address::as_std)
        .collect::<Vec<_>>();
    assert!(
        policy
            .filter_allowed_addresses("http", 80, &addresses)
            .is_err()
    );
}

#[test]
fn proxy_provenance_requires_explicit_trust_and_valid_ip() {
    let peer = "192.0.2.10".parse().unwrap();
    assert_eq!(
        effective_client_address(peer, Some("198.51.100.4"), true),
        "198.51.100.4".parse::<IpAddr>().unwrap()
    );
    assert_eq!(
        effective_client_address(peer, Some("198.51.100.4"), false),
        peer
    );
    assert_eq!(
        effective_client_address(peer, Some("not-an-ip"), true),
        peer
    );
}

#[test]
fn request_does_not_trust_forwarded_for_by_default() {
    let peer = "192.0.2.10".parse().unwrap();
    let request = super::Request::new(
        "GET",
        "/",
        vec![("X-Forwarded-For".into(), "198.51.100.4".into())],
        "",
        peer,
    )
    .unwrap();
    assert_eq!(request.peer_address(), peer);
    assert_eq!(request.effective_client_address(false), peer);
}
