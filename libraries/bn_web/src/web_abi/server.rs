// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members of `BNWeb.Server`, `ServerOptions` and `TLSConfig`.

use std::ffi::{c_char, c_void};
use std::sync::{Arc, Mutex};

use bn_provider_abi::abi_types::{BnCallbackDropFn, BnCallbackFn, BnCallbackValue, bn_ctx};
use bn_provider_abi::host::host_allows;
use bn_provider_abi::host_file::authorize_path;
use bn_provider_abi::shared_queue::{SharedQueueHandle, retain_shared_queue};
use bn_provider_abi::{member, stop_member, void_member};

use super::BN_FALSE;
use super::callback::CallbackHandler;
use super::handles::{
    ServerEntry, ServerOptionsValue, ServerValue, TlsConfigValue, publish, server_state, with,
};
use super::host_table::capture_static_host_table;
use super::outcome::{Done, Fail, host_text, integer, invalid, text};
use super::server_live::{Listen, start};
use super::static_opener::{AuthorizedRootOpener, HostTableStaticOpener};
use crate::web::{HandlerQueue, QueueRefused, ServerOptions, ServerState, ServerStatus};
use crate::web_error::WebFailure;

/// The filters a server accepts (`bnweb.md`, "Errors").
const MAX_FILTERS: usize = 64;

// ---- ServerOptions and TLSConfig --------------------------------------------

stop_member!(
    bn_web_server_options_store(
        active_connections: i32,
        backlog: i32,
        pending_work: i32,
        worker_count: i32,
        max_header_bytes: i32,
        max_header_fields: i32,
        max_target_bytes: i32,
        max_body_bytes: i32,
        tls_handshake_ms: i32,
        header_read_ms: i32,
        body_read_ms: i32,
        idle_keep_alive_ms: i32,
        connection_total_ms: i32,
        stop_drain_ms: i32,
        rate_limit_burst: i32,
        rate_limit_refill_per_second: i32,
        rate_limit_key_capacity: i32,
        trusted_proxy: i32
    ) -> u64,
    |ctx| publish(ctx, ServerOptionsValue(ServerOptions::from_declared(
        &[
            active_connections.into(),
            backlog.into(),
            pending_work.into(),
            worker_count.into(),
            max_header_bytes.into(),
            max_header_fields.into(),
            max_target_bytes.into(),
            max_body_bytes.into(),
            tls_handshake_ms.into(),
            header_read_ms.into(),
            body_read_ms.into(),
            idle_keep_alive_ms.into(),
            connection_total_ms.into(),
            stop_drain_ms.into(),
            rate_limit_burst.into(),
            rate_limit_refill_per_second.into(),
            rate_limit_key_capacity.into(),
        ],
        trusted_proxy != BN_FALSE,
    )))
);

member!(
    bn_web_server_options_new(
        active_connections: i32,
        backlog: i32,
        pending_work: i32,
        worker_count: i32,
        max_header_bytes: i32,
        max_header_fields: i32,
        max_target_bytes: i32,
        max_body_bytes: i32,
        tls_handshake_ms: i32,
        header_read_ms: i32,
        body_read_ms: i32,
        idle_keep_alive_ms: i32,
        connection_total_ms: i32,
        stop_drain_ms: i32,
        rate_limit_burst: i32,
        rate_limit_refill_per_second: i32,
        rate_limit_key_capacity: i32,
        trusted_proxy: i32
    ) -> u64,
    "ServerOptions.New",
    |ctx| {
        let options = ServerOptions::from_declared(
            &[
            active_connections.into(),
            backlog.into(),
            pending_work.into(),
            worker_count.into(),
            max_header_bytes.into(),
            max_header_fields.into(),
            max_target_bytes.into(),
            max_body_bytes.into(),
            tls_handshake_ms.into(),
            header_read_ms.into(),
            body_read_ms.into(),
            idle_keep_alive_ms.into(),
            connection_total_ms.into(),
            stop_drain_ms.into(),
            rate_limit_burst.into(),
            rate_limit_refill_per_second.into(),
            rate_limit_key_capacity.into(),
            ],
            trusted_proxy != BN_FALSE,
        );
        options.validate()?;
        publish(ctx, ServerOptionsValue(options))
    }
);

/// The configuration of the PEM texts.
fn tls_config(
    ctx: &bn_ctx,
    certificate: *const c_char,
    key: *const c_char,
) -> Result<Arc<rustls::ServerConfig>, WebFailure> {
    let (certificate, key) = (text(ctx, certificate)?, text(ctx, key)?);
    crate::tls::server_config_from_pem(certificate, key).map(Arc::new)
}

