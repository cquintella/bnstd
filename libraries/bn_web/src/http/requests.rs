// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What a server does with one request, from its head to its answer: the limits
//! of the client and of the head, the body, the route, the session, then the
//! handler or a file (`bnweb.md`, "Server lifecycle").

use std::sync::{Arc, Mutex};
use std::task::Poll;

use hyper::{Request, Response, StatusCode, body::Bytes};

use super::answer::Answer;
use super::{
    BodyRefusal, Handler, apply_default_security_headers, own_answer, read_body, response,
    run_on_queue, run_serially, serve_mount, server_stopping,
};
use crate::web::{
    InProgress, OwnAnswer, RouteOutcome, Seat, Served, ServerState, StopPhase, Unsent,
};
use crate::web_error::WebFailure;

/// What answers the requests of one connection.
pub(super) struct Requests {
    pub(super) peer: Option<std::net::IpAddr>,
    pub(super) is_secure: bool,
    pub(super) state: Arc<Mutex<ServerState>>,
    pub(super) seat: Arc<Seat>,
    pub(super) handler: Option<Handler>,
    pub(super) options: crate::web::ServerOptions,
    /// When the connection ends, and with it the time of a handler.
    pub(super) deadline: tokio::time::Instant,
    pub(super) serial_gate: Arc<tokio::sync::Semaphore>,
    pub(super) running: Arc<crate::web::HandlerTasks>,
    pub(super) stop_notice: crate::web::StopNotice,
    /// Held while a file is read for this connection.
    pub(super) reading: tokio::sync::Mutex<()>,
}

/// The answer the server gives in place of the handler's.
type Refusal = Box<Response<Bytes>>;

fn refusal(status: StatusCode, key: &str) -> Refusal {
    Box::new(response(status, crate::catalog::text(key)))
}

/// A request that arrived whole, and what its body holds of the bytes the
/// server may keep.
struct Whole {
    head: hyper::http::request::Parts,
    body: Vec<u8>,
    share: bn_provider_abi::budget::Share,
}

impl Requests {
    /// The answer to `request`, with the headers every answer carries, logged;
    /// `served` ends when it is sent.
    pub(super) async fn answer(
        &self,
        request: Request<hyper::body::Incoming>,
        served: Served,
    ) -> Response<Answer> {
        let started = std::time::Instant::now();
        let request_id = crate::web_state::new_request_id(&crate::web_state::SystemEntropy).ok();
        let method = request.method().as_str().to_string();
        let path = request.uri().path().to_string();
        let protocol = match request.version() {
            hyper::Version::HTTP_2 => "HTTP/2",
            _ => "HTTP/1.1",
        };
        let remote = self
            .peer
            .map_or_else(|| "-".to_owned(), |addr| addr.to_string());
        let (mut response, unsent) = match self.respond(request).await {
            Ok((response, unsent)) => (response, Some(unsent)),
            Err(refusal) => (*refusal, None),
        };
        // An identifier has hexadecimal digits only, so it is always a header.
        if let Some(value) = request_id
            .as_deref()
            .and_then(|id| hyper::header::HeaderValue::from_str(id).ok())
        {
            response.headers_mut().insert("x-request-id", value);
        }
        apply_default_security_headers(&mut response, self.is_secure);
        let status = response.status().as_u16();
        let body_bytes = response.body().len();
        crate::web::locked(&self.state).log_access(crate::web::AccessLogRecord {
            remote,
            method,
            path,
            protocol: protocol.to_owned(),
            status: i64::from(status),
            bytes: i64::try_from(body_bytes).unwrap_or(i64::MAX),
            duration_ms: crate::web::elapsed_ms(started),
            request_id: request_id.unwrap_or_default(),
            ..crate::web::AccessLogRecord::default()
        });
        response.map(|body| Answer::new(body, served, unsent))
    }

