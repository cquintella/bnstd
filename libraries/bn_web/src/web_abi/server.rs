// ---- Server C ABI --------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_create(_ctx: *const bn_ctx) -> u64 {
    let handle = alloc_handle();
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    guard.servers.insert(
        handle,
        ServerEntry {
            state: Arc::new(Mutex::new(crate::web::ServerState::new())),
            filters: Vec::new(),
            routes: Vec::new(),
        },
    );
    handle
}

fn add_filter_impl(
    ctx: *const bn_ctx,
    handle: u64,
    handler: CallbackHandler,
) -> i32 {
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(entry) = guard.servers.get_mut(&handle) else {
        return record_failure(
           ctx,
            "Server.AddFilter",
            &WebFailure::Closed("server closed".into()),
        );
    };
    if entry.filters.len() >= 64 {
        return record_failure(ctx, "Server.AddFilter", &WebFailure::FilterLimitExceeded);
    }
    entry.filters.push(handler);
    BN_WEB_OK
}

pub(crate) fn add_filter_callback(
    ctx: *const bn_ctx,
    handle: u64,
    cb: bn_abi::callback::BnCallback,
) -> i32 {
    add_filter_impl(
        ctx,
        handle,
        CallbackHandler::Interpreted(Arc::new(InterpretedCallback(cb))),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_add_filter(
   ctx: *const bn_ctx,
    handle: u64,
    filter_fn: extern "C" fn(u64, u64),
) -> i32 {
    add_filter_impl(ctx, handle, CallbackHandler::Native(filter_fn))
}

fn route_impl(
    ctx: *const bn_ctx,
    handle: u64,
    method: *const c_char,
    pattern: *const c_char,
    handler: CallbackHandler,
) -> i32 {
    let (Some(method_str), Some(pattern_str)) = (string_text(method), string_text(pattern)) else {
        return record_failure(
           ctx,
            "Server.Route",
            &WebFailure::InvalidArgument("invalid method or pattern".into()),
        );
    };
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(entry) = guard.servers.get_mut(&handle) else {
        return record_failure(
           ctx,
            "Server.Route",
            &WebFailure::Closed("server closed".into()),
        );
    };
    let mut state = entry
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match state.add_route(method_str.clone(), pattern_str.clone()) {
        Ok(()) => {
            entry.routes.push((method_str, pattern_str, handler));
            BN_WEB_OK
        }
        Err(err) => record_failure(ctx, "Server.Route", &err),
    }
}

pub(crate) fn route_callback(
    ctx: *const bn_ctx,
    handle: u64,
    method: *const c_char,
    pattern: *const c_char,
    cb: bn_abi::callback::BnCallback,
) -> i32 {
    route_impl(
        ctx,
        handle,
        method,
        pattern,
        CallbackHandler::Interpreted(Arc::new(InterpretedCallback(cb))),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_route(
   ctx: *const bn_ctx,
    handle: u64,
    method: *const c_char,
    pattern: *const c_char,
    handler_fn: extern "C" fn(u64, u64),
) -> i32 {
    route_impl(ctx, handle, method, pattern, CallbackHandler::Native(handler_fn))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_static(
   ctx: *const bn_ctx,
    handle: u64,
    prefix: *const c_char,
    directory: *const c_char,
) -> i32 {
    let (Some(prefix_str), Some(dir_str)) = (string_text(prefix), string_text(directory)) else {
        return record_failure(
           ctx,
            "Server.Static",
            &WebFailure::InvalidArgument("invalid prefix or directory".into()),
        );
    };
    let wrapper = table();
    let guard = wrapper.lock_table();
    let Some(entry) = guard.servers.get(&handle) else {
        return record_failure(ctx, "Server.Static", &WebFailure::Closed("server closed".into()));
    };
    let mut state = entry
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match state.add_static(&prefix_str, &dir_str) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Server.Static", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_use_sessions(
   ctx: *const bn_ctx,
    handle: u64,
    capacity: i64,
    idle_ms: i64,
) -> i32 {
    let wrapper = table();
    let guard = wrapper.lock_table();
    let Some(entry) = guard.servers.get(&handle) else {
        return record_failure(
           ctx,
            "Server.UseSessions",
            &WebFailure::Closed("server closed".into()),
        );
    };
    let mut state = entry
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match state.use_sessions(i128::from(capacity), i128::from(idle_ms)) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Server.UseSessions", &err),
    }
}

#[allow(clippy::too_many_lines)]
fn start_server_internal(
    ctx: *const bn_ctx,
    handle: u64,
    addr_ptr: *const c_char,
    port: i32,
    tls_handle: Option<u64>,
    options_handle: Option<u64>,
    operation: &str,
) -> i32 {
    let (filters, routes, state_arc, tls_config, options) = {
        let wrapper = table();
        let guard = wrapper.lock_table();
        let Some(entry) = guard.servers.get(&handle) else {
            return record_failure(ctx, operation, &WebFailure::Closed("server closed".into()));
        };
        let options = if let Some(opt_h) = options_handle {
            match guard.server_options.get(&opt_h) {
                Some(opts) => opts.clone(),
                None => {
                    return record_failure(
                        ctx,
                        operation,
                        &WebFailure::InvalidArgument(
                            crate::catalog::text("server.options_not_live").into(),
                        ),
                    );
                }
            }
        } else {
            crate::web::ServerOptions::default()
        };
        let tls_config = if let Some(tls_h) = tls_handle {
            match guard.tls_configs.get(&tls_h) {
                Some(cfg) => Some(Arc::clone(cfg)),
                None => {
                    return record_failure(
                        ctx,
                        operation,
                        &WebFailure::InvalidArgument(
                            crate::catalog::text("server.tls_config_not_live").into(),
                        ),
                    );
                }
            }
        } else {
            None
        };
        (
            entry.filters.clone(),
            entry.routes.clone(),
            Arc::clone(&entry.state),
            tls_config,
            options,
        )
    };

    if let Err(message) = options.validate() {
        return record_failure(ctx, operation, &message);
    }

    let Some(address_text) = string_text(addr_ptr) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument(crate::catalog::text("server.invalid_address").into()),
        );
    };
    let Ok(address) = bn_core_net::Address::parse(&address_text) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument(crate::catalog::text("server.invalid_address").into()),
        );
    };
    let Ok(port_u16) = u16::try_from(port) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument(crate::catalog::text("server.port_out_of_range").into()),
        );
    };
    let endpoint = bn_core_net::Endpoint::new(address, port_u16);

    let listener = match bn_core_net::TcpListener::bind_with_backlog(endpoint, options.backlog) {
        Ok(listener) => listener,
        Err(error) => {
            return record_failure(ctx, operation, &crate::web_error::listen_failure(&error));
        }
    };

    {
        let mut state = state_arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(message) = state.start_with_options(options) {
            return record_failure(ctx, operation, &message);
        }
        if let Err(message) = state.install_worker_pool() {
            return record_failure(ctx, operation, &message);
        }
    }

    let handler_state = Arc::clone(&state_arc);
    let request_handler: crate::http::Handler = Arc::new(move |req, resp| {
        let req_handle = alloc_handle();
        let resp_handle = alloc_handle();
        {
            let wrapper = table();
            let mut guard = wrapper.lock_table();
            guard.requests.insert(req_handle, req.clone());
            guard.responses.insert(resp_handle, resp.clone());
        }

        for filter in &filters {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = filter.call(req_handle, resp_handle);
            }));
            let committed = {
                let wrapper = table();
                let guard = wrapper.lock_table();
                guard
                    .responses
                    .get(&resp_handle)
                    .is_some_and(crate::web::Response::is_committed)
            };
            if committed {
                break;
            }
        }

        let is_committed = {
            let wrapper = table();
            let guard = wrapper.lock_table();
            guard
                .responses
                .get(&resp_handle)
                .is_some_and(crate::web::Response::is_committed)
        };

        if !is_committed {
            let matched_pattern = {
                let state = handler_state.lock().ok();
                state.and_then(|s| s.matched_route_pattern(&req.method, &req.target.path))
            };
            if let Some(pattern) = matched_pattern {
                let handler_fn = routes
                    .iter()
                    .find(|(m, p, _)| m == &req.method && p == &pattern)
                    .map(|(_, _, f)| f.clone());
                if let Some(handler_fn) = handler_fn {
                    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        handler_fn.call(req_handle, resp_handle)
                    }))
                    .unwrap_or(false);
                    if !ok {
                        let wrapper = table();
                        let mut guard = wrapper.lock_table();
                        if let Some(r) = guard.responses.get_mut(&resp_handle) {
                            let _ = r.set_status(500);
                        }
                    }
                } else {
                    let wrapper = table();
                    let mut guard = wrapper.lock_table();
                    if let Some(r) = guard.responses.get_mut(&resp_handle) {
                        let _ = r.set_status(404);
                    }
                }
            }
        }

        let wrapper = table();
        let mut guard = wrapper.lock_table();
        if let Some(modified_resp) = guard.responses.remove(&resp_handle) {
            *resp = modified_resp;
        }
        guard.requests.remove(&req_handle);
        guard.values.remove(&req_handle);
        guard.values.remove(&resp_handle);

        Ok(())
    });

    if let Err(message) =
        crate::web::spawn_listener_thread(&state_arc, listener, request_handler, tls_config)
    {
        return record_failure(ctx, operation, &message);
    }

    BN_WEB_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_start(
   ctx: *const bn_ctx,
    handle: u64,
    addr_ptr: *const c_char,
    port: i32,
) -> i32 {
    start_server_internal(ctx, handle, addr_ptr, port, None, None, "Server.Start")
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_start_with_options(
   ctx: *const bn_ctx,
    handle: u64,
    addr_ptr: *const c_char,
    port: i32,
    options_handle: u64,
) -> i32 {
    start_server_internal(
        ctx,
        handle,
        addr_ptr,
        port,
        None,
        Some(options_handle),
        "Server.StartWithOptions",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_start_tls(
   ctx: *const bn_ctx,
    handle: u64,
    addr_ptr: *const c_char,
    port: i32,
    tls_handle: u64,
) -> i32 {
    start_server_internal(
        ctx,
        handle,
        addr_ptr,
        port,
        Some(tls_handle),
        None,
        "Server.StartTLS",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_start_tls_with_options(
   ctx: *const bn_ctx,
    handle: u64,
    addr_ptr: *const c_char,
    port: i32,
    tls_handle: u64,
    options_handle: u64,
) -> i32 {
    start_server_internal(
        ctx,
        handle,
        addr_ptr,
        port,
        Some(tls_handle),
        Some(options_handle),
        "Server.StartTLSWithOptions",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_dispatch(
   ctx: *const bn_ctx,
    handle: u64,
    req_handle: u64,
    resp_handle: u64,
) -> i32 {
    let wrapper = table();
    let (filters, routes, state_arc) = {
        let guard = wrapper.lock_table();
        let Some(entry) = guard.servers.get(&handle) else {
            return record_failure(
                ctx,
                "Server.Dispatch",
                &WebFailure::Closed("server closed".into()),
            );
        };
        (
            entry.filters.clone(),
            entry.routes.clone(),
            std::sync::Arc::clone(&entry.state),
        )
    };

    let (method, target) = {
        let guard = wrapper.lock_table();
        let Some(req) = guard.requests.get(&req_handle) else {
            return record_failure(
                ctx,
                "Server.Dispatch",
                &WebFailure::Closed("request closed".into()),
            );
        };
        (req.method.clone(), req.target.path.clone())
    };

    // Dispatch via state to check acceptance and match route
    let matched = {
        let mut state = state_arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut res = None;
        if state
            .dispatch(&method, &target, |outcome| {
                res = Some(match outcome {
                    crate::web::RouteOutcome::Matched(route, found) => {
                        Ok((route.pattern().to_owned(), found))
                    }
                    crate::web::RouteOutcome::MethodNotAllowed(_) => Err(405),
                    crate::web::RouteOutcome::NotFound => Err(404),
                });
            })
            .is_err()
        {
            return record_failure(ctx, "Server.Dispatch", &WebFailure::ServerNotAccepting);
        }
        res.unwrap_or(Err(500))
    };

    let (pattern, params) = match matched {
        Ok((pat, p)) => (pat, p),
        Err(code) => {
            let status = if matches!(code, 404 | 405) { code } else { 500 };
            let mut guard = wrapper.lock_table();
            if let Some(resp) = guard.responses.get_mut(&resp_handle) {
                let _ = resp.set_status(status);
            }
            return BN_WEB_OK;
        }
    };

    // Store params on request
    {
        let mut guard = wrapper.lock_table();
        if let Some(req) = guard.requests.get_mut(&req_handle) {
            req.params = crate::web::sorted_params(&params);
        }
    }

    // Execute filters under bn_core_copy::run and catch_unwind
    // Execute filters under catch_unwind
    for filter in filters {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = filter.call(req_handle, resp_handle);
        }));
    }

    // Find and execute route handler
    let handler = routes
        .iter()
        .find(|(m, p, _)| m == &method && p == &pattern)
        .map(|(_, _, f)| f.clone());
    if let Some(handler_fn) = handler {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            handler_fn.call(req_handle, resp_handle)
        }))
        .unwrap_or(false);
        if !ok {
            let mut guard = wrapper.lock_table();
            if let Some(resp) = guard.responses.get_mut(&resp_handle) {
                let _ = resp.set_status(500);
            }
        }
    } else {
        let mut guard = wrapper.lock_table();
        if let Some(resp) = guard.responses.get_mut(&resp_handle) {
            let _ = resp.set_status(404);
        }
    }

    BN_WEB_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_stop(
   ctx: *const bn_ctx,
    handle: u64,
    timeout_ms: i64,
) -> i32 {
    let wrapper = table();
    let state_arc = {
        let guard = wrapper.lock_table();
        let Some(entry) = guard.servers.get(&handle) else {
            return record_failure(ctx, "Server.Stop", &WebFailure::Closed("server closed".into()));
        };
        std::sync::Arc::clone(&entry.state)
    };
    match crate::web::drain_server(&state_arc, i128::from(timeout_ms), false) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Server.Stop", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_close(
   ctx: *const bn_ctx,
    handle: u64,
    timeout_ms: i64,
) -> i32 {
    let wrapper = table();
    let state_arc = {
        let guard = wrapper.lock_table();
        let Some(entry) = guard.servers.get(&handle) else {
            return record_failure(ctx, "Server.Close", &WebFailure::Closed("server closed".into()));
        };
        std::sync::Arc::clone(&entry.state)
    };
    match crate::web::drain_server(&state_arc, i128::from(timeout_ms), true) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Server.Close", &err),
    }
}

// ---- ServerOptions C ABI -------------------------------------------------

/// The options the eighteen values give, each negative value read as 0.
/// No bound admits 0 (`ServerOptions::validate`), so a negative value stays
/// outside the bounds and is reported wherever the options are checked:
/// `ServerOptions.New` and `Server.Start*WithOptions` (bnweb.md, "Server
/// options").
fn stored_server_options(
    active_connections: i64,
    backlog: i64,
    pending_work: i64,
    worker_count: i64,
    max_header_bytes: i64,
    max_header_fields: i64,
    max_target_bytes: i64,
    max_body_bytes: i64,
    tls_handshake_ms: i64,
    header_read_ms: i64,
    body_read_ms: i64,
    idle_keep_alive_ms: i64,
    connection_total_ms: i64,
    stop_drain_ms: i64,
    rate_limit_burst: i64,
    rate_limit_refill_per_second: i64,
    rate_limit_key_capacity: i64,
    trusted_proxy: i32,
) -> crate::web::ServerOptions {
    crate::web::ServerOptions::from_declared(
        &[
            active_connections,
            backlog,
            pending_work,
            worker_count,
            max_header_bytes,
            max_header_fields,
            max_target_bytes,
            max_body_bytes,
            tls_handshake_ms,
            header_read_ms,
            body_read_ms,
            idle_keep_alive_ms,
            connection_total_ms,
            stop_drain_ms,
            rate_limit_burst,
            rate_limit_refill_per_second,
            rate_limit_key_capacity,
        ],
        trusted_proxy != BN_FALSE,
    )
}

/// A live handle for `options`.
fn server_options_handle(options: crate::web::ServerOptions) -> u64 {
    let handle = alloc_handle();
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    guard.server_options.insert(handle, options);
    handle
}

/// `NEW ServerOptions(...)`: stores the values and cannot fail; they are
/// checked by `ServerOptions.New` and `Server.Start*WithOptions`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_options_store(
    _ctx: *const bn_ctx,
    active_connections: i64,
    backlog: i64,
    pending_work: i64,
    worker_count: i64,
    max_header_bytes: i64,
    max_header_fields: i64,
    max_target_bytes: i64,
    max_body_bytes: i64,
    tls_handshake_ms: i64,
    header_read_ms: i64,
    body_read_ms: i64,
    idle_keep_alive_ms: i64,
    connection_total_ms: i64,
    stop_drain_ms: i64,
    rate_limit_burst: i64,
    rate_limit_refill_per_second: i64,
    rate_limit_key_capacity: i64,
    trusted_proxy: i32,
) -> u64 {
    server_options_handle(stored_server_options(
        active_connections,
        backlog,
        pending_work,
        worker_count,
        max_header_bytes,
        max_header_fields,
        max_target_bytes,
        max_body_bytes,
        tls_handshake_ms,
        header_read_ms,
        body_read_ms,
        idle_keep_alive_ms,
        connection_total_ms,
        stop_drain_ms,
        rate_limit_burst,
        rate_limit_refill_per_second,
        rate_limit_key_capacity,
        trusted_proxy,
    ))
}