stop_member!(
    bn_web_tls_config_create(certificate: *const c_char, key: *const c_char) -> u64,
    |ctx| {
        // The constructor has no `OR Error`: `Server.StartTLS` refuses the
        // configuration of texts it cannot use.
        publish(ctx, TlsConfigValue(tls_config(ctx, certificate, key)))
    }
);

member!(
    bn_web_tls_from_pem(certificate: *const c_char, key: *const c_char) -> u64,
    "TLSConfig.FromPEM",
    |ctx| publish(ctx, TlsConfigValue(Ok(tls_config(ctx, certificate, key)?)))
);

// ---- Setting a server up ----------------------------------------------------

stop_member!(bn_web_server_create() -> u64, |ctx| {
    crate::host_facts::learn(ctx);
    publish(ctx, ServerValue(ServerEntry {
        state: Arc::new(Mutex::new(ServerState::new())),
        filters: Vec::new(),
        routes: Vec::new(),
    }))
});

void_member!(
    bn_web_server_add_filter(
        handle: u64,
        task: Option<BnCallbackFn>,
        context: *mut c_void,
        drop_context: BnCallbackDropFn,
        _arguments: *const BnCallbackValue,
        _argument_count: u32
    ),
    "Server.AddFilter",
    |ctx| {
        let filter = CallbackHandler::from_parts(task, context, drop_context);
        Ok(with(ctx, handle, |server: &mut ServerValue| {
            if server.0.filters.len() >= MAX_FILTERS {
                return Err(WebFailure::FilterLimitExceeded);
            }
            server.0.filters.push(filter);
            Ok(())
        })?)
    }
);

void_member!(
    bn_web_server_route(
        handle: u64,
        method: *const c_char,
        pattern: *const c_char,
        task: Option<BnCallbackFn>,
        context: *mut c_void,
        drop_context: BnCallbackDropFn,
        _arguments: *const BnCallbackValue,
        _argument_count: u32
    ),
    "Server.Route",
    |ctx| {
        let handler = CallbackHandler::from_parts(task, context, drop_context);
        let (method, pattern) = (text(ctx, method)?.to_owned(), text(ctx, pattern)?.to_owned());
        Ok(with(ctx, handle, |server: &mut ServerValue| {
            let mut state =
                crate::web::locked(&server.0.state);
            state.add_route(method.clone(), pattern.clone())?;
            server.0.routes.push((method, pattern, handler));
            Ok(())
        })?)
    }
);

/// The failure of a mount whose directory the file policy keeps from the program.
fn directory_refused(directory: &str) -> WebFailure {
    WebFailure::Unavailable(crate::catalog::fill(
        "server.directory_refused",
        &[("directory", &directory)],
    ))
}

void_member!(
    bn_web_server_static(handle: u64, prefix: *const c_char, directory: *const c_char),
    "Server.Static",
    |ctx| {
        let (prefix, directory) = (text(ctx, prefix)?, text(ctx, directory)?);
        if !host_allows(ctx, c"FileSystem") {
            return Err(directory_refused(directory).into());
        }
        authorize_path(ctx, directory, false).map_err(|error| match error.into_io_error() {
            refused if refused.kind() == std::io::ErrorKind::PermissionDenied => {
                directory_refused(directory)
            }
            other => WebFailure::FileFailed(other.to_string()),
        })?;
        let opener: crate::web::SharedOpener = match capture_static_host_table(ctx) {
            Some(host) => Arc::new(HostTableStaticOpener(host)),
            // A directory that does not resolve fails in `add_static`.
            None => Arc::new(AuthorizedRootOpener {
                canonical_root: std::fs::canonicalize(directory).unwrap_or_default(),
            }),
        };
        Ok(server_state(ctx, handle, |state| state.add_static(prefix, directory, opener))?)
    }
);

void_member!(
    bn_web_server_use_sessions(handle: u64, capacity: i32, idle_ms: i32),
    "Server.UseSessions",
    |ctx| Ok(server_state(ctx, handle, |state| {
        state.use_sessions(capacity.into(), idle_ms.into())
    })?)
);

/// The `BNDispatch.Queue` of the program, as the server uses it.
#[derive(Debug)]
struct ProgramQueue(SharedQueueHandle);

impl HandlerQueue for ProgramQueue {
    fn submit(&self, name: &str, job: Box<dyn FnOnce() + Send>) -> Result<(), QueueRefused> {
        self.0.submit(name, job).map_err(|_| QueueRefused)
    }
}

