// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb.Server` members for the interpreter (split from `lib.rs` by domain).

#![allow(clippy::wildcard_imports)]
use super::*;

impl WebProvider {
    pub(super) fn web_server_call(
        &mut self,
        core: &mut dyn CoreContext,
        name: &str,
        method: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        if method == "New" {
            require_arity(name, arguments, 1, span)?;
            if !matches!(
                arguments.first(),
                Some(Value::Object { .. } | Value::LibraryHandle { .. })
            ) {
                return Err(type_mismatch(
                    "BNLog.Logger",
                    "non-logger value",
                    "BNWeb.Server.New",
                    span,
                ));
            }
            let object = core.allocate_object("BNWeb.Server", span)?;
            if let Value::Object { handle, .. } = object {
                let server_state =
                    std::sync::Arc::new(std::sync::Mutex::new(crate::web::ServerState::new()));
                if let Some(logger_id) = arguments.first().and_then(logger_id) {
                    self.loggers.insert(handle, logger_id);
                    if let Some(logger) = bn_log::shared_logger(logger_id) {
                        let sink = std::sync::Arc::new(InterpLogSink {
                            host: core.host().clone(),
                        });
                        if let Ok(mut server) = server_state.lock() {
                            server.set_logger(logger, sink);
                        }
                    }
                }
                self.servers.insert(handle, server_state);
                self.handlers.insert(handle, HashMap::new());
                self.filters.insert(handle, Vec::new());
            }
            return Ok(object);
        }
        if method == "CONSTRUCTOR" {
            let Some(Value::Object { handle, .. }) = arguments.first() else {
                return Err(type_mismatch(
                    "BNWeb.Server",
                    "non-object value",
                    "BNWeb.Server constructor receiver",
                    span,
                ));
            };
            self.servers.insert(
                *handle,
                std::sync::Arc::new(std::sync::Mutex::new(crate::web::ServerState::new())),
            );
            self.loggers.remove(handle);
            self.handlers.insert(*handle, HashMap::new());
            self.filters.insert(*handle, Vec::new());
            return Ok(Value::Null);
        }
        let Some(Value::Object { handle, .. }) = arguments.first() else {
            return Err(type_mismatch(
                "BNWeb.Server",
                "non-object value",
                "BNWeb.Server operation receiver",
                span,
            ));
        };
        let state = self.servers.get(handle).cloned().ok_or_else(|| {
            runtime_error(
                bn_diag::DiagId::STALE_HANDLE,
                "BNWeb.Server handle is not live",
                span,
            )
        })?;
        match method {
            "UseQueue" => Self::server_use_queue(core, name, arguments, &state, span),
            "UseSessions" => Self::server_use_sessions(name, arguments, &state, span),
            "AddFilter" => {
                require_arity(name, arguments, 2, span)?;
                let Value::Function(filter) = &arguments[1] else {
                    return Ok(failed(name, &WebFailure::FilterMustBeFunction));
                };
                let filters = self.filters.entry(*handle).or_default();
                if filters.len() >= 64 {
                    return Ok(failed(name, &WebFailure::FilterLimitExceeded));
                }
                filters.push(filter.to_string());
                Ok(Value::Null)
            }
            "Route" => {
                require_arity(name, arguments, 4, span)?;
                let (Value::String(method), Value::String(pattern)) =
                    (&arguments[1], &arguments[2])
                else {
                    return Err(type_mismatch(
                        "STRING, STRING",
                        "non-STRING route argument",
                        "BNWeb.Server.Route",
                        span,
                    ));
                };
                if !matches!(arguments[3], Value::Function(_)) {
                    return Ok(failed(name, &WebFailure::RouteHandlerMustBeFunction));
                }
                let mut state = state.lock().map_err(|_| {
                    runtime_error(
                        bn_diag::DiagId::SERVER_STATE,
                        "server state unavailable",
                        span,
                    )
                })?;
                let result = state.add_route(method.to_string(), pattern.to_string());
                drop(state);
                if let Err(message) = result {
                    return Ok(failed(name, &message));
                }
                let Value::Function(handler) = &arguments[3] else {
                    unreachable!("route handler was validated above")
                };
                self.handlers
                    .entry(*handle)
                    .or_default()
                    .insert(format!("{method}\n{pattern}"), handler.to_string());
                Ok(Value::Null)
            }
            "Static" => {
                require_arity(name, arguments, 3, span)?;
                let (Value::String(prefix), Value::String(directory)) =
                    (&arguments[1], &arguments[2])
                else {
                    return Err(type_mismatch(
                        "STRING, STRING",
                        "non-STRING static argument",
                        "BNWeb.Server.Static",
                        span,
                    ));
                };
                if core.module().filesystem_import.is_none() {
                    return Ok(failed(
                        name,
                        &WebFailure::Unavailable(
                            "HOST.FileSystem is required for static file serving".to_string(),
                        ),
                    ));
                }
                if !core.host().provides_filesystem() {
                    return Ok(failed(
                        name,
                        &WebFailure::Unavailable(
                            "HOST.FileSystem is denied by host policy".to_string(),
                        ),
                    ));
                }
                let mut state = state.lock().map_err(|_| {
                    runtime_error(
                        bn_diag::DiagId::SERVER_STATE,
                        "server state unavailable",
                        span,
                    )
                })?;
                let policy = core.host().filesystem().clone();
                state.set_static_opener(std::sync::Arc::new(
                    crate::access_log::InterpStaticFileOpener { policy },
                ));
                match state.add_static(prefix.as_ref(), directory.as_ref()) {
                    Ok(()) => Ok(Value::Null),
                    Err(message) => Ok(failed(name, &message)),
                }
            }
            "Status" => {
                require_arity(name, arguments, 1, span)?;
                let status = match state
                    .lock()
                    .map_err(|_| {
                        runtime_error(
                            bn_diag::DiagId::SERVER_STATE,
                            "server state unavailable",
                            span,
                        )
                    })?
                    .status()
                {
                    crate::web::ServerStatus::Starting => "Starting",
                    crate::web::ServerStatus::Accepting => "Accepting",
                    crate::web::ServerStatus::Draining => "Draining",
                    crate::web::ServerStatus::Stopped => "Stopped",
                    crate::web::ServerStatus::Failed => "Failed",
                };
                Ok(Value::String(status.into()))
            }
            "IsReady" => {
                require_arity(name, arguments, 1, span)?;
                Ok(Value::Boolean(
                    state
                        .lock()
                        .map_err(|_| {
                            runtime_error(
                                bn_diag::DiagId::SERVER_STATE,
                                "server state unavailable",
                                span,
                            )
                        })?
                        .is_ready(),
                ))
            }
            "ActiveConnections" => {
                require_arity(name, arguments, 1, span)?;
                Ok(Value::Integer(
                    state
                        .lock()
                        .map_err(|_| {
                            runtime_error(
                                bn_diag::DiagId::SERVER_STATE,
                                "server state unavailable",
                                span,
                            )
                        })?
                        .active_connections() as i128,
                    IntegerType::Int32,
                ))
            }
            "PendingRequests" => {
                require_arity(name, arguments, 1, span)?;
                Ok(Value::Integer(
                    state
                        .lock()
                        .map_err(|_| {
                            runtime_error(
                                bn_diag::DiagId::SERVER_STATE,
                                "server state unavailable",
                                span,
                            )
                        })?
                        .pending_requests() as i128,
                    IntegerType::Int32,
                ))
            }
            "AcceptedRequests"
            | "ActiveRequests"
            | "RejectedRequests"
            | "TimedOutRequests"
            | "CompletedRequests"
            | "FailedRequests"
            | "RateLimitedRequests"
            | "TotalRequestDurationMs"
            | "AverageRequestDurationMs"
            | "MaxRequestDurationMs" => {
                require_arity(name, arguments, 1, span)?;
                let snapshot = state
                    .lock()
                    .map_err(|_| {
                        runtime_error(
                            bn_diag::DiagId::SERVER_STATE,
                            "server state unavailable",
                            span,
                        )
                    })?
                    .stats();
                let value = match method {
                    "AcceptedRequests" => snapshot.accepted,
                    "ActiveRequests" => snapshot.active,
                    "RejectedRequests" => snapshot.rejected,
                    "TimedOutRequests" => snapshot.timed_out,
                    "CompletedRequests" => snapshot.completed,
                    "FailedRequests" => snapshot.failed,
                    "RateLimitedRequests" => snapshot.rate_limited,
                    "TotalRequestDurationMs" => snapshot.duration_total_ms,
                    "AverageRequestDurationMs" => snapshot
                        .duration_total_ms
                        .checked_div(snapshot.completed.max(1))
                        .unwrap_or(0),
                    "MaxRequestDurationMs" => snapshot.duration_max_ms,
                    _ => unreachable!(),
                };
                Ok(Value::Integer(i128::from(value), IntegerType::Int32))
            }
            "Start" | "StartWithOptions" => {
                let options = if method == "StartWithOptions" {
                    require_arity(name, arguments, 3, span)?;
                    let Value::Object { handle, .. } = &arguments[2] else {
                        return Err(type_mismatch(
                            "ServerOptions",
                            "non-options value",
                            "BNWeb.Server.StartWithOptions",
                            span,
                        ));
                    };
                    self.server_options.get(handle).cloned().ok_or_else(|| {
                        runtime_error(
                            bn_diag::DiagId::STALE_HANDLE,
                            "ServerOptions handle is not live",
                            span,
                        )
                    })?
                } else {
                    require_arity(name, arguments, 2, span)?;
                    crate::web::ServerOptions::default()
                };
                if let Err(failure) = options.validate() {
                    return Ok(failed(name, &failure));
                }
                let endpoint = net_endpoint(&arguments[1], span)?;
                let listener = match bn_host_net::net::TcpListener::bind_with_backlog(
                    endpoint,
                    options.backlog,
                ) {
                    Ok(listener) => listener,
                    Err(error) => {
                        return Ok(failed(name, &bn_web::web_error::listen_failure(&error)));
                    }
                };
                let mut state_guard = state.lock().map_err(|_| {
                    runtime_error(
                        bn_diag::DiagId::SERVER_STATE,
                        "server state unavailable",
                        span,
                    )
                })?;
                let started = state_guard.start_with_options(options);
                drop(state_guard);
                if let Err(message) = started {
                    return Ok(failed(name, &message));
                }
                if let Err(message) = state
                    .lock()
                    .map_err(|_| {
                        runtime_error(
                            bn_diag::DiagId::SERVER_STATE,
                            "server state unavailable",
                            span,
                        )
                    })?
                    .install_worker_pool()
                {
                    return Ok(failed(name, &message));
                }
                let request_handler = bn_server_handler(
                    core.module().clone(),
                    core.host().clone(),
                    self.handlers.get(handle).cloned().unwrap_or_default(),
                    self.filters.get(handle).cloned().unwrap_or_default(),
                    std::sync::Arc::clone(&state),
                );
                crate::web::spawn_listener_thread(&state, listener, request_handler, None)
                    .map_err(|message| {
                        runtime_error(bn_diag::DiagId::WEB_LISTEN, message.message(), span)
                    })?;
                Ok(Value::Null)
            }
            "StartTLS" | "StartTLSWithOptions" => {
                let options = if method == "StartTLSWithOptions" {
                    require_arity(name, arguments, 4, span)?;
                    let Value::Object { handle, .. } = &arguments[3] else {
                        return Err(type_mismatch(
                            "ServerOptions",
                            "non-options value",
                            "BNWeb.Server.StartTLSWithOptions",
                            span,
                        ));
                    };
                    self.server_options.get(handle).cloned().ok_or_else(|| {
                        runtime_error(
                            bn_diag::DiagId::STALE_HANDLE,
                            "ServerOptions handle is not live",
                            span,
                        )
                    })?
                } else {
                    require_arity(name, arguments, 3, span)?;
                    crate::web::ServerOptions::default()
                };
                if let Err(failure) = options.validate() {
                    return Ok(failed(name, &failure));
                }
                let endpoint = net_endpoint(&arguments[1], span)?;
                let Value::Object {
                    handle: config_handle,
                    ..
                } = &arguments[2]
                else {
                    return Err(type_mismatch(
                        "TLSConfig",
                        "non-TLSConfig value",
                        "BNWeb.Server.StartTLS",
                        span,
                    ));
                };
                let config = self
                    .tls_configs
                    .get(config_handle)
                    .cloned()
                    .ok_or_else(|| {
                        runtime_error(
                            bn_diag::DiagId::STALE_HANDLE,
                            "BNWeb.TLSConfig handle is not live",
                            span,
                        )
                    })?;
                let listener = match bn_host_net::net::TcpListener::bind_with_backlog(
                    endpoint,
                    options.backlog,
                ) {
                    Ok(listener) => listener,
                    Err(error) => {
                        return Ok(failed(name, &bn_web::web_error::listen_failure(&error)));
                    }
                };
                let mut state_guard = state.lock().map_err(|_| {
                    runtime_error(
                        bn_diag::DiagId::SERVER_STATE,
                        "server state unavailable",
                        span,
                    )
                })?;
                let started = state_guard.start_with_options(options);
                drop(state_guard);
                if let Err(message) = started {
                    return Ok(failed(name, &message));
                }
                if let Err(message) = state
                    .lock()
                    .map_err(|_| {
                        runtime_error(
                            bn_diag::DiagId::SERVER_STATE,
                            "server state unavailable",
                            span,
                        )
                    })?
                    .install_worker_pool()
                {
                    return Ok(failed(name, &message));
                }
                let request_handler = bn_server_handler(
                    core.module().clone(),
                    core.host().clone(),
                    self.handlers.get(handle).cloned().unwrap_or_default(),
                    self.filters.get(handle).cloned().unwrap_or_default(),
                    std::sync::Arc::clone(&state),
                );
                crate::web::spawn_listener_thread(
                    &state,
                    listener,
                    request_handler,
                    Some(config),
                )
                .map_err(|message| {
                    runtime_error(bn_diag::DiagId::WEB_LISTEN, message.message(), span)
                })?;
                Ok(Value::Null)
            }
            "Stop" => {
                require_arity(name, arguments, 2, span)?;
                let timeout = integer(&arguments[1], span)?.0;
                let result = drain_server(&state, timeout, false);
                Ok(result.map_or_else(|message| failed(name, &message), |()| Value::Null))
            }
            "Dispatch" => {
                require_arity(name, arguments, 3, span)?;
                let (
                    Value::Object {
                        handle: request_handle,
                        ..
                    },
                    Value::Object {
                        handle: response_handle,
                        ..
                    },
                ) = (&arguments[1], &arguments[2])
                else {
                    return Err(type_mismatch(
                        "Request, Response",
                        "non-request/response values",
                        "BNWeb.Server.Dispatch",
                        span,
                    ));
                };
                let request = self.requests.get(request_handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::STALE_HANDLE,
                        "BNWeb.Request handle is not live",
                        span,
                    )
                })?;
                let method_name = request.method.clone();
                let path = request.target.path.clone();
                let selected = {
                    let mut state = state.lock().map_err(|_| {
                        runtime_error(
                            bn_diag::DiagId::SERVER_STATE,
                            "server state unavailable",
                            span,
                        )
                    })?;
                    let mut selected = None;
                    if state
                        .dispatch(&method_name, &path, |outcome| {
                            selected = Some(match outcome {
                                crate::web::RouteOutcome::Matched(route, found) => Ok((
                                    route.pattern().to_owned(),
                                    crate::web::sorted_params(&found),
                                )),
                                crate::web::RouteOutcome::MethodNotAllowed(_) => Err(405),
                                crate::web::RouteOutcome::NotFound => Err(404),
                            });
                        })
                        .is_err()
                    {
                        return Ok(failed(name, &WebFailure::ServerNotAccepting));
                    }
                    selected.unwrap_or(Err(500))
                };
                match selected {
                    Ok((pattern, params)) => {
                        if let Some(stored) = self.requests.get_mut(request_handle) {
                            stored.params = params;
                        }
                        self.begin_request_session(*request_handle, &state);
                        let filters = self.filters.get(handle).cloned().unwrap_or_default();
                        for filter in filters {
                            let result = self.call_reentrant(
                                core,
                                &filter,
                                vec![arguments[1].clone(), arguments[2].clone()],
                                span,
                            )?;
                            if let Value::Error { .. } = result {
                                return Ok(result);
                            }
                        }
                        let handler = self
                            .handlers
                            .get(handle)
                            .and_then(|handlers| {
                                handlers.get(&format!("{method_name}\n{pattern}"))
                            })
                            .cloned()
                            .ok_or_else(|| {
                                runtime_error(
                                    bn_diag::DiagId::HANDLER_NOT_FOUND,
                                    "route handler is not live",
                                    span,
                                )
                            })?;
                        let request_id =
                            crate::web_state::new_request_id(&crate::web_state::SystemEntropy)
                                .ok();
                        if let Some(request_id) = request_id.as_deref()
                            && let Some(response) = self.responses.get_mut(response_handle)
                        {
                            let _ = response.set_header("X-Request-ID", request_id);
                        }
                        let result = self.call_reentrant(
                            core,
                            &handler,
                            vec![arguments[1].clone(), arguments[2].clone()],
                            span,
                        );
                        self.apply_request_session(*request_handle, *response_handle);
                        let status = self
                            .responses
                            .get(response_handle)
                            .map_or(500, |response| response.status);
                        if let Ok(server) = state.lock() {
                            server.log_access(
                                &method_name,
                                &path,
                                status,
                                request_id.as_deref(),
                            );
                        }
                        result
                    }
                    Err(404) => {
                        let static_data = {
                            let server = state.lock().map_err(|_| {
                                runtime_error(
                                    bn_diag::DiagId::SERVER_STATE,
                                    "server state unavailable",
                                    span,
                                )
                            })?;
                            server.match_static_mount(&path).map(|(m, sub)| {
                                (m.clone(), sub.to_owned(), server.static_opener())
                            })
                        };
                        if let Some((mount, subpath, opener)) = static_data {
                            let inm = request
                                .header("If-None-Match")
                                .ok()
                                .and_then(|h| h.get(0).map(str::to_owned));
                            let ims = request
                                .header("If-Modified-Since")
                                .ok()
                                .and_then(|h| h.get(0).map(str::to_owned));
                            let limits = bn_limits::web_limits();
                            let raw_target = &request.target.path;
                            let outcome = crate::web::serve_static_file(
                                &mount,
                                raw_target,
                                &subpath,
                                &method_name,
                                inm.as_deref(),
                                ims.as_deref(),
                                limits.max_body_bytes,
                                opener.as_ref(),
                            );
                            if let Some(response) = self.responses.get_mut(response_handle) {
                                apply_static_outcome_to_response(outcome, response);
                            }
                            let status = self
                                .responses
                                .get(response_handle)
                                .map_or(500, |r| r.status);
                            if let Ok(server) = state.lock() {
                                server.log_access(&method_name, &path, status, None);
                            }
                            return Ok(Value::Null);
                        }
                        if let Some(response) = self.responses.get_mut(response_handle) {
                            let _ = response.set_status(404);
                        }
                        if let Ok(server) = state.lock() {
                            server.log_access(&method_name, &path, 404, None);
                        }
                        Ok(Value::Null)
                    }
                    Err(405) => {
                        if let Some(response) = self.responses.get_mut(response_handle) {
                            let _ = response.set_status(405);
                        }
                        if let Ok(server) = state.lock() {
                            server.log_access(&method_name, &path, 405, None);
                        }
                        Ok(Value::Null)
                    }
                    Err(_) => Ok(failed(name, &WebFailure::RequestDispatchFailed)),
                }
            }
            "Close" => {
                require_arity(name, arguments, 2, span)?;
                let timeout = integer(&arguments[1], span)?.0;
                let result = drain_server(&state, timeout, true);
                Ok(result.map_or_else(|message| failed(name, &message), |()| Value::Null))
            }
            _ if is_lifecycle_stub(name) => Ok(Value::Null),
            _ => Ok(failed(name, &WebFailure::ProviderUnavailable("BNWeb"))),
        }
    }
}

pub(super) fn apply_static_outcome_to_response(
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
