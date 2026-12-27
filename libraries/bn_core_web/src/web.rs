use std::{collections::HashMap, net::IpAddr};

use crate::budget::{Budget, Limits};

use crate::web_error::WebFailure;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EgressPolicy {
    schemes: Option<Vec<String>>,
    cidrs: Option<Vec<bn_core_net::Cidr>>,
    ports: Option<Vec<u16>>,
    max_redirects: usize,
    total_deadline_ms: u64,
}

impl Default for EgressPolicy {
    fn default() -> Self {
        let limits = crate::web_limits();
        Self {
            schemes: None,
            cidrs: None,
            ports: None,
            max_redirects: limits.redirects,
            total_deadline_ms: limits.connection_total_ms,
        }
    }
}

impl EgressPolicy {
    pub fn from_csv(
        schemes: &str,
        cidrs: &str,
        ports: &str,
        max_redirects: usize,
        total_deadline_ms: u64,
    ) -> Result<Self, &'static str> {
        let schemes = Some(parse_csv(schemes, |value| match value {
            "http" | "https" => Ok(value.to_owned()),
            _ => Err(crate::catalog::text("egress.scheme")),
        })?);
        let limits = crate::web_limits();
        let cidrs = Some(parse_csv(cidrs, bn_core_net::Cidr::parse)?);
        let ports = Some(parse_csv(ports, |value| {
            value
                .parse::<u16>()
                .map_err(|_| crate::catalog::text("egress.port"))
        })?);
        if schemes
            .as_ref()
            .is_some_and(|values| values.len() > limits.egress_list_max)
            || cidrs
                .as_ref()
                .is_some_and(|values| values.len() > limits.egress_list_max)
            || ports
                .as_ref()
                .is_some_and(|values| values.len() > limits.egress_list_max)
        {
            return Err(crate::catalog::text("egress.capacity"));
        }
        Self::new(schemes, cidrs, ports, max_redirects, total_deadline_ms)
    }

    pub(crate) fn new(
        schemes: Option<Vec<String>>,
        cidrs: Option<Vec<bn_core_net::Cidr>>,
        ports: Option<Vec<u16>>,
        max_redirects: usize,
        total_deadline_ms: u64,
    ) -> Result<Self, &'static str> {
        let limits = crate::web_limits();
        if !(0..=limits.redirects_max).contains(&max_redirects)
            || !(1..=limits.connection_total_max_ms).contains(&total_deadline_ms)
        {
            return Err(crate::catalog::text("egress.bounds"));
        }
        if schemes.as_ref().is_some_and(|values| {
            values.is_empty()
                || values
                    .iter()
                    .any(|scheme| !matches!(scheme.as_str(), "http" | "https"))
        }) {
            return Err(crate::catalog::text("egress.scheme"));
        }
        if ports.as_ref().is_some_and(|values| values.contains(&0)) {
            return Err(crate::catalog::text("egress.port"));
        }
        Ok(Self {
            schemes,
            cidrs,
            ports,
            max_redirects,
            total_deadline_ms,
        })
    }

    pub(crate) fn filter_allowed_addresses(
        &self,
        scheme: &str,
        port: u16,
        addresses: &[IpAddr],
    ) -> Result<Vec<IpAddr>, WebFailure> {
        if self
            .schemes
            .as_ref()
            .is_some_and(|values| !values.iter().any(|value| value == scheme))
            || self
                .ports
                .as_ref()
                .is_some_and(|values| !values.contains(&port))
        {
            return Err(WebFailure::EgressDenied(
                crate::catalog::text("egress.refused").into(),
            ));
        }
        if addresses.is_empty() {
            return Err(WebFailure::NoResolvedAddresses);
        }
        let mut allowed = Vec::new();
        for &address in addresses {
            if self.allows_candidate(address) {
                allowed.push(address);
            }
        }
        if allowed.is_empty() {
            return Err(WebFailure::EgressDenied(
                crate::catalog::text("egress.refused").into(),
            ));
        }
        Ok(allowed)
    }

    fn allows_candidate(&self, address: IpAddr) -> bool {
        if let Some(cidrs) = &self.cidrs {
            if cidrs.is_empty() {
                return false;
            }
            let normalized = match address {
                IpAddr::V4(addr) => IpAddr::V4(addr),
                IpAddr::V6(addr) => addr.to_ipv4_mapped().map_or(IpAddr::V6(addr), IpAddr::V4),
            };
            if let Ok(net_addr) = bn_core_net::Address::parse(&normalized.to_string()) {
                if !cidrs.iter().any(|cidr| cidr.contains(net_addr)) {
                    return false;
                }
            } else {
                return false;
            }
        }
        true
    }

    pub(crate) const fn max_redirects(&self) -> usize {
        self.max_redirects
    }
    pub(crate) const fn total_deadline_ms(&self) -> u64 {
        self.total_deadline_ms
    }
}

