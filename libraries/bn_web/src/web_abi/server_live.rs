// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A live server: `Start*` binds the endpoint and gives each request to the
//! filters and the route handler of the program.

use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, PoisonError};

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::arc::publish_arc;
use bn_provider_abi::host::release_arc_handle;

use super::callback::CallbackHandler;
use super::handles::{
    RequestValue, ResponseValue, ServerOptionsValue, ServerValue, TlsConfigValue,
    insert_worker_request, insert_worker_response, remove_worker_request, take_worker_response,
    with, with_response,
};
use super::host_table::{SendHostTable, capture_static_host_table};
use super::outcome::{Done, invalid, text};
use crate::web::{Request, Response, ServerOptions, ServerState};
use crate::web_error::WebFailure;

/// The status of a request no route serves.
const NOT_FOUND: u16 = 404;

/// The arguments of a `Start*` member.
#[derive(Clone, Copy)]
pub(super) struct Listen {
    pub(super) address: *const c_char,
    pub(super) port: i32,
    pub(super) config: Option<u64>,
    pub(super) options: Option<u64>,
}

/// The `Request` and the `Response` of one call as the program sees them.
struct Exchange {
    ctx: Option<bn_ctx>,
    request: u64,
    response: u64,
}

impl Exchange {
    /// Publishes both values: with the host of a compiled program, or in this
    /// library for `bni`. `None` when the host has no room for them.
    fn open(host: Option<SendHostTable>, request: &Request, response: &Response) -> Option<Self> {
        let ctx = host.map(SendHostTable::make_ctx);
        let Some(host) = ctx.as_ref() else {
            return Some(Self {
                ctx,
                request: insert_worker_request(request.clone()),
                response: insert_worker_response(response.clone()),
            });
        };
        let request = publish_arc(host, RequestValue(request.clone()))?;
        let Some(response) = publish_arc(host, ResponseValue(response.clone())) else {
            release_arc_handle(host, request);
            return None;
        };
        Some(Self {
            ctx,
            request,
            response,
        })
    }

    /// Calls `function`; `false` when it stopped.
    fn call(&self, function: &CallbackHandler) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            function.call(self.ctx.as_ref(), self.request, self.response)
        }))
        .unwrap_or(false)
    }

    /// Whether the response is on its way: a response that is gone is too.
    fn committed(&self) -> bool {
        with_response(self.ctx.as_ref(), self.response, |response| {
            Ok(response.is_committed())
        })
        .unwrap_or(true)
    }

    /// Answers `status`; a committed response keeps its own.
    fn answer(&self, status: u16) {
        let _ = with_response(self.ctx.as_ref(), self.response, |response| {
            response.set_status(status)
        });
    }

    /// Ends the call and gives what the program answered.
    fn close(self) -> Option<Response> {
        let Some(host) = self.ctx.as_ref() else {
            remove_worker_request(self.request);
            return take_worker_response(self.response);
        };
        let response = with_response(Some(host), self.response, |response| {
            Ok(std::mem::take(response))
        });
        release_arc_handle(host, self.request);
        release_arc_handle(host, self.response);
        // The caller answers 500 for a response that is gone.
        response.ok()
    }
}

/// The functions of the program a live server calls.
struct Program {
    host: Option<SendHostTable>,
    filters: Vec<CallbackHandler>,
    routes: Vec<(String, String, CallbackHandler)>,
    state: Arc<Mutex<ServerState>>,
}

impl Program {
    fn serve(&self, request: &Request, response: &mut Response) {
        let completed = Exchange::open(self.host, request, response).is_some_and(|exchange| {
            let completed = self.run(request, &exchange);
            let answer = exchange.close();
            let answered = answer.is_some();
            if let Some(answer) = answer {
                *response = answer;
            }
            completed && answered
        });
        if !completed {
            response.fail();
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .record_request_failure(false);
        }
    }

    /// Runs the filters and the handler; `false` when one of them stopped.
    fn run(&self, request: &Request, exchange: &Exchange) -> bool {
        for filter in &self.filters {
            if !exchange.call(filter) {
                return false;
            }
            if exchange.committed() {
                return true;
            }
        }
        let pattern = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .matched_route_pattern(&request.method, &request.target.path);
        let Some(pattern) = pattern else {
            return true;
        };
        let handler = self
            .routes
            .iter()
            .find(|(method, route, _)| *method == request.method && *route == pattern);
        if let Some((_, _, handler)) = handler {
            exchange.call(handler)
        } else {
            exchange.answer(NOT_FOUND);
            true
        }
    }
}

/// The endpoint the address and port arguments name.
fn endpoint(ctx: &bn_ctx, listen: Listen) -> Result<bn_core_net::Endpoint, WebFailure> {
    let address = bn_core_net::Address::parse(text(ctx, listen.address)?)
        .map_err(|_| invalid("server.invalid_address"))?;
    let port = u16::try_from(listen.port).map_err(|_| invalid("server.port_out_of_range"))?;
    Ok(bn_core_net::Endpoint::new(address, port))
}

pub(super) fn start(ctx: &bn_ctx, handle: u64, listen: Listen) -> Done<()> {
    super::handles::network_allowed(ctx)?;
    let program = with(ctx, handle, |server: &mut ServerValue| {
        Ok(Program {
            host: capture_static_host_table(ctx),
            filters: server.0.filters.clone(),
            routes: server.0.routes.clone(),
            state: Arc::clone(&server.0.state),
        })
    })?;
    let options = match listen.options {
        Some(handle) => with(ctx, handle, |options: &mut ServerOptionsValue| {
            Ok(options.0.clone())
        })?,
        None => ServerOptions::default(),
    };
    let config = match listen.config {
        Some(handle) => Some(with(ctx, handle, |config: &mut TlsConfigValue| {
            config.0.clone()
        })?),
        None => None,
    };
    options.validate()?;
    let endpoint = endpoint(ctx, listen)?;
    let listener = bn_core_net::TcpListener::bind_with_backlog(endpoint, options.backlog)
        .map_err(|error| crate::web_error::listen_failure(&error))?;
    let state = Arc::clone(&program.state);
    {
        let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
        state.start_with_options(options)?;
        state.install_worker_pool()?;
    }
    let handler: crate::http::Handler = Arc::new(move |request, response| {
        program.serve(request, response);
        Ok(())
    });
    Ok(crate::web::spawn_listener_thread(
        &state, listener, handler, config,
    )?)
}
