// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb` `Error`s (`language/0.6/bnweb.md` "Errors"), one producer for both
//! backends: the interpreter turns a [`WebFailure`] into an `Error` value,
//! and native tooling uses the same code and message definitions.

use bn_provider_abi::budget::Exceeded;

use crate::catalog::generated::web as txt;
use crate::codes as web;

/// Why a `BNWeb` operation failed.
/// What a size limit bounds, named in the message of [`WebFailure::TooLarge`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SizeLimit {
    RequestBody,
    ResponseBody,
    ResponseHeaders,
    Query,
    /// The `maximum` a program passes to a body reader.
    BodyMaximum,
    TlsMaterial,
}

impl From<Exceeded> for WebFailure {
    fn from(exceeded: Exceeded) -> Self {
        let (key, limit) = match exceeded {
            Exceeded::Bytes(limit) => ("limit.bytes.message", limit),
            Exceeded::Items(limit) => ("limit.items.message", limit),
            Exceeded::Depth(limit) => ("limit.nesting.message", limit),
        };
        let message = crate::catalog::fill(key, &[("limit", &limit)]);
        match exceeded {
            Exceeded::Bytes(_) => Self::BodyLimitExceeded(message),
            Exceeded::Items(_) | Exceeded::Depth(_) => Self::LimitExceeded(message),
        }
    }
}