void_member!(bn_web_server_use_queue(handle: u64, queue: u64), "Server.UseQueue", |ctx| {
    let queue = retain_shared_queue(ctx, queue).ok_or_else(|| invalid("context.queue.not_live"))?;
    Ok(server_state(ctx, handle, |state| state.use_queue(Arc::new(ProgramQueue(queue))))?)
});

// ---- Start, Stop and Close --------------------------------------------------

void_member!(
    bn_web_server_start(handle: u64, address: *const c_char, port: i32),
    "Server.Start",
    |ctx| start(ctx, handle, Listen { address, port, config: None, options: None })
);

void_member!(
    bn_web_server_start_with_options(
        handle: u64,
        address: *const c_char,
        port: i32,
        options: u64
    ),
    "Server.StartWithOptions",
    |ctx| start(ctx, handle, Listen { address, port, config: None, options: Some(options) })
);

void_member!(
    bn_web_server_start_tls(handle: u64, address: *const c_char, port: i32, config: u64),
    "Server.StartTLS",
    |ctx| start(ctx, handle, Listen { address, port, config: Some(config), options: None })
);

void_member!(
    bn_web_server_start_tls_with_options(
        handle: u64,
        address: *const c_char,
        port: i32,
        config: u64,
        options: u64
    ),
    "Server.StartTLSWithOptions",
    |ctx| start(ctx, handle, Listen {
        address,
        port,
        config: Some(config),
        options: Some(options),
    })
);

/// The state of a server, held past the lock of its handle.
fn shared_state(ctx: &bn_ctx, handle: u64) -> Result<Arc<Mutex<ServerState>>, WebFailure> {
    with(ctx, handle, |server: &mut ServerValue| {
        Ok(Arc::clone(&server.0.state))
    })
}

void_member!(bn_web_server_stop(handle: u64, timeout_ms: i32), "Server.Stop", |ctx| {
    Ok(crate::web::drain_server(&shared_state(ctx, handle)?, timeout_ms.into(), false)?)
});

void_member!(bn_web_server_close(handle: u64, timeout_ms: i32), "Server.Close", |ctx| {
    Ok(crate::web::drain_server(&shared_state(ctx, handle)?, timeout_ms.into(), true)?)
});

// ---- Status and counters ----------------------------------------------------

/// The name of a status (`bnweb.md`, "Server").
const fn status_name(status: ServerStatus) -> &'static str {
    match status {
        ServerStatus::Starting => "Starting",
        ServerStatus::Accepting => "Accepting",
        ServerStatus::Draining => "Draining",
        ServerStatus::Stopped => "Stopped",
        ServerStatus::Failed => "Failed",
    }
}

stop_member!(bn_web_server_status(handle: u64) -> *mut c_char, |ctx| {
    host_text(ctx, server_state(ctx, handle, |state| Ok(status_name(state.status())))?)
});

stop_member!(bn_web_server_is_ready(handle: u64) -> i32, |ctx| {
    Ok(server_state(ctx, handle, |state| Ok(i32::from(state.is_ready())))?)
});

/// One count of the server of `handle`.
fn count(ctx: &bn_ctx, handle: u64, read: impl FnOnce(&ServerState) -> u64) -> Done<i64> {
    Ok(server_state(ctx, handle, |state| Ok(integer(read(state))))?)
}

stop_member!(bn_web_server_active_connections(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.active_connections() as u64)
});

stop_member!(bn_web_server_pending_requests(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.pending_requests() as u64)
});

stop_member!(bn_web_server_accepted_requests(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().accepted)
});

stop_member!(bn_web_server_active_requests(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().active)
});

stop_member!(bn_web_server_rejected_requests(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().rejected)
});

stop_member!(bn_web_server_timed_out_requests(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().timed_out)
});

stop_member!(bn_web_server_completed_requests(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().completed)
});

stop_member!(bn_web_server_failed_requests(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().failed)
});

stop_member!(bn_web_server_rate_limited_requests(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().rate_limited)
});

stop_member!(bn_web_server_total_request_duration_ms(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().duration_total_ms)
});

stop_member!(bn_web_server_max_request_duration_ms(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| state.stats().duration_max_ms)
});

stop_member!(bn_web_server_average_request_duration_ms(handle: u64) -> i64, |ctx| {
    count(ctx, handle, |state| {
        let stats = state.stats();
        stats.duration_total_ms / stats.completed.max(1)
    })
});
