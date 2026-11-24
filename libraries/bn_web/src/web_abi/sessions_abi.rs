// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI exports for `BNWeb` sessions, request collections, server status
//! and counters, `ServerOptions`, `TLSConfig`, `CookieJar.Delete`, and
//! `Scraper.Parse`.

use std::ffi::c_char;
use std::sync::{Arc, Mutex};

use super::{
    BN_FALSE, BN_WEB_OK, COOKIE_JAR_ARC_CLASS, DISPATCH_QUEUE_ARC_CLASS, HEADER_VALUES_ARC_CLASS,
    QUERY_VALUES_ARC_CLASS, REQUEST_ARC_CLASS, SCRAPER_ARC_CLASS, SERVER_ARC_CLASS,
    SERVER_OPTIONS_ARC_CLASS, SESSION_ARC_CLASS, SESSION_STORE_ARC_CLASS, ServerEntry,
    TLS_CONFIG_ARC_CLASS, WebFailure, arc_register, arc_resolve_ptr, attach_server_logger, bn_ctx,
    bn_rt_web_header_values_destroy, bn_rt_web_query_values_destroy, bn_rt_web_scraper_destroy,
    bn_rt_web_server_destroy, bn_rt_web_server_options_destroy, bn_rt_web_session_destroy,
    bn_rt_web_session_store_destroy, bn_rt_web_tls_config_destroy, c_string,
    client_values::write_u64, record_failure, string_text, with_arc, write_string,
};

fn invalid_arg() -> WebFailure {
    WebFailure::InvalidArgument(crate::catalog::text("invalid.argument").into())
}

fn server_closed() -> WebFailure {
    WebFailure::Closed(crate::catalog::text("server.closed").into())
}

fn request_closed() -> WebFailure {
    WebFailure::Closed(crate::catalog::text("request.closed").into())
}

fn session_store_closed() -> WebFailure {
    WebFailure::Closed(crate::catalog::text("session.store_closed").into())
}

fn cookie_jar_closed() -> WebFailure {
    WebFailure::Closed(crate::catalog::text("cookie.jar_closed").into())
}

fn values_closed() -> WebFailure {
    WebFailure::Closed(crate::catalog::text("values.closed").into())
}

// ---- ServerOptions & TLSConfig C ABI -------------------------------------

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