impl SizeLimit {
    const fn message_key(self) -> &'static str {
        match self {
            Self::RequestBody => "limit.request_body.message",
            Self::ResponseBody => "limit.response_body.message",
            Self::ResponseHeaders => "limit.response_headers.message",
            Self::Query => "limit.query.message",
            Self::BodyMaximum => "limit.body_maximum.message",
            Self::TlsMaterial => "limit.tls_material.message",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WebFailure {
    // 1: INVALID_ARGUMENT
    /// Generic or detailed invalid argument.
    InvalidArgument(String),
    /// Method outside standard HTTP methods.
    UnsupportedMethod(String),
    /// Status code outside 100..599.
    InvalidStatus(i128),
    /// Malformed or unsupported URL.
    InvalidUrl(String),
    /// Invalid header name or value.
    InvalidHeader(String),
    /// Invalid route pattern or method.
    InvalidRoute(String),
    /// Cookie age cannot be negative.
    NegativeCookieAge,
    /// `SameSite` policy string is not Strict, Lax, or None.
    InvalidSameSite,
    /// `SameSite=None` requires Secure cookie attribute.
    SameSiteNoneRequiresSecure,
    /// A `Secure` cookie set on a response that did not arrive over TLS.
    SecureCookieOverCleartext,
    /// Session idle timeout is invalid (<= 0 or > 30 minutes).
    InvalidSessionIdleTimeout,
    /// Session store capacity is invalid (0 or > 10,000).
    InvalidSessionCapacity,
    /// Filter argument must be a FUNCTION value.
    FilterMustBeFunction,
    /// Route handler argument must be a FUNCTION value.
    RouteHandlerMustBeFunction,
    /// CIDR string or prefix is invalid.
    InvalidCidr(String),
    /// Cookie name/value/domain/path exceeded bounds.
    InvalidCookieBounds,
    /// Scraper selector is unsupported.
    UnsupportedSelector(String),
    /// Scraper HTML source is malformed.
    MalformedHtml,
    /// Server options outside limits.
    InvalidServerOptions,
    /// Server is already started.
    ServerAlreadyStarted,

    // 2: NOT_FOUND
    /// Requested entity was not found.
    NotFound(String),
    /// Cookie not found in jar.
    CookieNotFound,
    /// The matched route has no such `:name` parameter.
    RouteParameterNotFound,
    /// The request carries no cookie with that name.
    RequestCookieNotFound,
    /// `Request.Session` on a server without `UseSessions`.
    SessionsNotEnabled,
    /// `Session.Get` or `Remove` of a key the session does not hold.
    SessionKeyNotFound,
    /// A session key outside 1..128 bytes or a value past 4096 bytes.
    InvalidSessionEntry,
    /// A session already holds 64 keys.
    SessionKeyLimit,
    /// Session identifier not found or expired.
    SessionNotFound,
    /// Header not found in response.
    HeaderNotFound(String),
    /// Route not matched.
    RouteNotFound(String),
    /// Scraper selector did not match.
    SelectorNoMatch,

    // 3: OUT_OF_RANGE
    /// Collection index out of bounds.
    IndexOutOfRange { index: i128, count: usize },
    /// General out-of-range error.
    OutOfRange(String),

    // 4: LIMIT
    /// Limit exceeded.
    LimitExceeded(String),
    /// Server filter limit (64) reached.
    FilterLimitExceeded,
    /// Request or response body exceeded limit.
    BodyLimitExceeded(String),
    /// A size above its configured limit, in bytes.
    TooLarge { what: SizeLimit, limit: usize },
    /// Egress redirect limit exceeded.
    RedirectLimitExceeded,
    /// Headers size or count exceeded limit.
    HeaderLimitExceeded,
    /// Session value exceeded 8 KiB.
    SessionValueTooLarge,

    // 5: CLOSED
    /// Resource is closed.
    Closed(String),
    /// Server is not accepting requests (stopping, stopped, or not started).
    ServerNotAccepting,
    /// Server is stopping or closed.
    ServerStoppingOrClosed,
    /// Response was already committed or closed.
    ResponseCommittedOrClosed,
    /// Response is closed.
    ResponseClosed,

    // 6: TIMEOUT
    /// Timeout exceeded.
    Timeout(String),
    /// HTTP handshake timed out.
    HandshakeTimeout,
    /// Server listener join timed out.
    ListenerJoinTimeout,
    /// Server worker drain timed out.
    WorkerDrainTimeout,

    // 7: EGRESS_DENIED
    /// Destination IP or redirect denied by egress policy.
    EgressDenied(String),
    /// SSRF policy denied local or private address.
    SsrfDenied(String),

    // 8: HTTP_FAILED
    /// Outbound request failed.
    HttpFailed(String),
    /// TLS handshake failed.
    TlsHandshakeFailed(String),
    /// Connection to remote destination failed.
    ConnectionFailed(String),
    /// Destination host resolved to no IP addresses.
    NoResolvedAddresses,
    /// Redirect response lacked Location header.
    MissingRedirectLocation,
    /// Inbound request dispatch failed.
    RequestDispatchFailed,
    /// Server listener thread join failed.
    ListenerJoinFailed,

    // 9: UNAVAILABLE
    /// Feature or provider is unavailable in this build.
    Unavailable(String),
    /// Named provider is unavailable.
    ProviderUnavailable(&'static str),
    /// Server internal state mutex is unavailable.
    ServerStateUnavailable,

    // 10: HTTP_STATUS
    /// Unexpected HTTP status code outside 200..299.
    HttpStatus(i128),

    // 11: ALREADY_EXISTS
    /// Destination file already exists and overwrite was not requested.
    AlreadyExists(String),

    // 12: UNSUPPORTED_ENCODING
    /// Response body Content-Encoding is not supported.
    UnsupportedEncoding(String),

    // 14: DNS_FAILED
    /// DNS resolution error.
    DnsFailed(String),

    // 17: REDIRECT_FAILED
    /// Redirect refused or malformed (downgrade, 305, invalid Location).
    RedirectFailed(String),

    // 20: BIND_FAILED
    /// Server failed to bind address/port.
    BindFailed(String),

    // 24: FILE_FAILED
    /// File I/O failure through HOST.FileSystem.
    FileFailed(String),
}

impl WebFailure {
    /// `Error.Code`.
    #[must_use]
    pub const fn code(&self) -> i32 {
        match self {
            Self::InvalidArgument(_)
            | Self::UnsupportedMethod(_)
            | Self::InvalidStatus(_)
            | Self::InvalidHeader(_)
            | Self::InvalidRoute(_)
            | Self::NegativeCookieAge
            | Self::InvalidSameSite
            | Self::SameSiteNoneRequiresSecure
            | Self::SecureCookieOverCleartext
            | Self::InvalidSessionIdleTimeout
            | Self::InvalidSessionCapacity
            | Self::FilterMustBeFunction
            | Self::RouteHandlerMustBeFunction
            | Self::InvalidCidr(_)
            | Self::InvalidCookieBounds
            | Self::InvalidServerOptions
            | Self::InvalidSessionEntry => web::INVALID_ARGUMENT,

            Self::NotFound(_)
            | Self::CookieNotFound
            | Self::RouteParameterNotFound
            | Self::RequestCookieNotFound
            | Self::SessionNotFound
            | Self::SessionKeyNotFound
            | Self::HeaderNotFound(_)
            | Self::RouteNotFound(_)
            | Self::SelectorNoMatch => web::NOT_FOUND,

            Self::IndexOutOfRange { .. } | Self::OutOfRange(_) => web::OUT_OF_RANGE,

            Self::LimitExceeded(_)
            | Self::FilterLimitExceeded
            | Self::HeaderLimitExceeded
            | Self::SessionValueTooLarge
            | Self::SessionKeyLimit => web::LIMIT,

            Self::Closed(_)
            | Self::ServerNotAccepting
            | Self::ServerStoppingOrClosed
            | Self::ResponseClosed => web::CLOSED,

            Self::Timeout(_)
            | Self::HandshakeTimeout
            | Self::ListenerJoinTimeout
            | Self::WorkerDrainTimeout => web::TIMEOUT,

            Self::EgressDenied(_)
            | Self::SsrfDenied(_)
            | Self::HttpFailed(_)
            | Self::RequestDispatchFailed
            | Self::ListenerJoinFailed => web::HTTP_FAILED,

            Self::Unavailable(_)
            | Self::ProviderUnavailable(_)
            | Self::ServerStateUnavailable
            | Self::SessionsNotEnabled => web::UNAVAILABLE,

            Self::HttpStatus(_) => web::HTTP_STATUS,
            Self::AlreadyExists(_) => web::ALREADY_EXISTS,
            Self::UnsupportedEncoding(_) => web::UNSUPPORTED_ENCODING,
            Self::InvalidUrl(_) => web::INVALID_URL,
            Self::NoResolvedAddresses | Self::DnsFailed(_) => web::DNS_FAILED,
            Self::ConnectionFailed(_) => web::CONNECTION_FAILED,
            Self::TlsHandshakeFailed(_) => web::TLS_FAILED,
            Self::MissingRedirectLocation | Self::RedirectFailed(_) => web::REDIRECT_FAILED,
            Self::RedirectLimitExceeded => web::TOO_MANY_REDIRECTS,
            Self::BodyLimitExceeded(_) | Self::TooLarge { .. } => web::BODY_TOO_LARGE,
            Self::BindFailed(_) => web::BIND_FAILED,
            Self::ServerAlreadyStarted => web::ALREADY_STARTED,
            Self::ResponseCommittedOrClosed => web::RESPONSE_COMMITTED,
            Self::MalformedHtml | Self::UnsupportedSelector(_) => web::PARSE_FAILED,
            Self::FileFailed(_) => web::FILE_FAILED,
        }
    }

    /// `Error.Message`: what failed.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::InvalidArgument(reason)
            | Self::InvalidUrl(reason)
            | Self::InvalidHeader(reason)
            | Self::InvalidRoute(reason)
            | Self::InvalidCidr(reason)
            | Self::NotFound(reason)
            | Self::HeaderNotFound(reason)
            | Self::RouteNotFound(reason)
            | Self::OutOfRange(reason)
            | Self::LimitExceeded(reason)
            | Self::BodyLimitExceeded(reason)
            | Self::Closed(reason)
            | Self::Timeout(reason)
            | Self::EgressDenied(reason)
            | Self::SsrfDenied(reason)
            | Self::HttpFailed(reason)
            | Self::TlsHandshakeFailed(reason)
            | Self::ConnectionFailed(reason)
            | Self::Unavailable(reason)
            | Self::DnsFailed(reason)
            | Self::RedirectFailed(reason)
            | Self::BindFailed(reason)
            | Self::FileFailed(reason) => reason.clone(),

            Self::UnsupportedMethod(m) => {
                crate::catalog::fill("method.unsupported.message", &[("method", m)])
            }
            Self::InvalidStatus(s) => {
                format!("status {s} outside valid HTTP status range 100..599")
            }
            Self::NegativeCookieAge => "negative cookie age".into(),
            Self::InvalidSameSite => "invalid SameSite policy".into(),
            Self::SameSiteNoneRequiresSecure => "SameSite=None requires Secure".into(),
            Self::SecureCookieOverCleartext => {
                crate::catalog::text("cookie.secure_cleartext.message").into()
            }
            Self::InvalidSessionIdleTimeout => "invalid session idle timeout".into(),
            Self::InvalidSessionCapacity => "invalid session capacity".into(),
            Self::FilterMustBeFunction => "filter must be a FUNCTION".into(),
            Self::RouteHandlerMustBeFunction => "route handler must be a FUNCTION".into(),
            Self::InvalidCookieBounds => "invalid cookie bounds".into(),
            Self::UnsupportedSelector(s) => {
                crate::catalog::fill("selector.unsupported.message", &[("selector", s)])
            }
            Self::MalformedHtml => "malformed HTML".into(),
            Self::InvalidServerOptions => "invalid server options".into(),
            Self::ServerAlreadyStarted => "server is already started".into(),

            Self::CookieNotFound => "cookie not found".into(),
            Self::RouteParameterNotFound => {
                crate::catalog::text("route.param_missing.message").into()
            }
            Self::RequestCookieNotFound => {
                crate::catalog::text("request.cookie_missing.message").into()
            }
            Self::SessionsNotEnabled => crate::catalog::text("session.disabled.message").into(),
            Self::SessionKeyNotFound => crate::catalog::text("session.key_missing.message").into(),
            Self::InvalidSessionEntry => crate::catalog::text("session.invalid_entry").into(),
            Self::SessionKeyLimit => crate::catalog::text("session.key_limit").into(),
            Self::SessionNotFound => "session not found".into(),
            Self::SelectorNoMatch => "selector did not match".into(),

            Self::IndexOutOfRange { index, count } => {
                format!("index {index} is outside collection (count {count})")
            }

            Self::FilterLimitExceeded => "filter limit exceeded".into(),
            Self::TooLarge { what, limit } => {
                crate::catalog::fill(what.message_key(), &[("limit", &limit.to_string())])
            }
            Self::RedirectLimitExceeded => "redirect limit exceeded".into(),
            Self::HeaderLimitExceeded => "headers exceed declared limit".into(),
            Self::SessionValueTooLarge => "session value too large".into(),

            Self::ServerNotAccepting => "server is not accepting requests".into(),
            Self::ServerStoppingOrClosed => "server is stopping or closed".into(),
            Self::ResponseCommittedOrClosed => "response is already committed or closed".into(),
            Self::ResponseClosed => "response is closed".into(),

            Self::HandshakeTimeout => "HTTP handshake timed out".into(),
            Self::ListenerJoinTimeout => "server listener join timed out".into(),
            Self::WorkerDrainTimeout => "server worker drain timed out".into(),

            Self::NoResolvedAddresses => "URL resolved to no addresses".into(),
            Self::MissingRedirectLocation => "redirect response missing Location".into(),
            Self::RequestDispatchFailed => "request dispatch failed".into(),
            Self::ListenerJoinFailed => "server listener join failed".into(),

            Self::ProviderUnavailable(p) => format!("{p} provider unavailable"),
            Self::ServerStateUnavailable => crate::catalog::text("server.state_unavailable").into(),

            Self::HttpStatus(s) => crate::catalog::fill(
                "transfer.http_status.message",
                &[("status", &s.to_string())],
            ),
            Self::AlreadyExists(p) => {
                crate::catalog::fill("transfer.already_exists.message", &[("path", p)])
            }
            Self::UnsupportedEncoding(e) => {
                crate::catalog::fill("transfer.unsupported_encoding.message", &[("encoding", e)])
            }
        }
    }

    /// `Error.Cause`: the violated rule or underlying cause.
    #[must_use]
    #[allow(clippy::too_many_lines)] // One arm per failure, like `message`.
    pub fn cause(&self) -> String {
        match self {
            Self::InvalidArgument(reason)
            | Self::InvalidUrl(reason)
            | Self::InvalidHeader(reason)
            | Self::InvalidRoute(reason)
            | Self::InvalidCidr(reason)
            | Self::NotFound(reason)
            | Self::HeaderNotFound(reason)
            | Self::RouteNotFound(reason)
            | Self::OutOfRange(reason)
            | Self::LimitExceeded(reason)
            | Self::BodyLimitExceeded(reason)
            | Self::Closed(reason)
            | Self::Timeout(reason)
            | Self::EgressDenied(reason)
            | Self::SsrfDenied(reason)
            | Self::HttpFailed(reason)
            | Self::TlsHandshakeFailed(reason)
            | Self::ConnectionFailed(reason)
            | Self::Unavailable(reason) => reason.clone(),

            Self::UnsupportedMethod(_) => {
                "HTTP method must be GET, POST, PUT, PATCH, DELETE, or HEAD".into()
            }
            Self::InvalidStatus(_) => "HTTP status code must be from 100 through 599".into(),
            Self::NegativeCookieAge => "cookie max age must be non-negative".into(),
            Self::InvalidSameSite => "SameSite policy must be Strict, Lax, or None".into(),
            Self::SameSiteNoneRequiresSecure => {
                "SameSite=None cookies must also declare the Secure attribute".into()
            }
            Self::SecureCookieOverCleartext => {
                crate::catalog::text("cookie.secure_cleartext.cause").into()
            }
            Self::InvalidSessionIdleTimeout => {
                "session idle timeout must be between 1 ms and 30 minutes".into()
            }
            Self::InvalidSessionCapacity => "session capacity must be between 1 and 10000".into(),
            Self::FilterMustBeFunction => "server filters must be typed function references".into(),
            Self::RouteHandlerMustBeFunction => {
                "route handlers must be typed function references".into()
            }
            Self::InvalidCookieBounds => {
                "cookie name, value, domain, or path exceeded bounds".into()
            }
            Self::UnsupportedSelector(_) => {
                "selectors must be non-empty alphanumeric tags excluding script".into()
            }
            Self::MalformedHtml => "HTML markup could not be parsed".into(),
            Self::InvalidServerOptions => {
                "server options exceed permitted configuration limits".into()
            }
            Self::ServerAlreadyStarted => "server cannot be started while already running".into(),

            Self::CookieNotFound => {
                "the cookie does not exist in this jar for the given path".into()
            }
            Self::RouteParameterNotFound => {
                crate::catalog::text("route.param_missing.cause").into()
            }
            Self::RequestCookieNotFound => {
                crate::catalog::text("request.cookie_missing.cause").into()
            }
            Self::SessionsNotEnabled => crate::catalog::text("session.disabled.cause").into(),
            Self::SessionKeyNotFound => crate::catalog::text("session.key_missing.cause").into(),
            Self::InvalidSessionEntry => crate::catalog::text("session.invalid_entry.cause").into(),
            Self::SessionKeyLimit => crate::catalog::text("session.key_limit.cause").into(),
            Self::SessionNotFound => "the session does not exist or has expired".into(),
            Self::SelectorNoMatch => {
                "the selector did not match any element in the HTML document".into()
            }

            Self::IndexOutOfRange { .. } => {
                "the collection index is outside the valid range".into()
            }

            Self::FilterLimitExceeded => "a server may register at most 64 filters".into(),
            Self::TooLarge { limit, .. } => {
                crate::catalog::fill("limit.cause", &[("limit", &limit.to_string())])
            }
            Self::RedirectLimitExceeded => {
                "the request exceeded the maximum number of allowed redirects".into()
            }
            Self::HeaderLimitExceeded => {
                "total header size or count exceeded permitted bounds".into()
            }
            Self::SessionValueTooLarge => "session values must not exceed 8192 bytes".into(),

            Self::ServerNotAccepting => {
                "the server is not currently running or accepting inbound connections".into()
            }
            Self::ServerStoppingOrClosed => "the server is stopping or has closed".into(),
            Self::ResponseCommittedOrClosed => {
                "a committed or closed response cannot be modified".into()
            }
            Self::ResponseClosed => "the response stream has been closed".into(),

            Self::HandshakeTimeout => {
                "the remote host did not complete the HTTP handshake in time".into()
            }
            Self::ListenerJoinTimeout => "the server listener thread did not exit in time".into(),
            Self::WorkerDrainTimeout => "server worker tasks did not finish within timeout".into(),

            Self::NoResolvedAddresses => {
                "DNS resolution yielded no IP addresses for the target".into()
            }
            Self::MissingRedirectLocation => {
                "a 3xx redirect response did not include a Location header".into()
            }
            Self::RequestDispatchFailed => "an error occurred while dispatching the request".into(),
            Self::ListenerJoinFailed => "the server listener thread panicked or failed".into(),

            Self::ProviderUnavailable(p) => {
                format!("the {p} provider is not available on this platform or build")
            }
            Self::ServerStateUnavailable => "could not acquire internal server state lock".into(),

            Self::HttpStatus(_) => crate::catalog::text("transfer.http_status.cause").into(),
            Self::AlreadyExists(_) => crate::catalog::text("transfer.already_exists.cause").into(),
            Self::UnsupportedEncoding(_) => {
                crate::catalog::text("transfer.unsupported_encoding.cause").into()
            }
            Self::DnsFailed(_) => txt::MSG_DNS_RESOLUTION_FAILED_FOR_THE_TARGET_HOST.into(),
            Self::RedirectFailed(_) => txt::MSG_THE_HTTP_REDIRECT_COULD_NOT_BE_FOLLOWED.into(),
            Self::BindFailed(_) => txt::MSG_THE_SERVER_COULD_NOT_BIND_THE_REQUESTED_ENDPOINT.into(),
            Self::FileFailed(_) => txt::MSG_A_FILE_OPERATION_FAILED_UNDER_HOST_FILESYSTEM.into(),
        }
    }
}

/// The failure of binding a server listener: socket quota exhaustion maps to
/// `Web.LIMIT`; any other bind refusal (in use, permission denied, unavailable)
/// maps to `Web.BIND_FAILED` (BDFL decision, 2026-12-23).
#[must_use]
pub fn listen_failure(error: &std::io::Error) -> WebFailure {
    if bn_core_net::is_quota_error(error) {
        WebFailure::LimitExceeded(error.to_string())
    } else {
        WebFailure::BindFailed(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::WebFailure;
    use crate::codes as web;

    #[test]
    fn failures_carry_code_message_and_cause() {
        let inv = WebFailure::UnsupportedMethod("INVALID".into());
        assert_eq!(inv.code(), web::INVALID_ARGUMENT);
        assert_eq!(inv.message(), "unsupported HTTP method \"INVALID\"");
        assert!(!inv.cause().is_empty());

        let nf = WebFailure::CookieNotFound;
        assert_eq!(nf.code(), web::NOT_FOUND);
        assert_eq!(nf.message(), "cookie not found");

        let oor = WebFailure::IndexOutOfRange { index: 5, count: 2 };
        assert_eq!(oor.code(), web::OUT_OF_RANGE);

        let lim = WebFailure::FilterLimitExceeded;
        assert_eq!(lim.code(), web::LIMIT);

        let cls = WebFailure::ServerNotAccepting;
        assert_eq!(cls.code(), web::CLOSED);

        let to = WebFailure::HandshakeTimeout;
        assert_eq!(to.code(), web::TIMEOUT);

        let egress = WebFailure::SsrfDenied("blocked private address".into());
        assert_eq!(egress.code(), web::HTTP_FAILED);

        let http = WebFailure::NoResolvedAddresses;
        assert_eq!(http.code(), web::DNS_FAILED);

        assert_eq!(
            WebFailure::InvalidUrl("bad".into()).code(),
            web::INVALID_URL
        );
        assert_eq!(
            WebFailure::ConnectionFailed("refused".into()).code(),
            web::CONNECTION_FAILED
        );
        assert_eq!(
            WebFailure::TlsHandshakeFailed("cert".into()).code(),
            web::TLS_FAILED
        );
        assert_eq!(
            WebFailure::RedirectFailed("downgrade".into()).code(),
            web::REDIRECT_FAILED
        );
        assert_eq!(
            WebFailure::RedirectLimitExceeded.code(),
            web::TOO_MANY_REDIRECTS
        );
        assert_eq!(
            WebFailure::BodyLimitExceeded("cap".into()).code(),
            web::BODY_TOO_LARGE
        );
        assert_eq!(
            WebFailure::BindFailed("in use".into()).code(),
            web::BIND_FAILED
        );
        assert_eq!(
            WebFailure::ServerAlreadyStarted.code(),
            web::ALREADY_STARTED
        );
        assert_eq!(
            WebFailure::ResponseCommittedOrClosed.code(),
            web::RESPONSE_COMMITTED
        );
        assert_eq!(WebFailure::MalformedHtml.code(), web::PARSE_FAILED);
        assert_eq!(WebFailure::FileFailed("io".into()).code(), web::FILE_FAILED);

        let unavail = WebFailure::ProviderUnavailable("BNWeb");
        assert_eq!(unavail.code(), web::UNAVAILABLE);

        let status_err = WebFailure::HttpStatus(404);
        assert_eq!(status_err.code(), web::HTTP_STATUS);
        assert_eq!(status_err.message(), "unexpected HTTP status 404");
        assert!(!status_err.cause().is_empty());

        let exists_err = WebFailure::AlreadyExists("/tmp/dest.txt".into());
        assert_eq!(exists_err.code(), web::ALREADY_EXISTS);
        assert_eq!(
            exists_err.message(),
            "destination file \"/tmp/dest.txt\" already exists"
        );
        assert!(!exists_err.cause().is_empty());

        let enc_err = WebFailure::UnsupportedEncoding("zstd".into());
        assert_eq!(enc_err.code(), web::UNSUPPORTED_ENCODING);
        assert_eq!(enc_err.message(), "unsupported Content-Encoding \"zstd\"");
        assert!(!enc_err.cause().is_empty());
    }
}
