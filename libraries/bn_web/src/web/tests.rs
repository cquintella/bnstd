use super::server::ServerOptions;
use super::server::ServerStatus;
use super::{
    Route, RouteOutcome, ServerState, allowed_methods, bounded_body, canonical_target,
    dispatch_route, effective_client_address, header_values, query_values, route_for_request,
    select_route, validate_client_url,
};
use std::{
    io::{Read, Write},
    net::IpAddr,
};

#[test]
fn server_options_validate_before_accepting_and_bound_quotas() {
    let options = ServerOptions {
        active_connections: 1,
        pending_work: 1,
        ..ServerOptions::default()
    };
    options.validate().unwrap();
    let mut server = ServerState::new();
    server.start_with_options(options).unwrap();
    server.admit_connection().unwrap();
    assert!(server.admit_connection().is_err());
    assert!(
        ServerOptions {
            active_connections: 0,
            ..ServerOptions::default()
        }
        .validate()
        .is_err()
    );
}

#[test]
fn rate_limit_rejects_before_handler_and_bounds_keys() {
    let options = ServerOptions {
        rate_limit_burst: 1,
        rate_limit_refill_per_second: 1,
        rate_limit_key_capacity: 1,
        ..ServerOptions::default()
    };
    let mut server = ServerState::new();
    server.start_with_options(options).unwrap();
    server.add_route("GET".into(), "/".into()).unwrap();
    let mut handled = 0;
    server
        .dispatch_with_key("GET", "/", "client-a", |_| handled += 1)
        .unwrap();
    assert_eq!(handled, 1);
    assert_eq!(
        server.dispatch_with_key("GET", "/", "client-a", |_| handled += 1),
        Err("rate limit exceeded")
    );
    assert_eq!(handled, 1);
    assert_eq!(
        server.dispatch_with_key("GET", "/", "client-b", |_| handled += 1),
        Ok(())
    );
}

#[test]
fn rate_limit_refills_with_controlled_time_and_evicts_oldest_key() {
    let options = ServerOptions {
        rate_limit_burst: 1,
        rate_limit_refill_per_second: 1,
        rate_limit_key_capacity: 2,
        ..ServerOptions::default()
    };
    let mut server = ServerState::new();
    server.start_with_options(options).unwrap();
    server.add_route("GET".into(), "/".into()).unwrap();
    let origin = std::time::Instant::now();
    server
        .dispatch_with_key_at("GET", "/", "route-a|client-a", origin, |_| {})
        .unwrap();
    assert_eq!(
        server.dispatch_with_key_at("GET", "/", "route-a|client-a", origin, |_| {}),
        Err("rate limit exceeded")
    );
    server
        .dispatch_with_key_at(
            "GET",
            "/",
            "route-b|client-a",
            origin + std::time::Duration::from_millis(1),
            |_| {},
        )
        .unwrap();
    server
        .dispatch_with_key_at(
            "GET",
            "/",
            "route-c|client-a",
            origin + std::time::Duration::from_millis(2),
            |_| {},
        )
        .unwrap();
    assert_eq!(
        server.dispatch_with_key_at(
            "GET",
            "/",
            "route-a|client-a",
            origin + std::time::Duration::from_millis(3),
            |_| {},
        ),
        Ok(()),
        "oldest route-a bucket must be evicted"
    );
    assert_eq!(
        server.dispatch_with_key_at(
            "GET",
            "/",
            "route-c|client-a",
            origin + std::time::Duration::from_millis(3),
            |_| {},
        ),
        Err("rate limit exceeded"),
        "newest route-c bucket must remain"
    );
}

