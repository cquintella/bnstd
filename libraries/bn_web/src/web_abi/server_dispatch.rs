// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Server.Dispatch`: one request given to the filters and the route handler
//! in the caller, without the network.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::void_member;

use super::callback::CallbackHandler;
use super::handles::{
    ServerValue, insert_worker_request, insert_worker_response, remove_worker_request,
    take_worker_response, with, with_request, with_response,
};
use super::host_table::capture_static_host_table;
use super::outcome::{Done, Fail};
use super::static_opener::CtxStaticOpener;
use crate::web::sessions::{RequestSession, SESSION_COOKIE};
use crate::web::{
    AccessLogRecord, INTERNAL_ERROR, Request, Response, RouteOutcome, ServerState,
    StaticServeOutcome,
};
use crate::web_error::WebFailure;

const NOT_MODIFIED: u16 = 304;
const BAD_REQUEST: u16 = 400;
const FORBIDDEN: u16 = 403;
const NOT_FOUND: u16 = 404;
const METHOD_NOT_ALLOWED: u16 = 405;
const PAYLOAD_TOO_LARGE: u16 = 413;

/// Writes what a static mount answered.
fn apply_static(outcome: StaticServeOutcome, response: &mut Response) -> Result<(), WebFailure> {
    match outcome {
        StaticServeOutcome::Ok {
            status,
            content_type,
            content_length,
            etag,
            last_modified,
            body,
        } => {
            response.set_status(status)?;
            response.set_header("Content-Type", content_type)?;
            response.ensure_open()?;
            response.announce_length(content_length);
            response.set_header("ETag", &etag)?;
            response.set_header("Last-Modified", &last_modified)?;
            response.write(&String::from_utf8_lossy(&body))
        }
        StaticServeOutcome::NotModified {
            etag,
            last_modified,
        } => {
            response.set_status(NOT_MODIFIED)?;
            response.set_header("ETag", &etag)?;
            response.set_header("Last-Modified", &last_modified)
        }
        StaticServeOutcome::MethodNotAllowed => {
            response.set_status(METHOD_NOT_ALLOWED)?;
            response.set_header("Allow", crate::catalog::text("header.static_methods"))
        }
        StaticServeOutcome::BadRequest(_) => response.set_status(BAD_REQUEST),
        StaticServeOutcome::PayloadTooLarge => response.set_status(PAYLOAD_TOO_LARGE),
        StaticServeOutcome::NotFound => response.set_status(NOT_FOUND),
        StaticServeOutcome::Forbidden => response.set_status(FORBIDDEN),
        StaticServeOutcome::InternalError(_) => response.set_status(INTERNAL_ERROR),
    }
}

/// A matched route: its pattern and its parameters.
/// The method and the pattern of a route, and the values of its parameters.
type Matched = (String, String, HashMap<String, String>);

/// One dispatch: the call and the values the program gave it.
struct Dispatch<'a> {
    ctx: &'a bn_ctx,
    state: Arc<Mutex<ServerState>>,
    filters: Vec<CallbackHandler>,
    routes: Vec<(String, String, CallbackHandler)>,
    request: u64,
    response: u64,
    method: String,
    target: String,
}