fn parse_csv<T, F>(input: &str, parse: F) -> Result<Vec<T>, &'static str>
where
    F: Fn(&str) -> Result<T, &'static str>,
{
    if input.trim().is_empty() {
        return Ok(Vec::new());
    }
    input.split(',').map(str::trim).map(parse).collect()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Target {
    pub path: String,
    pub query: String,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub target: Target,
    pub headers: Vec<(String, String)>,
    pub body: std::sync::Arc<str>,
    pub peer: IpAddr,
    /// The matched route's `:name` parameters, sorted by name.
    pub params: Vec<(String, String)>,
    /// Whether the request arrived over TLS (a `Secure` cookie needs it).
    pub secure: bool,
    /// The server session, when the server keeps sessions.
    pub session: Option<sessions::RequestSession>,
    /// Whether the server trusts the proxy in front of it (`trustedProxy`).
    pub trusted_proxy: bool,
    /// What the body holds of the bytes its server may keep, until the last
    /// copy of the request ends; the copies share the body.
    pub(crate) body_share: Option<std::sync::Arc<crate::budget::Share>>,
}

impl Request {
    /// # Errors
    ///
    /// Returns the validation message for a malformed target or header set.
    pub fn new(
        method: &str,
        raw_target: &str,
        headers: Vec<(String, String)>,
        body: &str,
        peer: IpAddr,
    ) -> Result<Self, WebFailure> {
        if method.is_empty()
            || method.bytes().any(|byte| {
                !byte.is_ascii_uppercase() && !byte.is_ascii_digit() && !b"-".contains(&byte)
            })
        {
            return Err(WebFailure::InvalidArgument(
                crate::catalog::text("request.method_invalid").into(),
            ));
        }
        let target = canonical_target(raw_target)
            .map_err(|reason| WebFailure::InvalidArgument(reason.into()))?;
        validate_headers(&headers)?;
        bounded_body(body, crate::web_limits().max_body_bytes as i128)?;
        Ok(Self {
            method: method.into(),
            target,
            headers,
            body: body.into(),
            peer,
            params: Vec::new(),
            secure: false,
            session: None,
            trusted_proxy: false,
            body_share: None,
        })
    }
    pub fn query(&self, name: &str) -> Result<QueryValues, WebFailure> {
        QueryValues::from_query(&self.target.query, name)
    }
    pub fn header(&self, name: &str) -> Result<HeaderValues, WebFailure> {
        HeaderValues::from_headers(&self.headers, name)
    }
    /// The value of the route parameter `name` (`:name` in the matched
    /// pattern; `/users/:id` gives `id`).
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
    /// The value of the cookie `name` the client sent (RFC 6265 §5.4: `name=value`
    /// pairs separated by `;` in every `Cookie` header; a quoted value loses its
    /// quotes; the first pair with that name wins).
    ///
    /// # Errors
    ///
    /// `LIMIT` when the request holds more cookies than an input may.
    pub fn cookie(&self, name: &str) -> Result<Option<&str>, WebFailure> {
        let mut budget = input_budget();
        let mut found = None;
        let pairs = self
            .headers
            .iter()
            .filter(|(header, _)| header.eq_ignore_ascii_case("cookie"))
            .flat_map(|(_, value)| value.split(';'))
            .filter_map(|pair| pair.trim().split_once('='));
        for (key, value) in pairs {
            budget.take_item()?;
            if found.is_none() && key == name {
                let quoted = value.strip_prefix('"');
                found = Some(quoted.and_then(|v| v.strip_suffix('"')).unwrap_or(value));
            }
        }
        Ok(found)
    }
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }
    #[must_use]
    pub fn target(&self) -> &str {
        &self.target.path
    }
    pub fn body(&self, maximum: i128) -> Result<&str, WebFailure> {
        bounded_body(&self.body, maximum)
    }
    #[must_use]
    pub fn peer_address(&self) -> IpAddr {
        self.peer
    }
    #[must_use]
    pub fn effective_client_address(&self, trusted_proxy: bool) -> IpAddr {
        let forwarded = self
            .headers
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case("x-forwarded-for"))
            .map(|(_, value)| value.as_str());
        effective_client_address(self.peer, forwarded, trusted_proxy)
    }
}