#[test]
fn rate_limit_refills_fractional_seconds_without_losing_remainder() {
    let options = ServerOptions {
        rate_limit_burst: 1,
        rate_limit_refill_per_second: 10,
        rate_limit_key_capacity: 1,
        ..ServerOptions::default()
    };
    let mut server = ServerState::new();
    server.start_with_options(options).unwrap();
    server.add_route("GET".into(), "/".into()).unwrap();
    let origin = std::time::Instant::now();
    server
        .dispatch_with_key_at("GET", "/", "client-a", origin, |_| {})
        .unwrap();
    assert_eq!(
        server.dispatch_with_key_at(
            "GET",
            "/",
            "client-a",
            origin + std::time::Duration::from_millis(50),
            |_| {},
        ),
        Err("rate limit exceeded")
    );
    server
        .dispatch_with_key_at(
            "GET",
            "/",
            "client-a",
            origin + std::time::Duration::from_millis(100),
            |_| {},
        )
        .unwrap();
    assert_eq!(
        server.dispatch_with_key_at(
            "GET",
            "/",
            "client-a",
            origin + std::time::Duration::from_millis(150),
            |_| {},
        ),
        Err("rate limit exceeded")
    );
    server
        .dispatch_with_key_at(
            "GET",
            "/",
            "client-a",
            origin + std::time::Duration::from_millis(200),
            |_| {},
        )
        .unwrap();
}

#[test]
fn server_status_tracks_readiness_and_drain() {
    let mut server = ServerState::new();
    assert_eq!(server.status(), ServerStatus::Starting);
    assert!(!server.is_ready());
    server.start().unwrap();
    assert_eq!(server.status(), ServerStatus::Accepting);
    assert!(server.is_ready());
    server.begin_stop(1000).unwrap();
    assert_eq!(server.status(), ServerStatus::Draining);
    assert!(!server.is_ready());
    server.finish_stop().unwrap();
    server.mark_closed();
    assert_eq!(server.status(), ServerStatus::Stopped);
    let mut failed = ServerState::new();
    failed.mark_failed();
    assert_eq!(failed.status(), ServerStatus::Failed);
    assert!(!failed.is_ready());
}

#[test]
fn server_stats_are_read_only_and_saturating() {
    let mut server = ServerState::new();
    assert_eq!(server.stats().accepted, 0);
    server.start().unwrap();
    server.dispatch("GET", "/", |_| {}).unwrap();
    let stats = server.stats();
    assert_eq!(stats.accepted, 1);
    assert_eq!(stats.active, 0);
    assert_eq!(stats.completed, 1);
    assert!(stats.duration_total_ms <= 1_000);
    assert!(stats.duration_max_ms <= stats.duration_total_ms);
    assert_eq!(stats.duration_total_ms / stats.completed.max(1), 0);
    server.record_request_failure(false, false);
    assert_eq!(server.stats().failed, 1);
    server.record_connection_error(true);
    server.record_connection_error(false);
    assert_eq!(server.stats().timed_out, 1);
    assert_eq!(server.stats().failed, 2);
}

#[test]
fn server_stats_snapshot_supports_concurrent_reads() {
    let server = std::sync::Arc::new(std::sync::Mutex::new(ServerState::new()));
    let readers = (0..8)
        .map(|_| {
            let server = std::sync::Arc::clone(&server);
            std::thread::spawn(move || {
                for _ in 0..100 {
                    let snapshot = server.lock().expect("server lock").stats();
                    assert!(snapshot.active <= snapshot.accepted);
                    assert!(
                        snapshot.duration_max_ms <= snapshot.duration_total_ms
                            || snapshot.duration_total_ms == 0
                    );
                }
            })
        })
        .collect::<Vec<_>>();
    for reader in readers {
        reader.join().expect("stats reader");
    }
}
#[test]
fn canonicalizes_once_and_preserves_query() {
    assert_eq!(canonical_target("/a%20b//x?q=%2F").unwrap().path, "/a b//x");
    assert_eq!(canonical_target("/a%20b//x?q=%2F").unwrap().query, "q=%2F");
}
#[test]
fn rejects_ambiguous_targets() {
    for target in [
        "/a%2Fb", "/../x", "/a%ZZ", "/a\\b", "/a\n", "/a%00", "/a%7F",
    ] {
        assert!(canonical_target(target).is_err());
    }
    assert!(canonical_target(&format!("/{}", "x".repeat(16 * 1024))).is_err());
    assert!(query_values(&format!("x={}", "y".repeat(16 * 1024)), "x").is_err());
}
#[test]
fn literals_outrank_parameters_and_registration_breaks_ties() {
    let routes = vec![
        Route {
            method: "GET".into(),
            pattern: "/x/:id".into(),
            order: 0,
        },
        Route {
            method: "GET".into(),
            pattern: "/x/new".into(),
            order: 1,
        },
    ];
    let (route, params) = select_route(&routes, "GET", "/x/new").unwrap();
    assert_eq!(route.pattern, "/x/new");
    assert!(params.is_empty());
    assert!(select_route(&routes, "GET", "/x/").is_none());
}
#[test]
fn response_cannot_change_after_commit() {
    let mut response = super::Response::new();
    response.set_status(201).unwrap();
    response.set_header("Content-Type", "text/plain").unwrap();
    response.write("ok").unwrap();
    response.commit().unwrap();
    assert!(response.is_committed());
    assert!(response.write("!").is_err());
    assert!(response.set_status(500).is_err());
    assert_eq!(response.body, "ok");
    response.close();
    response.close();
    assert!(response.set_header("X-After", "close").is_err());
}

