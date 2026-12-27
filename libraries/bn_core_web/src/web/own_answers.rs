// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What the server answers itself, when no filter or handler does. The network
//! and `Server.Dispatch` both take it from here, so they answer alike.

use super::{Response, RouteOutcome, StaticServeOutcome};
use crate::catalog::text;
use crate::web_error::WebFailure;

const NO_CONTENT: u16 = 204;
const NOT_MODIFIED: u16 = 304;
const BAD_REQUEST: u16 = 400;
const FORBIDDEN: u16 = 403;
const NOT_FOUND: u16 = 404;
const METHOD_NOT_ALLOWED: u16 = 405;
const PAYLOAD_TOO_LARGE: u16 = 413;
const TOO_MANY_REQUESTS: u16 = 429;
const REQUEST_HEADERS_TOO_LARGE: u16 = 431;
const INTERNAL_ERROR: u16 = 500;
const SERVICE_UNAVAILABLE: u16 = 503;

/// The least a client waits after a refusal, in seconds.
const RETRY_AFTER: &str = "1";

/// An answer of the server; it fails on a response already committed or closed.
#[derive(Debug)]
pub enum OwnAnswer {
    /// The client is past its rate limit.
    RateLimited,
    TooManyCookies,
    /// The server has no place for more pending work, or stops.
    Unavailable,
    NotFound,
    /// The path has routes, for these methods only.
    OtherMethods(String),
    /// `OPTIONS` of a path with routes for these methods.
    Options(String),
    Static(StaticServeOutcome),
}

impl OwnAnswer {
    /// The answer to a request of `method` that no route took; `None` for one
    /// that a route did.
    #[must_use]
    pub fn without_route(method: &str, outcome: &RouteOutcome<'_>) -> Option<Self> {
        match outcome {
            RouteOutcome::Matched(_, _) => None,
            RouteOutcome::NotFound => Some(Self::NotFound),
            RouteOutcome::MethodNotAllowed(methods) if method == "OPTIONS" => {
                Some(Self::Options(methods.join(", ")))
            }
            RouteOutcome::MethodNotAllowed(methods) => Some(Self::OtherMethods(methods.join(", "))),
        }
    }

    pub fn write_to(self, response: &mut Response) -> Result<(), WebFailure> {
        let mut say = |status: u16, body: &str| {
            response.set_status(status)?;
            response.write(body)
        };
        match self {
            Self::RateLimited => {
                say(
                    TOO_MANY_REQUESTS,
                    crate::catalog::text("server.rate_limited"),
                )?;
                response.set_header("Retry-After", RETRY_AFTER)
            }
            Self::TooManyCookies => say(REQUEST_HEADERS_TOO_LARGE, text("server.too_many_cookies")),
            Self::Unavailable => say(SERVICE_UNAVAILABLE, ""),
            Self::NotFound => say(NOT_FOUND, text("server.not_found")),
            Self::OtherMethods(methods) => {
                say(METHOD_NOT_ALLOWED, text("server.method_not_allowed"))?;
                response.set_header("Allow", &methods)
            }
            Self::Options(methods) => {
                say(NO_CONTENT, "")?;
                response.set_header("Allow", &methods)
            }
            Self::Static(outcome) => write_static(outcome, response),
        }
    }
}

fn write_static(outcome: StaticServeOutcome, response: &mut Response) -> Result<(), WebFailure> {
    let (status, body) = match outcome {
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
            response.set_header("ETag", &etag)?;
            response.set_header("Last-Modified", &last_modified)?;
            if body.is_empty() && content_length > 0 {
                // The answer to `HEAD`.
                response.announce_length(content_length);
            }
            // As it is on the disk: a file need not be text.
            response.body.extend_from_slice(&body);
            return Ok(());
        }
        StaticServeOutcome::NotModified {
            etag,
            last_modified,
        } => {
            response.set_status(NOT_MODIFIED)?;
            response.set_header("ETag", &etag)?;
            return response.set_header("Last-Modified", &last_modified);
        }
        StaticServeOutcome::MethodNotAllowed => {
            let methods = text("header.static_methods").to_owned();
            return OwnAnswer::OtherMethods(methods).write_to(response);
        }
        StaticServeOutcome::NotFound => return OwnAnswer::NotFound.write_to(response),
        StaticServeOutcome::BadRequest(reason) => (BAD_REQUEST, reason),
        StaticServeOutcome::PayloadTooLarge => (PAYLOAD_TOO_LARGE, text("server.static_too_large")),
        StaticServeOutcome::Forbidden => (FORBIDDEN, text("server.forbidden")),
        // The cause may name a file, so the client does not get it.
        StaticServeOutcome::InternalError(_) => (INTERNAL_ERROR, text("server.internal_error")),
    };
    response.set_status(status)?;
    response.write(body)
}