/// The status of a request whose filter or handler stopped.
pub(crate) const INTERNAL_ERROR: u16 = 500;

#[derive(Clone, Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub committed: bool,
    /// Whether the response travels over TLS (copied from the request); a
    /// `Secure` cookie needs it.
    pub secure: bool,
    closed: bool,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            method: "GET".into(),
            target: Target {
                path: "/".into(),
                query: String::new(),
            },
            headers: Vec::new(),
            body: std::sync::Arc::default(),
            peer: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
            params: Vec::new(),
            secure: false,
            session: None,
            trusted_proxy: false,
            body_share: None,
        }
    }
}

/// The status of a response that nothing set.
const OK: u16 = 200;
/// A handler answers once: 1xx announces an answer still to come (RFC 9110, 15.2).
const FINAL_STATUSES: std::ops::RangeInclusive<u16> = 200..=599;
const NO_CONTENT: u16 = 204;
const NOT_MODIFIED: u16 = 304;
const CONTENT_LENGTH: &str = "content-length";
/// What the server writes itself: the length of a reply and the headers of its
/// connection, which HTTP/2 does not have (RFC 9113, 8.2.2).
const SERVER_HEADERS: [&str; 6] = [
    CONTENT_LENGTH,
    "transfer-encoding",
    "connection",
    "keep-alive",
    "proxy-connection",
    "upgrade",
];

impl Default for Response {
    fn default() -> Self {
        Self {
            status: OK,
            headers: Vec::new(),
            body: Vec::new(),
            committed: false,
            secure: false,
            closed: false,
        }
    }
}