impl Dispatch<'_> {
    fn with_state<R>(&self, read: impl FnOnce(&mut ServerState) -> R) -> R {
        read(&mut crate::web::locked(&self.state))
    }

    fn with_request<R>(
        &self,
        read: impl FnOnce(&mut Request) -> Result<R, WebFailure>,
    ) -> Result<R, WebFailure> {
        with_request(Some(self.ctx), self.request, read)
    }

    fn with_response<R>(
        &self,
        change: impl FnOnce(&mut Response) -> Result<R, WebFailure>,
    ) -> Result<R, WebFailure> {
        with_response(Some(self.ctx), self.response, change)
    }

    /// Answers `status`; a response the program committed keeps its own.
    fn answer(&self, status: u16) {
        let _ = self.with_response(|response| response.set_status(status));
    }

    /// The route that serves the request, or the status of a request no
    /// route serves.
    fn route(&self) -> Result<Result<Matched, u16>, WebFailure> {
        let mut found = Err(INTERNAL_ERROR);
        self.with_state(|state| {
            state.dispatch(&self.method, &self.target, |outcome| {
                found = match outcome {
                    RouteOutcome::Matched(route, found) => {
                        Ok((route.method.clone(), route.pattern().to_owned(), found))
                    }
                    RouteOutcome::MethodNotAllowed(_) => Err(METHOD_NOT_ALLOWED),
                    RouteOutcome::NotFound => Err(NOT_FOUND),
                };
            })
        })
        .map_err(|_| WebFailure::ServerNotAccepting)?;
        Ok(found)
    }

    /// Calls `function` with the program's values; `false` when it stopped.
    /// The interpreter runs it in its own program copy, where the handles of
    /// this one mean nothing, so it gets values this library keeps.
    fn call(&self, function: &CallbackHandler) -> bool {
        catch_unwind(AssertUnwindSafe(|| {
            if capture_static_host_table(self.ctx).is_some() {
                return Ok(function.call(Some(self.ctx), self.request, self.response));
            }
            let request = self.with_request(|request| Ok(request.clone()))?;
            let response = self.with_response(|response| Ok(response.clone()))?;
            let request = insert_worker_request(request);
            let response = insert_worker_response(response);
            let completed = function.call(Some(self.ctx), request, response);
            remove_worker_request(request);
            if let Some(answer) = take_worker_response(response) {
                self.with_response(|response| {
                    *response = answer;
                    Ok(())
                })?;
            }
            Ok::<bool, WebFailure>(completed)
        }))
        // A panic and a handle that is gone count as a function that stopped.
        .is_ok_and(|completed| completed.unwrap_or(false))
    }

    /// Calls the filters and, unless one of them committed the answer, the
    /// handler of the route; `false` when one of them stopped.
    fn functions(&self, method: &str, pattern: &str) -> bool {
        for filter in &self.filters {
            if !self.call(filter) {
                return false;
            }
            // A response that is gone cannot take another answer either.
            if self
                .with_response(|response| Ok(response.is_committed()))
                .unwrap_or(true)
            {
                return true;
            }
        }
        let handler = self
            .routes
            .iter()
            .find(|(own, route, _)| own == method && route == pattern);
        if let Some((_, _, handler)) = handler {
            self.call(handler)
        } else {
            self.answer(NOT_FOUND);
            true
        }
    }

    /// Runs the filters and the handler of the route; gives the request id.
    fn matched(
        &self,
        method: &str,
        pattern: &str,
        params: &HashMap<String, String>,
    ) -> Result<Option<String>, WebFailure> {
        let sessions = self.with_state(|state| state.sessions());
        self.with_request(|request| {
            request.params = crate::web::sorted_params(params);
            if let Some(table) = &sessions {
                let cookie = request.cookie(SESSION_COOKIE)?.map(str::to_owned);
                request.session = Some(RequestSession::begin(table, cookie.as_deref()));
            }
            Ok(())
        })?;
        // Without entropy the request goes on, with no `X-Request-ID` and an empty
        // id in the log: the id only names it.
        let id = crate::web_state::new_request_id(&crate::web_state::SystemEntropy).ok();
        if let Some(id) = &id {
            let _ = self.with_response(|response| response.set_header("X-Request-ID", id));
        }
        if !self.functions(method, pattern) {
            self.with_response(|response| {
                response.fail();
                Ok(())
            })?;
            if let Some(id) = &id {
                let _ = self.with_response(|response| response.set_header("X-Request-ID", id));
            }
            self.with_state(|state| state.record_request_failure(false));
        }
        if let Some(session) = self.with_request(|request| Ok(request.session.clone()))? {
            let _ = self.with_response(|response| session.apply(response));
        }
        Ok(id)
    }

    /// Serves a request no route matches: a static mount, or `status`.
    fn unmatched(&self, status: u16) -> Result<(), WebFailure> {
        let mount = self.with_state(|state| {
            let found = state.match_static_mount(&self.target);
            found.map(|(mount, subpath, _)| (mount.clone(), subpath.to_owned()))
        });
        let Some((mount, subpath)) = mount.filter(|_| status == NOT_FOUND) else {
            self.answer(status);
            return Ok(());
        };
        let (none_match, modified_since) = self.with_request(|request| {
            let first = |name: &str| {
                // A header the request does not carry sets no condition.
                let values = request.header(name).ok();
                values.and_then(|values| values.get(0).map(str::to_owned))
            };
            Ok((first("If-None-Match"), first("If-Modified-Since")))
        })?;
        let outcome = crate::web::serve_static_file(
            &mount,
            &self.target,
            &subpath,
            &self.method,
            none_match.as_deref(),
            modified_since.as_deref(),
            crate::web_limits().max_body_bytes,
            &CtxStaticOpener(self.ctx),
        );
        // A response the program committed keeps what it holds.
        let _ = self.with_response(|response| apply_static(outcome, response));
        Ok(())
    }

    fn run(&self) -> Result<(), WebFailure> {
        let started = Instant::now();
        let id = match self.route()? {
            Ok((method, pattern, params)) => self.matched(&method, &pattern, &params)?,
            Err(status) => {
                self.unmatched(status)?;
                None
            }
        };
        let (status, bytes) =
            self.with_response(|response| Ok((response.status, response.body.len())))?;
        self.with_state(|state| {
            state.log_access(AccessLogRecord {
                remote: "-".to_owned(),
                method: self.method.clone(),
                path: self.target.clone(),
                protocol: "HTTP/1.1".to_owned(),
                status: i64::from(status),
                bytes: i64::try_from(bytes).unwrap_or(i64::MAX),
                duration_ms: crate::web::elapsed_ms(started),
                // Empty: the request got no id, as above.
                request_id: id.unwrap_or_default(),
                ..AccessLogRecord::default()
            });
        });
        Ok(())
    }
}

void_member!(
    bn_web_server_dispatch(handle: u64, request: u64, response: u64),
    "Server.Dispatch",
    |ctx| {
        let (method, target) = with_request(Some(ctx), request, |request| {
            Ok((request.method.clone(), request.target.path.clone()))
        })?;
        let dispatch = with(ctx, handle, |server: &mut ServerValue| {
            Ok(Dispatch {
                ctx,
                state: Arc::clone(&server.0.state),
                filters: server.0.filters.clone(),
                routes: server.0.routes.clone(),
                request,
                response,
                method,
                target,
            })
        })?;
        Ok(dispatch.run()?)
    }
);
