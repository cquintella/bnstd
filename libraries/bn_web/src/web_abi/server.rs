// ---- Server C ABI --------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            SERVER_ARC_CLASS,
            ServerEntry {
                state: Arc::new(Mutex::new(crate::web::ServerState::new())),
                filters: Vec::new(),
                routes: Vec::new(),
            },
            bn_web_server_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_add_filter(
    ctx: *const bn_ctx,
    handle: u64,
    task: Option<BnCallbackFn>,
    cb_ctx: *mut c_void,
    drop_context: BnCallbackDropFn,
    _arguments: *const BnCallbackValue,
    _argument_count: u32,
) -> i32 {
    guarded(|| {
        let handler = CallbackHandler::from_parts(task, cb_ctx, drop_context);
        let Some(res) = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            if entry.filters.len() >= 64 {
                return Err(WebFailure::FilterLimitExceeded);
            }
            entry.filters.push(handler);
            Ok(())
        }) else {
            return record_failure(
                ctx,
                "Server.AddFilter",
                &WebFailure::Closed("server closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Server.AddFilter", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_route(
    ctx: *const bn_ctx,
    handle: u64,
    method: *const c_char,
    pattern: *const c_char,
    task: Option<BnCallbackFn>,
    cb_ctx: *mut c_void,
    drop_context: BnCallbackDropFn,
    _arguments: *const BnCallbackValue,
    _argument_count: u32,
) -> i32 {
    guarded(|| {
        let handler = CallbackHandler::from_parts(task, cb_ctx, drop_context);
        let (Some(method_str), Some(pattern_str)) =
            (string_text(ctx, method), string_text(ctx, pattern))
        else {
            return record_failure(
                ctx,
                "Server.Route",
                &WebFailure::InvalidArgument("invalid method or pattern".into()),
            );
        };
        let Some(res) = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            let mut state = entry
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match state.add_route(method_str.clone(), pattern_str.clone()) {
                Ok(()) => {
                    entry.routes.push((method_str, pattern_str, handler));
                    Ok(())
                }
                Err(err) => Err(err),
            }
        }) else {
            return record_failure(
                ctx,
                "Server.Route",
                &WebFailure::Closed("server closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Server.Route", &err),
        }
    })
}

pub(super) fn allows_filesystem(ctx: *const bn_ctx) -> bool {
    with_ctx(ctx, |c| c.is_some_and(|c| host_allows(c, c"FileSystem")))
}

fn apply_static_outcome(
    outcome: crate::web::StaticServeOutcome,
    response: &mut crate::web::Response,
) {
    match outcome {
        crate::web::StaticServeOutcome::Ok {
            status,
            content_type,
            content_length,
            etag,
            last_modified,
            body,
        } => {
            let _ = response.set_status(status);
            let _ = response.set_header("Content-Type", content_type);
            let _ = response.set_header("Content-Length", &content_length.to_string());
            let _ = response.set_header("ETag", &etag);
            let _ = response.set_header("Last-Modified", &last_modified);
            let body_str = String::from_utf8(body)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            let _ = response.write(&body_str);
        }
        crate::web::StaticServeOutcome::NotModified {
            etag,
            last_modified,
        } => {
            let _ = response.set_status(304);
            let _ = response.set_header("ETag", &etag);
            let _ = response.set_header("Last-Modified", &last_modified);
        }
        crate::web::StaticServeOutcome::MethodNotAllowed => {
            let _ = response.set_status(405);
            let _ = response.set_header("Allow", "GET, HEAD");
        }
        crate::web::StaticServeOutcome::BadRequest(_) => {
            let _ = response.set_status(400);
        }
        crate::web::StaticServeOutcome::PayloadTooLarge => {
            let _ = response.set_status(413);
        }
        crate::web::StaticServeOutcome::NotFound => {
            let _ = response.set_status(404);
        }
        crate::web::StaticServeOutcome::Forbidden => {
            let _ = response.set_status(403);
        }
        crate::web::StaticServeOutcome::InternalError(_) => {
            let _ = response.set_status(500);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_static(
    ctx: *const bn_ctx,
    handle: u64,
    prefix: *const c_char,
    directory: *const c_char,
) -> i32 {
    guarded(|| {
        if !allows_filesystem(ctx) {
            return record_failure(
                ctx,
                "Server.Static",
                &WebFailure::Unavailable(crate::catalog::text("server.filesystem_required").into()),
            );
        }
        let (Some(prefix_str), Some(dir_str)) =
            (string_text(ctx, prefix), string_text(ctx, directory))
        else {
            return record_failure(
                ctx,
                "Server.Static",
                &WebFailure::InvalidArgument("invalid prefix or directory".into()),
            );
        };
        if let Err(err) = with_ctx(ctx, |c| {
            let Some(c) = c else {
                return Err(WebFailure::Unavailable(
                    crate::catalog::text("server.filesystem_required").into(),
                ));
            };
            bn_provider_abi::host_file::authorize_path(c, &dir_str, false).map_err(|_| {
                WebFailure::Unavailable(crate::catalog::text("server.filesystem_required").into())
            })
        }) {
            return record_failure(ctx, "Server.Static", &err);
        }
        let saved_host = capture_static_host_table(ctx);
        let authorized_root = std::fs::canonicalize(&dir_str).ok();
        let Some(res) = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            let mut state = entry
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let add_res = state.add_static(&prefix_str, &dir_str);
            if add_res.is_ok() {
                if let Some(host) = saved_host {
                    state.set_static_opener(Arc::new(HostTableStaticOpener(host)));
                } else if let Some(root) = authorized_root {
                    state.set_static_opener(Arc::new(AuthorizedRootOpener {
                        canonical_root: root,
                    }));
                }
            }
            add_res
        }) else {
            return record_failure(
                ctx,
                "Server.Static",
                &WebFailure::Closed("server closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Server.Static", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_use_sessions(
    ctx: *const bn_ctx,
    handle: u64,
    capacity: i32,
    idle_ms: i32,
) -> i32 {
    guarded(|| {
        let Some(res) = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            let mut state = entry
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.use_sessions(i128::from(capacity), i128::from(idle_ms))
        }) else {
            return record_failure(
                ctx,
                "Server.UseSessions",
                &WebFailure::Closed("server closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Server.UseSessions", &err),
        }
    })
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
    let saved_host = capture_static_host_table(ctx);
    let Some((filters, routes, state_arc)) =
        with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            (
                entry.filters.clone(),
                entry.routes.clone(),
                Arc::clone(&entry.state),
            )
        })
    else {
        return record_failure(ctx, operation, &WebFailure::Closed("server closed".into()));
    };
    let options = if let Some(opt_h) = options_handle {
        let Some(opts) = with_arc::<crate::web::ServerOptions, _>(
            ctx,
            opt_h,
            SERVER_OPTIONS_ARC_CLASS,
            |opts| opts.clone(),
        ) else {
            return record_failure(
                ctx,
                operation,
                &WebFailure::InvalidArgument(
                    crate::catalog::text("server.options_not_live").into(),
                ),
            );
        };
        opts
    } else {
        crate::web::ServerOptions::default()
    };
    let tls_config = if let Some(tls_h) = tls_handle {
        let Some(cfg) = with_arc::<Arc<rustls::ServerConfig>, _>(
            ctx,
            tls_h,
            TLS_CONFIG_ARC_CLASS,
            |cfg| Arc::clone(cfg),
        ) else {
            return record_failure(
                ctx,
                operation,
                &WebFailure::InvalidArgument(
                    crate::catalog::text("server.tls_config_not_live").into(),
                ),
            );
        };
        Some(cfg)
    } else {
        None
    };

    if let Err(message) = options.validate() {
        return record_failure(ctx, operation, &message);
    }

    let Some(address_text) = string_text(ctx, addr_ptr) else {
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
        let worker_ctx_storage = saved_host.map(SendHostTable::make_ctx);
        let worker_ctx: *const bn_ctx = worker_ctx_storage
            .as_ref()
            .map_or(std::ptr::null(), std::ptr::from_ref);
        let (req_handle, resp_handle) = if worker_ctx.is_null() {
            (
                insert_worker_request(req.clone()),
                insert_worker_response(resp.clone()),
            )
        } else {
            (
                arc_register(
                    worker_ctx,
                    REQUEST_ARC_CLASS,
                    req.clone(),
                    bn_web_request_destroy,
                ),
                arc_register(
                    worker_ctx,
                    RESPONSE_ARC_CLASS,
                    resp.clone(),
                    bn_web_response_destroy,
                ),
            )
        };

        let mut filter_failed = false;
        for filter in &filters {
            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                filter.call(worker_ctx, req_handle, resp_handle)
            }))
            .unwrap_or(false);
            if !ok {
                filter_failed = true;
                let _ = with_response(worker_ctx, resp_handle, |r| {
                    if !r.is_committed() {
                        let _ = r.set_status(500);
                    }
                });
                break;
            }
            let committed = with_response(worker_ctx, resp_handle, |r| r.is_committed())
                .unwrap_or(false);
            if committed {
                break;
            }
        }

        let is_committed =
            with_response(worker_ctx, resp_handle, |r| r.is_committed()).unwrap_or(false);

        if !filter_failed && !is_committed {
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
                        handler_fn.call(worker_ctx, req_handle, resp_handle)
                    }))
                    .unwrap_or(false);
                    if !ok {
                        let _ = with_response(worker_ctx, resp_handle, |r| {
                            let _ = r.set_status(500);
                        });
                    }
                } else {
                    let _ = with_response(worker_ctx, resp_handle, |r| {
                        let _ = r.set_status(404);
                    });
                }
            }
        }

        if worker_ctx.is_null() {
            if let Some(modified_resp) = take_worker_response(resp_handle) {
                *resp = modified_resp;
            }
            remove_worker_request(req_handle);
        } else {
            if let Some(modified_resp) = with_response(worker_ctx, resp_handle, std::mem::take) {
                *resp = modified_resp;
            }
            arc_release_handle(worker_ctx, req_handle);
            arc_release_handle(worker_ctx, resp_handle);
        }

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
    guarded(|| start_server_internal(ctx, handle, addr_ptr, port, None, None, "Server.Start"))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_start_with_options(
    ctx: *const bn_ctx,
    handle: u64,
    addr_ptr: *const c_char,
    port: i32,
    options_handle: u64,
) -> i32 {
    guarded(|| {
        start_server_internal(
            ctx,
            handle,
            addr_ptr,
            port,
            None,
            Some(options_handle),
            "Server.StartWithOptions",
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_start_tls(
    ctx: *const bn_ctx,
    handle: u64,
    addr_ptr: *const c_char,
    port: i32,
    tls_handle: u64,
) -> i32 {
    guarded(|| {
        start_server_internal(
            ctx,
            handle,
            addr_ptr,
            port,
            Some(tls_handle),
            None,
            "Server.StartTLS",
        )
    })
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
    guarded(|| {
        start_server_internal(
            ctx,
            handle,
            addr_ptr,
            port,
            Some(tls_handle),
            Some(options_handle),
            "Server.StartTLSWithOptions",
        )
    })
}

fn invoke_dispatch_callback(
    ctx: *const bn_ctx,
    callback: &CallbackHandler,
    req_handle: u64,
    resp_handle: u64,
) -> bool {
    if capture_static_host_table(ctx).is_some() {
        return callback.call(ctx, req_handle, resp_handle);
    }
    let Some(req_clone) = with_request(ctx, req_handle, |r| r.clone()) else {
        return false;
    };
    let Some(resp_clone) = with_response(ctx, resp_handle, |r| r.clone()) else {
        return false;
    };
    let tmp_req = insert_worker_request(req_clone);
    let tmp_resp = insert_worker_response(resp_clone);
    let ok = callback.call(ctx, tmp_req, tmp_resp);
    if let Some(modified_resp) = take_worker_response(tmp_resp) {
        let _ = with_response(ctx, resp_handle, |r| {
            *r = modified_resp;
        });
    }
    remove_worker_request(tmp_req);
    ok
}

struct HostTableStaticOpener(SendHostTable);

impl crate::web::static_files::StaticFileOpener for HostTableStaticOpener {
    fn read_file(
        &self,
        path: &std::path::Path,
        max_bytes: usize,
    ) -> Result<crate::web::static_files::StaticFileContent, crate::web::static_files::StaticFileError>
    {
        let ctx = self.0.make_ctx();
        read_static_with_ctx(&ctx, path, max_bytes)
    }
}

/// Opener for live-server worker threads under `bni`, where the interpreter's
/// stack-bound `host_context` cannot cross threads. Constructed only after
/// `allows_filesystem` and `authorize_path(ctx, dir, false)` succeed, and
/// confined strictly to canonical regular files under `canonical_root`.
struct AuthorizedRootOpener {
    canonical_root: std::path::PathBuf,
}

impl crate::web::static_files::StaticFileOpener for AuthorizedRootOpener {
    fn read_file(
        &self,
        path: &std::path::Path,
        max_bytes: usize,
    ) -> Result<crate::web::static_files::StaticFileContent, crate::web::static_files::StaticFileError>
    {
        use crate::web::static_files::{StaticFileContent, StaticFileError};
        use std::io::Read as _;
        let canonical = match std::fs::canonicalize(path) {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(StaticFileError::NotFound);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(StaticFileError::Forbidden);
            }
            Err(e) => return Err(StaticFileError::Io(e.to_string())),
        };
        if !canonical.starts_with(&self.canonical_root) {
            return Err(StaticFileError::Forbidden);
        }
        let mut file = match std::fs::File::open(&canonical) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(StaticFileError::NotFound);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(StaticFileError::Forbidden);
            }
            Err(e) => return Err(StaticFileError::Io(e.to_string())),
        };
        let meta = file
            .metadata()
            .map_err(|e| StaticFileError::Io(e.to_string()))?;
        if !meta.is_file() {
            return Err(StaticFileError::NotFound);
        }
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 8192];
        loop {
            let n = file
                .read(&mut chunk)
                .map_err(|e| StaticFileError::Io(e.to_string()))?;
            if n == 0 {
                break;
            }
            if bytes.len().saturating_add(n) > max_bytes {
                return Err(StaticFileError::TooLarge);
            }
            bytes.extend_from_slice(&chunk[..n]);
        }
        Ok(StaticFileContent { bytes, mtime_secs })
    }
}

struct CtxStaticOpener<'a>(&'a bn_ctx);