impl Response {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
    /// Refuses a change to a response that was closed or committed.
    pub fn ensure_open(&self) -> Result<(), WebFailure> {
        if self.closed {
            return Err(WebFailure::ResponseClosed);
        }
        if self.committed {
            return Err(WebFailure::ResponseCommittedOrClosed);
        }
        Ok(())
    }
    pub fn set_status(&mut self, status: u16) -> Result<(), WebFailure> {
        self.ensure_open()?;
        if !FINAL_STATUSES.contains(&status) {
            return Err(WebFailure::InvalidStatus(i128::from(status)));
        }
        self.status = status;
        Ok(())
    }
    pub fn set_header(&mut self, name: &str, value: &str) -> Result<(), WebFailure> {
        self.ensure_open()?;
        if name.is_empty()
            || name
                .bytes()
                .any(|byte| byte <= 0x20 || byte == 0x7f || byte == b':')
            || value.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
        {
            return Err(WebFailure::InvalidHeader(
                crate::catalog::text("response.header_invalid").into(),
            ));
        }
        if SERVER_HEADERS
            .iter()
            .any(|own| own.eq_ignore_ascii_case(name))
        {
            return Err(WebFailure::InvalidHeader(
                crate::catalog::text("response.server_header").into(),
            ));
        }
        if self
            .headers
            .iter()
            .map(|(key, value)| key.len() + value.len())
            .sum::<usize>()
            + name.len()
            + value.len()
            > crate::web_limits().max_header_bytes
        {
            return Err(WebFailure::TooLarge {
                what: crate::web_error::SizeLimit::ResponseHeaders,
                limit: crate::web_limits().max_header_bytes,
            });
        }
        self.headers.push((name.to_ascii_lowercase(), value.into()));
        Ok(())
    }
    /// Adds a `Set-Cookie` header (RFC 6265): no `domain` is a host-only
    /// cookie, no `max_age` a session cookie. A `Secure` cookie needs a response
    /// that travels over TLS (`secure`).
    pub fn set_cookie(
        &mut self,
        name: &str,
        value: &str,
        domain: Option<&str>,
        path: &str,
        max_age: Option<std::time::Duration>,
        options: crate::web_state::CookieOptions,
    ) -> Result<(), WebFailure> {
        if options.secure && !self.secure {
            return Err(WebFailure::SecureCookieOverCleartext);
        }
        let cookie_header = options.format_set_cookie(name, value, domain, path, max_age)?;
        self.set_header("set-cookie", &cookie_header)
    }
    /// Expires the cookie `name` (`Max-Age=0`); `Secure` only when the
    /// response travels over TLS, so a cleartext response can clear it too.
    pub fn clear_cookie(
        &mut self,
        name: &str,
        domain: Option<&str>,
        path: &str,
    ) -> Result<(), WebFailure> {
        let options = crate::web_state::CookieOptions {
            secure: self.secure,
            ..crate::web_state::CookieOptions::default()
        };
        self.set_cookie(
            name,
            "",
            domain,
            path,
            Some(std::time::Duration::ZERO),
            options,
        )
    }
    pub fn write(&mut self, body: &str) -> Result<(), WebFailure> {
        self.ensure_open()?;
        let limit = crate::web_limits().max_response_body_bytes;
        if self.body.len() + body.len() > limit {
            return Err(WebFailure::TooLarge {
                what: crate::web_error::SizeLimit::ResponseBody,
                limit,
            });
        }
        self.body.extend_from_slice(body.as_bytes());
        Ok(())
    }
    pub fn commit(&mut self) -> Result<(), WebFailure> {
        if self.closed {
            return Err(WebFailure::ResponseClosed);
        }
        self.committed = true;
        Ok(())
    }
    #[must_use]
    pub fn is_committed(&self) -> bool {
        self.committed
    }
    /// Turns the answer of a function that stopped into a 500: what it had
    /// written, headers and cookies included, is not sent. A committed response
    /// does not change.
    pub fn fail(&mut self) {
        if self.committed {
            return;
        }
        *self = Self {
            status: INTERNAL_ERROR,
            secure: self.secure,
            closed: self.closed,
            ..Self::new()
        };
    }
    pub fn close(&mut self) {
        self.closed = true;
    }
    /// Tells the length of a body that is not sent.
    pub(crate) fn announce_length(&mut self, length: usize) {
        self.headers
            .push((CONTENT_LENGTH.into(), length.to_string()));
    }
    /// Commits the answer to `method`: one to `HEAD` keeps the length of its body
    /// and loses the body. Without a body the length `GET` would tell is unknown.
    pub fn finish_for_method(&mut self, method: &str) -> Result<(), WebFailure> {
        if method == "HEAD" {
            if !self.body.is_empty() && !matches!(self.status, NO_CONTENT | NOT_MODIFIED) {
                self.announce_length(self.body.len());
            }
            self.body.clear();
        }
        self.commit()
    }
}

pub(crate) fn canonical_target(raw: &str) -> Result<Target, &'static str> {
    if raw.is_empty()
        || raw.len() > crate::web_limits().max_target_bytes
        || raw
            .bytes()
            .any(|byte| byte == b'\\' || byte < 0x20 || byte == 0x7f)
    {
        return Err(crate::catalog::text("target.invalid"));
    }
    let (raw_path, query) = raw.split_once('?').unwrap_or((raw, ""));
    let mut path = String::new();
    for (index, segment) in raw_path.split('/').enumerate() {
        if index > 0 {
            path.push('/');
        }
        let decoded = decode_component(segment)?;
        if decoded.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
            || decoded == "."
            || decoded == ".."
            || decoded.contains('/')
            || decoded.contains('\\')
        {
            return Err(crate::catalog::text("target.ambiguous"));
        }
        path.push_str(&decoded);
    }
    if !path.starts_with('/') {
        return Err(crate::catalog::text("target.not_origin_form"));
    }
    Ok(Target {
        path,
        query: query.to_string(),
    })
}