#[test]
fn head_finishes_without_emitting_body() {
    let mut response = super::Response::new();
    response.write("hidden").unwrap();
    response.finish_for_method("HEAD").unwrap();
    assert!(response.is_committed());
    assert!(response.body.is_empty());
}

#[test]
fn allowed_methods_are_unique_and_sorted() {
    let routes = vec![
        Route {
            method: "POST".into(),
            pattern: "/x/:id".into(),
            order: 0,
        },
        Route {
            method: "GET".into(),
            pattern: "/x/:id".into(),
            order: 1,
        },
        Route {
            method: "GET".into(),
            pattern: "/x/:id".into(),
            order: 2,
        },
    ];
    assert_eq!(allowed_methods(&routes, "/x/7"), vec!["GET", "POST"]);
}

#[test]
fn route_patterns_reject_duplicate_or_malformed_parameters() {
    assert!(super::valid_route_pattern("/users/:id/posts/:post_id"));
    assert!(!super::valid_route_pattern("/users/:id/:id"));
    assert!(!super::valid_route_pattern("users/:id"));
    assert!(!super::valid_route_pattern("/users/:bad-name"));
    assert!(!super::valid_route_pattern("/users/%20name"));
}

#[test]
fn invalid_route_methods_do_not_match_or_pollute_allowed_methods() {
    let routes = vec![
        Route {
            method: "GET".into(),
            pattern: "/x".into(),
            order: 0,
        },
        Route {
            method: "bad method".into(),
            pattern: "/x".into(),
            order: 1,
        },
    ];
    assert!(select_route(&routes, "bad method", "/x").is_none());
    assert_eq!(allowed_methods(&routes, "/x"), vec!["GET"]);
}

#[test]
fn server_lifecycle_bounds_queue_and_cleanup() {
    let mut server = ServerState::new();
    server.add_route("GET".into(), "/health".into()).unwrap();
    server.start().unwrap();
    for _ in 0..128 {
        server.begin_request().unwrap();
    }
    assert_eq!(server.begin_request(), Err("server request queue is full"));
    server.finish_request();
    server.begin_request().unwrap();
    server.stop(1000).unwrap();
    assert_eq!(
        server.begin_request(),
        Err("server is not accepting requests")
    );
    server.close(1000).unwrap();
    assert_eq!(server.routes().len(), 1);
}

#[test]
fn server_admission_bounds_connections_before_worker_spawn() {
    let mut server = ServerState::new();
    server.start().unwrap();
    for _ in 0..bn_limits::web_limits().active_connections {
        server.admit_connection().unwrap();
    }
    assert_eq!(
        server.admit_connection(),
        Err("server connection limit reached")
    );
    server.release_connection();
    server.admit_connection().unwrap();
}