/// `ServerOptions.New(...)`: the options when every value is inside the
/// bounds of the build, otherwise `Web.INVALID_ARGUMENT`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_options_new(
   ctx: *const bn_ctx,
    active_connections: i64,
    backlog: i64,
    pending_work: i64,
    worker_count: i64,
    max_header_bytes: i64,
    max_header_fields: i64,
    max_target_bytes: i64,
    max_body_bytes: i64,
    tls_handshake_ms: i64,
    header_read_ms: i64,
    body_read_ms: i64,
    idle_keep_alive_ms: i64,
    connection_total_ms: i64,
    stop_drain_ms: i64,
    rate_limit_burst: i64,
    rate_limit_refill_per_second: i64,
    rate_limit_key_capacity: i64,
    trusted_proxy: i32,
    out_handle: *mut u64,
) -> i32 {
    let options = stored_server_options(
        active_connections,
        backlog,
        pending_work,
        worker_count,
        max_header_bytes,
        max_header_fields,
        max_target_bytes,
        max_body_bytes,
        tls_handshake_ms,
        header_read_ms,
        body_read_ms,
        idle_keep_alive_ms,
        connection_total_ms,
        stop_drain_ms,
        rate_limit_burst,
        rate_limit_refill_per_second,
        rate_limit_key_capacity,
        trusted_proxy,
    );
    if let Err(err) = options.validate() {
        return record_failure(ctx, "ServerOptions.New", &err);
    }
    let handle = server_options_handle(options);
    if !out_handle.is_null() {
        // SAFETY: checked non-null; the C ABI precondition of every export is that a non-null out-parameter points at a writable slot of its type.
        unsafe { *out_handle = handle };
    }
    BN_WEB_OK
}

// ---- TLSConfig C ABI -----------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_from_pem(
   ctx: *const bn_ctx,
    cert_pem: *const c_char,
    key_pem: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    let (Some(cert), Some(key)) = (string_text(cert_pem), string_text(key_pem)) else {
        return record_failure(
           ctx,
            "TLSConfig.FromPEM",
            &WebFailure::InvalidArgument("invalid cert or key".into()),
        );
    };
    match crate::tls::server_config_from_pem(&cert, &key) {
        Ok(config) => {
            let handle = alloc_handle();
            let wrapper = table();
            let mut guard = wrapper.lock_table();
            guard.tls_configs.insert(handle, Arc::new(config));
            if !out_handle.is_null() {
                // SAFETY: checked non-null; the C ABI precondition of every export is that a non-null out-parameter points at a writable slot of its type.
                unsafe { *out_handle = handle };
            }
            BN_WEB_OK
        }
        Err(err) => record_failure(ctx, "TLSConfig.FromPEM", &err),
    }
}