/// What one input may hold (`bnweb.md`, "Input limits").
pub(crate) fn input_budget() -> Budget {
    let limits = crate::web_limits();
    Budget::new(Limits {
        bytes: limits.max_response_body_bytes,
        items: limits.input_items,
        depth: limits.input_nesting,
    })
}

pub(crate) fn query_values(query: &str, name: &str) -> Result<Vec<String>, WebFailure> {
    let limit = crate::web_limits().max_target_bytes;
    if query.len() > limit {
        return Err(WebFailure::TooLarge {
            what: crate::web_error::SizeLimit::Query,
            limit,
        });
    }
    let mut values = Vec::new();
    let mut budget = input_budget();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        budget.take_item()?;
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_component(key).map_err(|reason| WebFailure::InvalidUrl(reason.into()))?;
        let value =
            decode_component(value).map_err(|reason| WebFailure::InvalidUrl(reason.into()))?;
        if key == name {
            values.push(value);
        }
    }
    Ok(values)
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct QueryValues(Vec<String>);

impl QueryValues {
    pub(crate) fn from_query(query: &str, name: &str) -> Result<Self, WebFailure> {
        Ok(Self(query_values(query, name)?))
    }
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.len()
    }
    pub fn get(&self, index: usize) -> Option<&str> {
        self.0.get(index).map(String::as_str)
    }
}

pub(crate) fn header_values(
    headers: &[(String, String)],
    name: &str,
) -> Result<Vec<String>, WebFailure> {
    if name.is_empty()
        || name.len() > 128
        || name
            .bytes()
            .any(|byte| byte <= 0x20 || byte == 0x7f || byte == b':')
    {
        return Err(WebFailure::InvalidHeader(
            crate::catalog::text("header.name_invalid").into(),
        ));
    }
    let wanted = name.to_ascii_lowercase();
    Ok(headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(&wanted))
        .map(|(_, value)| value.clone())
        .collect())
}