// SAFETY: `CtxStaticOpener` is constructed and used exclusively on the calling
// thread inside `dispatch_unmatched` and never sent across threads.
unsafe impl Send for CtxStaticOpener<'_> {}
// SAFETY: same as `Send`.
unsafe impl Sync for CtxStaticOpener<'_> {}

impl crate::web::static_files::StaticFileOpener for CtxStaticOpener<'_> {
    fn read_file(
        &self,
        path: &std::path::Path,
        max_bytes: usize,
    ) -> Result<crate::web::static_files::StaticFileContent, crate::web::static_files::StaticFileError>
    {
        read_static_with_ctx(self.0, path, max_bytes)
    }
}

fn dispatch_unmatched(
    ctx: *const bn_ctx,
    state_arc: &Arc<Mutex<crate::web::ServerState>>,
    req_handle: u64,
    resp_handle: u64,
    method: &str,
    target: &str,
    code: u16,
) -> i32 {
    if code == 404 {
        let static_data = {
            let state = state_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state
                .match_static_mount(target)
                .map(|(m, sub)| (m.clone(), sub.to_owned(), state.static_opener()))
        };
        if let Some((mount, subpath, fallback_opener)) = static_data {
            let (inm, ims) = with_request(ctx, req_handle, |req| {
                let inm = req
                    .header("If-None-Match")
                    .ok()
                    .and_then(|h| h.get(0).map(str::to_owned));
                let ims = req
                    .header("If-Modified-Since")
                    .ok()
                    .and_then(|h| h.get(0).map(str::to_owned));
                (inm, ims)
            })
            .unwrap_or((None, None));
            let limits = crate::web_limits();
            let outcome = with_ctx(ctx, |c| {
                if let Some(c) = c {
                    let opener = CtxStaticOpener(c);
                    crate::web::serve_static_file(
                        &mount,
                        target,
                        &subpath,
                        method,
                        inm.as_deref(),
                        ims.as_deref(),
                        limits.max_body_bytes,
                        &opener,
                    )
                } else {
                    crate::web::serve_static_file(
                        &mount,
                        target,
                        &subpath,
                        method,
                        inm.as_deref(),
                        ims.as_deref(),
                        limits.max_body_bytes,
                        fallback_opener.as_ref(),
                    )
                }
            });
            let (status, body_bytes) = with_response(ctx, resp_handle, |resp| {
                apply_static_outcome(outcome, resp);
                (resp.status, resp.body.len())
            })
            .unwrap_or((500, 0));
            if let Ok(mut state) = state_arc.lock() {
                state.log_access("-", method, target, "HTTP/1.1", status, body_bytes);
            }
            return BN_WEB_OK;
        }
    }
    let status = if matches!(code, 404 | 405) { code } else { 500 };
    let _ = with_response(ctx, resp_handle, |resp| {
        let _ = resp.set_status(status);
    });
    if let Ok(mut state) = state_arc.lock() {
        state.log_access("-", method, target, "HTTP/1.1", status, 0);
    }
    BN_WEB_OK
}