#[test]
fn server_admission_rejects_n_plus_one_with_bounded_pool() {
    let mut server = ServerState::new();
    server
        .start_with_options(ServerOptions {
            active_connections: 2,
            worker_count: 1,
            pending_work: 1,
            ..ServerOptions::default()
        })
        .unwrap();
    server.install_worker_pool().unwrap();
    server.admit_connection().unwrap();
    server.admit_connection().unwrap();
    assert_eq!(
        server.admit_connection(),
        Err("server connection limit reached")
    );
    assert_eq!(server.tracked_worker_count(), 1);
    server.begin_stop(1000).unwrap();
    server.release_connection();
    server.release_connection();
    while !server.workers_finished() {
        std::thread::yield_now();
    }
}

#[test]
fn server_worker_capacity_is_checked_before_spawn() {
    let mut server = ServerState::new();
    let options = ServerOptions {
        worker_count: 1,
        ..ServerOptions::default()
    };
    server.start_with_options(options).unwrap();
    let worker = std::thread::spawn(|| std::thread::sleep(std::time::Duration::from_millis(20)));
    server.track_connection_worker(worker);
    assert!(!server.worker_capacity_available());
}

#[test]
fn server_worker_pool_has_fixed_workers_and_bounded_queue() {
    let mut server = ServerState::new();
    server
        .start_with_options(ServerOptions {
            worker_count: 1,
            pending_work: 1,
            ..ServerOptions::default()
        })
        .unwrap();
    server.install_worker_pool().unwrap();
    assert_eq!(server.tracked_worker_count(), 1);

    let (started_sender, started_receiver) = std::sync::mpsc::channel();
    let (release_sender, release_receiver) = std::sync::mpsc::channel();
    server
        .submit_connection_work(Box::new(move || {
            started_sender.send(()).unwrap();
            release_receiver.recv().unwrap();
        }))
        .unwrap();
    started_receiver.recv().unwrap();
    server.submit_connection_work(Box::new(|| {})).unwrap();
    assert_eq!(
        server.submit_connection_work(Box::new(|| {})),
        Err("server worker queue is full")
    );

    server.begin_stop(1000).unwrap();
    release_sender.send(()).unwrap();
    while !server.workers_finished() {
        std::thread::yield_now();
    }
}

/// Without a queue, one handler runs at a time; `Stop` closes the gate so
/// the requests still waiting answer 503.
#[test]
fn the_serial_gate_admits_one_handler_and_closes_on_stop() {
    let mut server = ServerState::new();
    server.start().unwrap();
    server.install_worker_pool().unwrap();
    let gate = server.serial_gate();
    let turn = gate.try_acquire().expect("first handler turn");
    assert!(gate.try_acquire().is_err(), "a second handler waits");
    drop(turn);
    drop(gate.try_acquire().expect("the turn is reusable"));
    server.begin_stop(1000).unwrap();
    assert!(gate.is_closed());
    while !server.workers_finished() {
        std::thread::yield_now();
    }
}

#[test]
fn stop_does_not_claim_success_with_an_active_handler() {
    let mut server = ServerState::new();
    server.start().unwrap();
    server.begin_handler_task();
    server.begin_stop(1_000).unwrap();
    assert_eq!(
        server.finish_stop(),
        Err(super::server::StopPending::Handlers)
    );
    server.finish_handler_task();
    server.finish_stop().expect("handler drain completed");
}

#[test]
fn server_stop_does_not_claim_success_before_connections_drain() {
    let mut server = ServerState::new();
    server.start().unwrap();
    server.admit_connection().unwrap();

    assert_eq!(
        server.stop(1000),
        Err(crate::web_error::WebFailure::WorkerDrainTimeout)
    );
    assert_eq!(server.active_connections(), 1);
    assert_eq!(
        server.close(1000),
        Err(crate::web_error::WebFailure::WorkerDrainTimeout)
    );

    server.release_connection();
    server.stop(1000).unwrap();
    server.close(1000).unwrap();
}

include!("tests_part2.rs");