fn validate_headers(headers: &[(String, String)]) -> Result<(), WebFailure> {
    if headers.len() > crate::web_limits().max_header_fields
        || headers
            .iter()
            .map(|(name, value)| name.len() + value.len())
            .sum::<usize>()
            > crate::web_limits().max_header_bytes
    {
        return Err(WebFailure::LimitExceeded(
            crate::catalog::text("request.headers_bounds").into(),
        ));
    }
    if headers.iter().any(|(name, value)| {
        name.is_empty()
            || name
                .bytes()
                .any(|byte| byte <= 0x20 || byte == 0x7f || byte == b':')
            || value.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
    }) {
        return Err(WebFailure::InvalidHeader(
            crate::catalog::text("request.header_invalid").into(),
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HeaderValues(Vec<String>);

impl HeaderValues {
    pub(crate) fn from_headers(
        headers: &[(String, String)],
        name: &str,
    ) -> Result<Self, WebFailure> {
        Ok(Self(header_values(headers, name)?))
    }
    #[must_use]
    pub fn count(&self) -> usize {
        self.0.len()
    }
    pub fn get(&self, index: usize) -> Option<&str> {
        self.0.get(index).map(String::as_str)
    }
}

pub fn validate_client_url(url: &str) -> Result<(), WebFailure> {
    url::ClientUrl::parse(url).map(|_| ())
}

pub fn bounded_body(body: &str, maximum: i128) -> Result<&str, WebFailure> {
    let limit = crate::web_limits().max_response_body_bytes;
    let too_large = || WebFailure::TooLarge {
        what: crate::web_error::SizeLimit::BodyMaximum,
        limit,
    };
    let maximum = usize::try_from(maximum).map_err(|_| too_large())?;
    if maximum > limit {
        return Err(too_large());
    }
    if body.len() > maximum {
        return Err(WebFailure::BodyLimitExceeded(
            crate::catalog::text("request.body_limit").into(),
        ));
    }
    Ok(body)
}

/// The client of a request from `peer`: behind a trusted proxy, the last value
/// of `forwarded_for`, the last `X-Forwarded-For` line. The proxy wrote that one;
/// those before it are what the client says of itself.
pub(crate) fn effective_client_address(
    peer: IpAddr,
    forwarded_for: Option<&str>,
    trusted_proxy: bool,
) -> IpAddr {
    if !trusted_proxy {
        return peer;
    }
    forwarded_for
        .and_then(|value| value.rsplit(',').next())
        .and_then(|value| bn_core_net::Address::parse(value.trim()).ok())
        .map_or(peer, bn_core_net::Address::as_std)
}

fn decode_component(input: &str) -> Result<String, &'static str> {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return Err(crate::catalog::text("target.percent_escape"));
            }
            let high =
                hex(bytes[index + 1]).ok_or(crate::catalog::text("target.percent_escape"))?;
            let low = hex(bytes[index + 2]).ok_or(crate::catalog::text("target.percent_escape"))?;
            output.push((high << 4) | low);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(output).map_err(|_| crate::catalog::text("target.not_utf8"))
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// A matched route's parameters as `Request::params`: name and value pairs
/// sorted by name (the router's map has no order).
#[must_use]
pub fn sorted_params<S: std::hash::BuildHasher>(
    found: &HashMap<String, String, S>,
) -> Vec<(String, String)> {
    let mut params = found
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect::<Vec<_>>();
    params.sort();
    params
}

mod routing;
pub use routing::{Route, RouteOutcome};
#[cfg(test)]
pub(crate) use routing::{allowed_methods, select_route};
pub(crate) use routing::{dispatch_route, route_for_request, valid_method, valid_route_pattern};
pub use server::locked;
mod access_log;
pub use access_log::{AccessLogQueue, AccessLogRecord, elapsed_ms, logged_headers, sanitized_path};
pub use url::sanitized_url_parts;
mod drain;
pub use drain::{DrainNotice, DrainSignal, HandlerTasks, StopNotice, StopPhase, drain_server};
pub mod client;
mod client_forms;
pub(crate) mod html_nesting;
mod own_answers;
pub use own_answers::OwnAnswer;
mod in_progress;
pub use in_progress::InProgress;
mod handler_queue;
pub use handler_queue::{HandlerQueue, QueueRefused};
mod listener;
pub use listener::{listen, spawn_listener_thread};
#[cfg(test)]
pub(crate) mod policy_opener;
mod seats;
pub use seats::Seat;
pub(crate) use seats::{Heard, Overdue, Patience, Served, Unsent};
mod server;
pub mod sessions;
pub mod static_files;
pub mod url;
pub use client::{ClientAccess, RequestOutcome, Transfer, TransferOutcome};
pub use client_forms::{Fields, Form, Headers, Query};
pub use server::{SERVER_OPTION_INTEGERS, ServerOptions, ServerState, ServerStats, ServerStatus};
pub use static_files::{
    SharedOpener, StaticFileContent, StaticFileError, StaticFileOpener, StaticMount,
    StaticServeOutcome, serve_static_file,
};

#[cfg(test)]
mod answer_tests;
#[cfg(test)]
mod full_server_tests;
#[cfg(test)]
mod request_tests;
#[cfg(test)]
mod sessions_tests;
#[cfg(test)]
mod tests;

// ---- Client Transfer Types (ClientReply, Headers, Query) -----------------

#[derive(Clone, Debug, Default)]
pub struct ClientReply {
    pub status: u16,
    pub http_version: String,
    pub body_size: usize,
    pub total_ms: i64,
    pub connect_ms: i64,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub peer: Option<IpAddr>,
    pub closed: bool,
}

impl ClientReply {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn status(&self) -> u16 {
        self.status
    }

    #[must_use]
    pub fn http_version(&self) -> &str {
        if self.http_version.is_empty() {
            "HTTP/1.1"
        } else {
            &self.http_version
        }
    }

    #[must_use]
    pub fn body_size(&self) -> usize {
        self.body_size
    }

    #[must_use]
    pub fn total_ms(&self) -> i64 {
        self.total_ms
    }

    #[must_use]
    pub fn connect_ms(&self) -> i64 {
        self.connect_ms
    }

    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    #[must_use]
    pub fn header_count(&self) -> usize {
        self.headers.len()
    }

    #[must_use]
    pub fn header_name(&self, index: usize) -> Option<&str> {
        self.headers.get(index).map(|(k, _)| k.as_str())
    }

    #[must_use]
    pub fn header_value(&self, index: usize) -> Option<&str> {
        self.headers.get(index).map(|(_, v)| v.as_str())
    }

    pub fn body_text(&self, maximum: i64) -> Result<String, WebFailure> {
        let maximum = client::body_maximum(maximum)?;
        if self.body.len() > maximum {
            return Err(WebFailure::BodyLimitExceeded(format!(
                "{}/{}",
                self.body.len(),
                maximum
            )));
        }
        String::from_utf8(self.body.clone())
            .map_err(|_| WebFailure::InvalidArgument(crate::catalog::text("reply.not_utf8").into()))
    }

    pub fn body_bytes(&self, maximum: i64) -> Result<&[u8], WebFailure> {
        let maximum = client::body_maximum(maximum)?;
        if self.body.len() > maximum {
            return Err(WebFailure::BodyLimitExceeded(format!(
                "{}/{}",
                self.body.len(),
                maximum
            )));
        }
        Ok(&self.body)
    }

    pub fn body_decoded_bytes(&self, maximum: i64) -> Result<Vec<u8>, WebFailure> {
        let maximum = client::body_maximum(maximum)?;
        let encoding = self.header("content-encoding").unwrap_or("").trim();
        let map_compress = |err: bn_core_compress::CompressError, fallback: &str| {
            if err.code == bn_core_compress::CODE_LIMIT_EXCEEDED {
                WebFailure::BodyLimitExceeded(format!(">{maximum}"))
            } else {
                WebFailure::InvalidArgument(fallback.into())
            }
        };
        let decoded = if encoding.is_empty() || encoding.eq_ignore_ascii_case("identity") {
            self.body.clone()
        } else if encoding.eq_ignore_ascii_case("gzip") {
            bn_core_compress::gunzip_bounded(&self.body, maximum as u64)
                .map_err(|err| map_compress(err, crate::catalog::text("reply.gzip_invalid")))?
        } else if encoding.eq_ignore_ascii_case("deflate") {
            bn_core_compress::inflate_bounded(&self.body, maximum as u64)
                .map_err(|err| map_compress(err, crate::catalog::text("reply.deflate_invalid")))?
        } else {
            return Err(WebFailure::UnsupportedEncoding(encoding.to_owned()));
        };
        if decoded.len() > maximum {
            return Err(WebFailure::BodyLimitExceeded(format!(
                "{}/{}",
                decoded.len(),
                maximum
            )));
        }
        Ok(decoded)
    }

    /// Decodes the reply body in place under `maximum` decoded bytes (`B18`),
    /// updating `body`/`body_size` and stripping `Content-Encoding`.
    pub fn decode_body_in_place(&mut self, maximum: i64) -> Result<(), WebFailure> {
        let decoded = self.body_decoded_bytes(maximum)?;
        self.body_size = decoded.len();
        self.body = decoded;
        self.headers
            .retain(|(name, _)| !name.eq_ignore_ascii_case("content-encoding"));
        Ok(())
    }

    pub fn body_decoded_text(&self, maximum: i64) -> Result<String, WebFailure> {
        let bytes = self.body_decoded_bytes(maximum)?;
        String::from_utf8(bytes)
            .map_err(|_| WebFailure::InvalidArgument(crate::catalog::text("reply.not_utf8").into()))
    }

    #[must_use]
    pub fn peer_address(&self) -> Option<IpAddr> {
        self.peer
    }
}