#[expect(
    clippy::too_many_arguments,
    reason = "dispatches a matched route with pre-cloned handler snapshots"
)]
fn dispatch_matched(
    ctx: *const bn_ctx,
    state_arc: &Arc<Mutex<crate::web::ServerState>>,
    filters: Vec<CallbackHandler>,
    routes: &[(String, String, CallbackHandler)],
    req_handle: u64,
    resp_handle: u64,
    method: &str,
    target: &str,
    pattern: &str,
    params: &std::collections::HashMap<String, String>,
) -> i32 {
    let session_table = state_arc.lock().ok().and_then(|state| state.sessions());
    let _ = with_request(ctx, req_handle, |req| {
        req.params = crate::web::sorted_params(params);
        if let Some(table) = &session_table {
            let cookie = req
                .cookie(crate::web::sessions::SESSION_COOKIE)
                .map(str::to_owned);
            req.session = Some(crate::web::sessions::RequestSession::begin(
                table,
                cookie.as_deref(),
            ));
        }
    });

    for filter in filters {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = invoke_dispatch_callback(ctx, &filter, req_handle, resp_handle);
        }));
    }

    let request_id = crate::web_state::new_request_id(&crate::web_state::SystemEntropy).ok();
    if let Some(rid) = request_id.as_deref() {
        let _ = with_response(ctx, resp_handle, |resp| {
            let _ = resp.set_header("X-Request-ID", rid);
        });
    }

    let handler = routes
        .iter()
        .find(|(m, p, _)| m == method && p == pattern)
        .map(|(_, _, f)| f.clone());
    if let Some(handler_fn) = handler {
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            invoke_dispatch_callback(ctx, &handler_fn, req_handle, resp_handle)
        }))
        .unwrap_or(false);
        if !ok {
            let _ = with_response(ctx, resp_handle, |resp| {
                let _ = resp.set_status(500);
            });
        }
    } else {
        let _ = with_response(ctx, resp_handle, |resp| {
            let _ = resp.set_status(404);
        });
    }

    let req_session = with_request(ctx, req_handle, |req| req.session.clone()).flatten();
    let (status, body_bytes) = with_response(ctx, resp_handle, |resp| {
        if let Some(session) = req_session {
            let _ = session.apply(resp);
        }
        (resp.status, resp.body.len())
    })
    .unwrap_or((500, 0));
    if let Ok(mut state) = state_arc.lock() {
        state.log_access("-", method, target, "HTTP/1.1", status, body_bytes);
    }
    BN_WEB_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_dispatch(
    ctx: *const bn_ctx,
    handle: u64,
    req_handle: u64,
    resp_handle: u64,
) -> i32 {
    guarded(|| {
        let Some((filters, routes, state_arc)) =
            with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
                (
                    entry.filters.clone(),
                    entry.routes.clone(),
                    std::sync::Arc::clone(&entry.state),
                )
            })
        else {
            return record_failure(
                ctx,
                "Server.Dispatch",
                &WebFailure::Closed("server closed".into()),
            );
        };

        let Some((method, target)) =
            with_request(ctx, req_handle, |req| (req.method.clone(), req.target.path.clone()))
        else {
            return record_failure(
                ctx,
                "Server.Dispatch",
                &WebFailure::Closed("request closed".into()),
            );
        };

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

        match matched {
            Ok((pattern, params)) => dispatch_matched(
                ctx,
                &state_arc,
                filters,
                &routes,
                req_handle,
                resp_handle,
                &method,
                &target,
                &pattern,
                &params,
            ),
            Err(code) => dispatch_unmatched(
                ctx,
                &state_arc,
                req_handle,
                resp_handle,
                &method,
                &target,
                code,
            ),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_stop(ctx: *const bn_ctx, handle: u64, timeout_ms: i32) -> i32 {
    guarded(|| {
        let Some(state_arc) =
            with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
                std::sync::Arc::clone(&entry.state)
            })
        else {
            return record_failure(
                ctx,
                "Server.Stop",
                &WebFailure::Closed("server closed".into()),
            );
        };
        match crate::web::drain_server(&state_arc, i128::from(timeout_ms), false) {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Server.Stop", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_close(ctx: *const bn_ctx, handle: u64, timeout_ms: i32) -> i32 {
    guarded(|| {
        let Some(state_arc) =
            with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
                std::sync::Arc::clone(&entry.state)
            })
        else {
            return record_failure(
                ctx,
                "Server.Close",
                &WebFailure::Closed("server closed".into()),
            );
        };
        match crate::web::drain_server(&state_arc, i128::from(timeout_ms), true) {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Server.Close", &err),
        }
    })
}