    async fn respond(
        &self,
        request: Request<hyper::body::Incoming>,
    ) -> Result<(Response<Bytes>, Unsent), Refusal> {
        let (head, body) = request.into_parts();
        let peer = self.admit(&head)?;
        let (body, share) = self.receive(body).await?;
        // The request is whole: from here to its answer the connection keeps its place.
        let Some(_answering) = self.seat.answering() else {
            return Err(Box::new(server_stopping()));
        };
        let (mut request, target) = self.web_request(peer, Whole { head, body, share })?;
        let (_in_progress, unrouted) = self.route(&mut request)?;
        self.begin_session(&mut request)?;
        let Some(unrouted) = unrouted else {
            let response = self.run(request).await;
            return self.hold(response);
        };
        // One file at a time for each connection, held before the next is read, so
        // the files being read count in the limit too.
        let _reading = self.reading.lock().await;
        let response = self.serve_file(request, target, unrouted).await;
        self.hold(response)
    }

    /// `response`, its body counted until the client took it.
    fn hold(&self, response: Response<Bytes>) -> Result<(Response<Bytes>, Unsent), Refusal> {
        let bytes = response.body().len();
        let unsent = crate::web::locked(&self.state).hold_answer(&self.seat, bytes);
        unsent
            .map(|unsent| (response, unsent))
            .ok_or_else(|| Box::new(server_stopping()))
    }

    /// The address the request came from, once its client and its head are within
    /// the limits.
    fn admit(&self, head: &hyper::http::request::Parts) -> Result<std::net::IpAddr, Refusal> {
        let Some(peer) = self.peer else {
            return Err(refusal(StatusCode::BAD_REQUEST, "request.no_peer"));
        };
        // Counted before any other work, so nothing a client asks for is free.
        let forwarded = head
            .headers
            .get_all("x-forwarded-for")
            .iter()
            .next_back()
            .and_then(|value| value.to_str().ok());
        let client =
            crate::web::effective_client_address(peer, forwarded, self.options.trusted_proxy);
        if !crate::web::locked(&self.state).admit_client(client) {
            return Err(Box::new(own_answer(OwnAnswer::RateLimited)));
        }
        let header_bytes = head
            .headers
            .iter()
            .map(|(name, value)| name.as_str().len().saturating_add(value.as_bytes().len()))
            .sum::<usize>();
        if head.headers.len() > self.options.max_header_fields
            || header_bytes > self.options.max_header_bytes
            || head.uri.to_string().len() > self.options.max_target_bytes
        {
            return Err(refusal(
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                "request.head_bounds",
            ));
        }
        Ok(peer)
    }

    /// The whole body, within its time and its bounds, unless `Stop` begins first.
    async fn receive(
        &self,
        body: hyper::body::Incoming,
    ) -> Result<(Vec<u8>, bn_provider_abi::budget::Share), Refusal> {
        let mut share = crate::web::locked(&self.state).body_share();
        let received = {
            let mut read = std::pin::pin!(tokio::time::timeout(
                std::time::Duration::from_millis(self.options.body_read_ms),
                read_body(body, self.options.max_body_bytes, &mut share),
            ));
            let stop_notice = self.stop_notice.clone();
            let mut stop_begins = std::pin::pin!(stop_notice.reached(StopPhase::Draining));
            std::future::poll_fn(|context| match read.as_mut().poll(context) {
                Poll::Ready(read) => Poll::Ready(Some(read)),
                Poll::Pending => stop_begins.as_mut().poll(context).map(|()| None),
            })
            .await
        };
        let Some(received) = received else {
            return Err(Box::new(server_stopping()));
        };
        match received {
            Ok(Ok(body)) => Ok((body, share)),
            Ok(Err(BodyRefusal::Invalid)) => {
                Err(refusal(StatusCode::BAD_REQUEST, "request.body_invalid"))
            }
            Ok(Err(BodyRefusal::TooLarge(limit))) => {
                let too_large = WebFailure::TooLarge {
                    what: crate::web_error::SizeLimit::RequestBody,
                    limit,
                };
                Err(Box::new(response(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    &too_large.message(),
                )))
            }
            Ok(Err(BodyRefusal::ServerFull)) => {
                self.record_failure(false);
                Err(refusal(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "server.bodies_in_flight",
                ))
            }
            Err(_) => Err(refusal(StatusCode::REQUEST_TIMEOUT, "request.body_timeout")),
        }
    }