pub(super) fn server_options_handle(ctx: *const bn_ctx, options: crate::web::ServerOptions) -> u64 {
    arc_register(
        ctx,
        SERVER_OPTIONS_ARC_CLASS,
        options,
        bn_rt_web_server_options_destroy,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_options_store(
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
) -> u64 {
    server_options_handle(
        ctx,
        stored_server_options(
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
        ),
    )
}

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
    let handle = server_options_handle(ctx, options);
    write_u64(out_handle, handle);
    BN_WEB_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_config_create(
    ctx: *const bn_ctx,
    cert_pem: *const c_char,
    key_pem: *const c_char,
) -> u64 {
    let mut handle = 0_u64;
    let _ = bn_web_tls_from_pem(ctx, cert_pem, key_pem, &raw mut handle);
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_from_pem(
    ctx: *const bn_ctx,
    cert_pem: *const c_char,
    key_pem: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    let (Some(cert), Some(key)) = (string_text(cert_pem), string_text(key_pem)) else {
        return record_failure(ctx, "TLSConfig.FromPEM", &invalid_arg());
    };
    match crate::tls::server_config_from_pem(&cert, &key) {
        Ok(config) => {
            let handle = arc_register(
                ctx,
                TLS_CONFIG_ARC_CLASS,
                Arc::new(config),
                bn_rt_web_tls_config_destroy,
            );
            write_u64(out_handle, handle);
            BN_WEB_OK
        }
        Err(err) => record_failure(ctx, "TLSConfig.FromPEM", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_egress_policy_create(
    ctx: *const bn_ctx,
    schemes: *const c_char,
    cidrs: *const c_char,
    ports: *const c_char,
    max_redirects: i64,
    deadline_ms: i64,
) -> u64 {
    let mut handle = 0_u64;
    let _ = super::bn_web_egress_policy_new(
        ctx,
        schemes,
        cidrs,
        ports,
        max_redirects,
        deadline_ms,
        &raw mut handle,
    );
    handle
}

// ---- Server.New, Server.UseQueue, Server.Status & Counters ---------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_new(
    ctx: *const bn_ctx,
    logger_handle: u64,
    out_handle: *mut u64,
) -> i32 {
    let mut server_state = crate::web::ServerState::new();
    attach_server_logger(ctx, logger_handle, &mut server_state);
    let handle = arc_register(
        ctx,
        SERVER_ARC_CLASS,
        ServerEntry {
            state: Arc::new(Mutex::new(server_state)),
            filters: Vec::new(),
            routes: Vec::new(),
        },
        bn_rt_web_server_destroy,
    );
    write_u64(out_handle, handle);
    BN_WEB_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_use_queue(
    ctx: *const bn_ctx,
    handle: u64,
    queue_handle: u64,
) -> i32 {
    let ptr = arc_resolve_ptr(ctx, queue_handle, DISPATCH_QUEUE_ARC_CLASS);
    if ptr.is_null() {
        return record_failure(
            ctx,
            "Server.UseQueue",
            &WebFailure::InvalidArgument(crate::catalog::text("context.queue.not_live").into()),
        );
    }
    // SAFETY: `ptr` was registered by `bn_dispatch` with `Box::new(Arc::new(Queue { core: bn_core_dispatch::Queue }))`.
    let queue_arc = unsafe { &*ptr.cast::<Arc<bn_core_dispatch::Queue>>() };
    let core_queue = (**queue_arc).clone();
    let Some(res) = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
        let mut state = entry
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.use_queue(core_queue)
    }) else {
        return record_failure(ctx, "Server.UseQueue", &server_closed());
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Server.UseQueue", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_status(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    let status = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
        let state = entry
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.status() {
            crate::web::ServerStatus::Starting => "Starting",
            crate::web::ServerStatus::Accepting => "Accepting",
            crate::web::ServerStatus::Draining => "Draining",
            crate::web::ServerStatus::Stopped => "Stopped",
            crate::web::ServerStatus::Failed => "Failed",
        }
    })
    .unwrap_or("Stopped");
    c_string(status)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_is_ready(ctx: *const bn_ctx, handle: u64) -> i32 {
    i32::from(
        with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            entry
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_ready()
        })
        .unwrap_or(false),
    )
}

fn server_counter(
    ctx: *const bn_ctx,
    handle: u64,
    read: impl FnOnce(&crate::web::ServerState) -> u64,
) -> i64 {
    with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
        let state = entry
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        i64::try_from(read(&state)).unwrap_or(i64::MAX)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_active_connections(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.active_connections() as u64)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_pending_requests(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.pending_requests() as u64)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_accepted_requests(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().accepted)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_active_requests(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().active)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_rejected_requests(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().rejected)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_timed_out_requests(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().timed_out)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_completed_requests(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().completed)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_failed_requests(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().failed)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_rate_limited_requests(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().rate_limited)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_total_request_duration_ms(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().duration_total_ms)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_average_request_duration_ms(
    ctx: *const bn_ctx,
    handle: u64,
) -> i64 {
    server_counter(ctx, handle, |s| {
        let stats = s.stats();
        stats
            .duration_total_ms
            .checked_div(stats.completed.max(1))
            .unwrap_or(0)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_max_request_duration_ms(ctx: *const bn_ctx, handle: u64) -> i64 {
    server_counter(ctx, handle, |s| s.stats().duration_max_ms)
}

// ---- Request Collections, Addresses & Session C ABI ----------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_peer_address(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    let text = with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |req| {
        req.peer_address().to_string()
    })
    .unwrap_or_else(|| "127.0.0.1".to_owned());
    c_string(&text)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_effective_client_address(
    ctx: *const bn_ctx,
    handle: u64,
    out: *mut *mut c_char,
) -> i32 {
    let Some(text) = with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |req| {
        req.effective_client_address(false).to_string()
    }) else {
        return record_failure(ctx, "Request.EffectiveClientAddress", &request_closed());
    };
    write_string(out, &text)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_headers(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    let Some(name_str) = string_text(name) else {
        return record_failure(ctx, "Request.Headers", &invalid_arg());
    };
    let Some(res) = with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |req| {
        req.header(&name_str)
    }) else {
        return record_failure(ctx, "Request.Headers", &request_closed());
    };
    match res {
        Ok(values) => {
            let h = arc_register(
                ctx,
                HEADER_VALUES_ARC_CLASS,
                values,
                bn_rt_web_header_values_destroy,
            );
            write_u64(out_handle, h);
            BN_WEB_OK
        }
        Err(err) => record_failure(ctx, "Request.Headers", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_query(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    let Some(name_str) = string_text(name) else {
        return record_failure(ctx, "Request.Query", &invalid_arg());
    };
    let Some(res) = with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |req| {
        req.query(&name_str)
    }) else {
        return record_failure(ctx, "Request.Query", &request_closed());
    };
    match res {
        Ok(values) => {
            let h = arc_register(
                ctx,
                QUERY_VALUES_ARC_CLASS,
                values,
                bn_rt_web_query_values_destroy,
            );
            write_u64(out_handle, h);
            BN_WEB_OK
        }
        Err(err) => record_failure(ctx, "Request.Query", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_session(
    ctx: *const bn_ctx,
    handle: u64,
    out_handle: *mut u64,
) -> i32 {
    let Some(session_opt) =
        with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |req| {
            req.session.clone()
        })
    else {
        return record_failure(ctx, "Request.Session", &request_closed());
    };
    let Some(session) = session_opt else {
        return record_failure(ctx, "Request.Session", &WebFailure::SessionsNotEnabled);
    };
    let h = arc_register(
        ctx,
        SESSION_ARC_CLASS,
        Some(session),
        bn_rt_web_session_destroy,
    );
    write_u64(out_handle, h);
    BN_WEB_OK
}

// ---- HeaderValues & QueryValues C ABI ------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_header_values_create(ctx: *const bn_ctx) -> u64 {
    arc_register(
        ctx,
        HEADER_VALUES_ARC_CLASS,
        crate::web::HeaderValues::default(),
        bn_rt_web_header_values_destroy,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_header_values_count(ctx: *const bn_ctx, handle: u64) -> i64 {
    with_arc::<crate::web::HeaderValues, _>(ctx, handle, HEADER_VALUES_ARC_CLASS, |v| {
        i64::try_from(v.count()).unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_header_values_get(
    ctx: *const bn_ctx,
    handle: u64,
    index: i64,
    out: *mut *mut c_char,
) -> i32 {
    let idx = usize::try_from(index).unwrap_or(usize::MAX);
    let Some(res) =
        with_arc::<crate::web::HeaderValues, _>(ctx, handle, HEADER_VALUES_ARC_CLASS, |v| {
            v.get(idx)
                .map(str::to_owned)
                .ok_or_else(|| WebFailure::IndexOutOfRange {
                    index: i128::from(index),
                    count: v.count(),
                })
        })
    else {
        return record_failure(ctx, "HeaderValues.Get", &values_closed());
    };
    match res {
        Ok(val) => write_string(out, &val),
        Err(err) => record_failure(ctx, "HeaderValues.Get", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_values_create(ctx: *const bn_ctx) -> u64 {
    arc_register(
        ctx,
        QUERY_VALUES_ARC_CLASS,
        crate::web::QueryValues::default(),
        bn_rt_web_query_values_destroy,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_values_count(ctx: *const bn_ctx, handle: u64) -> i64 {
    with_arc::<crate::web::QueryValues, _>(ctx, handle, QUERY_VALUES_ARC_CLASS, |v| {
        i64::try_from(v.count()).unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_values_get(
    ctx: *const bn_ctx,
    handle: u64,
    index: i64,
    out: *mut *mut c_char,
) -> i32 {
    let idx = usize::try_from(index).unwrap_or(usize::MAX);
    let Some(res) =
        with_arc::<crate::web::QueryValues, _>(ctx, handle, QUERY_VALUES_ARC_CLASS, |v| {
            v.get(idx)
                .map(str::to_owned)
                .ok_or_else(|| WebFailure::IndexOutOfRange {
                    index: i128::from(index),
                    count: v.count(),
                })
        })
    else {
        return record_failure(ctx, "QueryValues.Get", &values_closed());
    };
    match res {
        Ok(val) => write_string(out, &val),
        Err(err) => record_failure(ctx, "QueryValues.Get", &err),
    }
}

// ---- Session C ABI -------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_create(ctx: *const bn_ctx) -> u64 {
    arc_register(
        ctx,
        SESSION_ARC_CLASS,
        None::<crate::web::sessions::RequestSession>,
        bn_rt_web_session_destroy,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_id(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    let id = with_arc::<Option<crate::web::sessions::RequestSession>, _>(
        ctx,
        handle,
        SESSION_ARC_CLASS,
        |s| s.as_ref().and_then(|sess| sess.id().ok()),
    )
    .flatten()
    .unwrap_or_default();
    c_string(&id)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_get(
    ctx: *const bn_ctx,
    handle: u64,
    key: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(key_str) = string_text(key) else {
        return record_failure(ctx, "Session.Get", &invalid_arg());
    };
    let Some(res) = with_arc::<Option<crate::web::sessions::RequestSession>, _>(
        ctx,
        handle,
        SESSION_ARC_CLASS,
        |s| {
            let Some(sess) = s.as_ref() else {
                return Err(WebFailure::SessionsNotEnabled);
            };
            match sess.get(&key_str) {
                Ok(Some(v)) => Ok(v),
                Ok(None) => Err(WebFailure::SessionKeyNotFound),
                Err(e) => Err(e),
            }
        },
    ) else {
        return record_failure(ctx, "Session.Get", &WebFailure::SessionsNotEnabled);
    };
    match res {
        Ok(val) => write_string(out, &val),
        Err(err) => record_failure(ctx, "Session.Get", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_set(
    ctx: *const bn_ctx,
    handle: u64,
    key: *const c_char,
    val: *const c_char,
) -> i32 {
    let (Some(key_str), Some(val_str)) = (string_text(key), string_text(val)) else {
        return record_failure(ctx, "Session.Set", &invalid_arg());
    };
    let Some(res) = with_arc::<Option<crate::web::sessions::RequestSession>, _>(
        ctx,
        handle,
        SESSION_ARC_CLASS,
        |s| {
            let Some(sess) = s.as_ref() else {
                return Err(WebFailure::SessionsNotEnabled);
            };
            sess.set(&key_str, &val_str)
        },
    ) else {
        return record_failure(ctx, "Session.Set", &WebFailure::SessionsNotEnabled);
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Session.Set", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_remove(
    ctx: *const bn_ctx,
    handle: u64,
    key: *const c_char,
) -> i32 {
    let Some(key_str) = string_text(key) else {
        return record_failure(ctx, "Session.Remove", &invalid_arg());
    };
    let Some(res) = with_arc::<Option<crate::web::sessions::RequestSession>, _>(
        ctx,
        handle,
        SESSION_ARC_CLASS,
        |s| {
            let Some(sess) = s.as_ref() else {
                return Err(WebFailure::SessionsNotEnabled);
            };
            match sess.remove(&key_str) {
                Ok(true) => Ok(()),
                Ok(false) => Err(WebFailure::SessionKeyNotFound),
                Err(e) => Err(e),
            }
        },
    ) else {
        return record_failure(ctx, "Session.Remove", &WebFailure::SessionsNotEnabled);
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Session.Remove", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_rotate(ctx: *const bn_ctx, handle: u64) -> i32 {
    let Some(res) = with_arc::<Option<crate::web::sessions::RequestSession>, _>(
        ctx,
        handle,
        SESSION_ARC_CLASS,
        |s| {
            let Some(sess) = s.as_ref() else {
                return Err(WebFailure::SessionsNotEnabled);
            };
            sess.rotate().map(|_| ())
        },
    ) else {
        return record_failure(ctx, "Session.Rotate", &WebFailure::SessionsNotEnabled);
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Session.Rotate", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_end(ctx: *const bn_ctx, handle: u64) -> i32 {
    let Some(res) = with_arc::<Option<crate::web::sessions::RequestSession>, _>(
        ctx,
        handle,
        SESSION_ARC_CLASS,
        |s| {
            let Some(sess) = s.as_ref() else {
                return Err(WebFailure::SessionsNotEnabled);
            };
            sess.end();
            Ok(())
        },
    ) else {
        return record_failure(ctx, "Session.End", &WebFailure::SessionsNotEnabled);
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Session.End", &err),
    }
}

// ---- CookieJar.Delete, SessionStore.*, Scraper.Parse ---------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_delete(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    domain: *const c_char,
    path: *const c_char,
) -> i32 {
    let (Some(name_str), Some(domain_str), Some(path_str)) =
        (string_text(name), string_text(domain), string_text(path))
    else {
        return record_failure(ctx, "CookieJar.Delete", &invalid_arg());
    };
    if with_arc::<crate::web_state::CookieJar, _>(ctx, handle, COOKIE_JAR_ARC_CLASS, |jar| {
        jar.delete(&name_str, &domain_str, &path_str);
    })
    .is_none()
    {
        return record_failure(ctx, "CookieJar.Delete", &cookie_jar_closed());
    }
    BN_WEB_OK
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_construct(
    ctx: *const bn_ctx,
    capacity: i64,
    idle_ms: i64,
) -> u64 {
    let clamped_idle = u64::try_from(idle_ms.clamp(1, 1_800_000)).unwrap_or(60_000);
    let clamped_cap = i128::from(capacity.clamp(1, 10_000));
    let Ok(store) = crate::web_state::SessionStore::new(
        clamped_cap,
        std::time::Duration::from_millis(clamped_idle),
    ) else {
        return 0;
    };
    arc_register(
        ctx,
        SESSION_STORE_ARC_CLASS,
        store,
        bn_rt_web_session_store_destroy,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_set(
    ctx: *const bn_ctx,
    handle: u64,
    id: *const c_char,
    val: *const c_char,
) -> i32 {
    let (Some(id_str), Some(val_str)) = (string_text(id), string_text(val)) else {
        return record_failure(ctx, "SessionStore.Set", &invalid_arg());
    };
    let Some(res) = with_arc::<crate::web_state::SessionStore, _>(
        ctx,
        handle,
        SESSION_STORE_ARC_CLASS,
        |store| store.set(&id_str, &val_str),
    ) else {
        return record_failure(ctx, "SessionStore.Set", &session_store_closed());
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "SessionStore.Set", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_rotate(
    ctx: *const bn_ctx,
    handle: u64,
    id: *const c_char,
    val: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let (Some(id_str), Some(val_str)) = (string_text(id), string_text(val)) else {
        return record_failure(ctx, "SessionStore.Rotate", &invalid_arg());
    };
    let Some(res) = with_arc::<crate::web_state::SessionStore, _>(
        ctx,
        handle,
        SESSION_STORE_ARC_CLASS,
        |store| store.rotate(&id_str, &val_str),
    ) else {
        return record_failure(ctx, "SessionStore.Rotate", &session_store_closed());
    };
    match res {
        Ok(new_id) => write_string(out, &new_id),
        Err(err) => record_failure(ctx, "SessionStore.Rotate", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_delete(
    ctx: *const bn_ctx,
    handle: u64,
    id: *const c_char,
) -> i32 {
    let Some(id_str) = string_text(id) else {
        return record_failure(ctx, "SessionStore.Delete", &invalid_arg());
    };
    let Some(res) = with_arc::<crate::web_state::SessionStore, _>(
        ctx,
        handle,
        SESSION_STORE_ARC_CLASS,
        |store| store.delete(&id_str),
    ) else {
        return record_failure(ctx, "SessionStore.Delete", &session_store_closed());
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "SessionStore.Delete", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_scraper_parse(
    ctx: *const bn_ctx,
    html: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    let Some(html_str) = string_text(html) else {
        return record_failure(ctx, "Scraper.Parse", &invalid_arg());
    };
    match crate::web_state::Scraper::parse(&html_str) {
        Ok(scraper) => {
            let h = arc_register(ctx, SCRAPER_ARC_CLASS, scraper, bn_rt_web_scraper_destroy);
            write_u64(out_handle, h);
            BN_WEB_OK
        }
        Err(err) => record_failure(ctx, "Scraper.Parse", &err),
    }
}