    /// The request a handler takes, and its target as the client wrote it.
    fn web_request(
        &self,
        peer: std::net::IpAddr,
        whole: Whole,
    ) -> Result<(crate::web::Request, String), Refusal> {
        let refuse = |key| refusal(StatusCode::BAD_REQUEST, key);
        let Whole { head, body, share } = whole;
        let body = String::from_utf8(body).map_err(|_| refuse("request.body_not_utf8"))?;
        let target = head
            .uri
            .path_and_query()
            .map_or_else(|| head.uri.path().to_owned(), ToString::to_string);
        let headers = head
            .headers
            .iter()
            .map(|(name, value)| Ok((name.as_str().to_owned(), value.to_str()?.to_owned())))
            .collect::<Result<Vec<_>, hyper::header::ToStrError>>()
            .map_err(|_| refuse("request.header_invalid"))?;
        let mut request =
            crate::web::Request::new(head.method.as_str(), &target, headers, &body, peer)
                .map_err(|_| refuse("request.invalid"))?;
        request.secure = self.is_secure;
        request.trusted_proxy = self.options.trusted_proxy;
        request.body_share = Some(Arc::new(share));
        Ok((request, target))
    }

    /// Finds the route of `request` and gives it its parameters; the answer it
    /// gets when none matches.
    fn route(
        &self,
        request: &mut crate::web::Request,
    ) -> Result<(InProgress, Option<OwnAnswer>), Refusal> {
        let mut params = Vec::new();
        let mut unrouted = None;
        let path = request.target.path.as_str();
        let method = request.method.as_str();
        let accepted = InProgress::begin(&self.state, method, path, |outcome| {
            unrouted = OwnAnswer::without_route(method, &outcome);
            if let RouteOutcome::Matched(_, found) = &outcome {
                params = crate::web::sorted_params(found);
            }
        });
        let Some(in_progress) = accepted else {
            return Err(Box::new(own_answer(OwnAnswer::Unavailable)));
        };
        request.params = params;
        Ok((in_progress, unrouted))
    }

    /// Gives `request` the session its cookie names, when the server keeps them.
    fn begin_session(&self, request: &mut crate::web::Request) -> Result<(), Refusal> {
        let sessions = crate::web::locked(&self.state).sessions();
        if let Some(table) = &sessions {
            let cookie = request
                .cookie(crate::web::sessions::SESSION_COOKIE)
                .map_err(|_| Box::new(own_answer(OwnAnswer::TooManyCookies)))?;
            let session = crate::web::sessions::RequestSession::begin(table, cookie);
            request.session = Some(session);
        }
        Ok(())
    }

    /// The answer of the handler.
    async fn run(&self, request: crate::web::Request) -> Response<Bytes> {
        let Some(handler) = self.handler.clone() else {
            return response(StatusCode::OK, "");
        };
        let queue = crate::web::locked(&self.state).queue();
        if let Some(queue) = queue {
            return run_on_queue(
                &queue,
                handler,
                request,
                &self.state,
                self.deadline,
                &self.running,
            )
            .await;
        }
        run_serially(
            handler,
            request,
            &self.state,
            self.deadline,
            &self.serial_gate,
            &self.running,
        )
        .await
    }

    /// The file a static directory has for a request without a route, or `unrouted`.
    async fn serve_file(
        &self,
        request: crate::web::Request,
        target: String,
        unrouted: OwnAnswer,
    ) -> Response<Bytes> {
        let mounted = crate::web::locked(&self.state)
            .match_static_mount(request.target.path.as_str())
            .map(|(mount, subpath, opener)| {
                (mount.clone(), subpath.to_owned(), Arc::clone(opener))
            });
        let Some((mount, subpath, opener)) = mounted else {
            return own_answer(unrouted);
        };
        serve_mount(
            mount,
            target,
            subpath,
            request,
            self.options.max_body_bytes,
            opener,
        )
        .await
    }

    fn record_failure(&self, timed_out: bool) {
        crate::web::locked(&self.state).record_request_failure(timed_out);
    }
}
