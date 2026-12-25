// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNWeb` HTTP client: resolution under the egress policy, one bounded
//! exchange per attempt, redirects, and the failure of each step as a
//! `WebFailure`.

use crate::catalog::generated::web as txt;
use std::sync::Arc;

use http_body_util::{BodyExt, Full};
use hyper::{
    Request,
    body::Bytes,
    header::{COOKIE, PROXY_AUTHORIZATION},
};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::TlsConnector;

use crate::web_error::WebFailure;

pub(super) trait AddressResolver {
    fn resolve(
        &self,
        host: &str,
        port: u16,
        maximum: usize,
        timeout: std::time::Duration,
    ) -> Result<Vec<bn_core_net::Address>, WebFailure>;
}

pub(super) struct SystemAddressResolver;

impl AddressResolver for SystemAddressResolver {
    fn resolve(
        &self,
        host: &str,
        port: u16,
        maximum: usize,
        timeout: std::time::Duration,
    ) -> Result<Vec<bn_core_net::Address>, WebFailure> {
        match bn_core_net::resolve_timeout(host, port, maximum, timeout) {
            Ok(Some(addresses)) => Ok(addresses),
            Ok(None) => Err(WebFailure::Timeout(
                crate::catalog::text("dns.timeout.message").into(),
            )),
            Err(err) if err.kind() == std::io::ErrorKind::QuotaExceeded => Err(
                WebFailure::LimitExceeded(crate::catalog::text("dns.pool_limit.message").into()),
            ),
            Err(err) => Err(WebFailure::HttpFailed(err.to_string())),
        }
    }
}

#[cfg(test)]
/// Performs one bounded HTTP/1.1 request through the HOST.Net socket provider.
/// HTTPS uses Rustls with the host system CA bundle; no cleartext downgrade is
/// attempted.
pub(super) fn client_request(
    method: &str,
    url: &str,
    body: &str,
) -> Result<crate::web::Response, WebFailure> {
    let resolver = SystemAddressResolver;
    client_request_with_resolver_and_policy(
        method,
        url,
        body,
        &resolver,
        &crate::web::EgressPolicy::default(),
    )
}

pub fn client_transfer_with_policy(
    method: &str,
    url: &str,
    body: &[u8],
    extra_headers: &[(String, String)],
    policy: &crate::web::EgressPolicy,
) -> Result<crate::web::ClientReply, WebFailure> {
    client_transfer_with_policy_bounded(
        method,
        url,
        body,
        extra_headers,
        policy,
        crate::web_limits().max_response_body_bytes,
    )
}

/// The methods a second send of which changes nothing more at the server (RFC
/// 9110 §9.2.2): a transport failure does not say whether the first one arrived.
const IDEMPOTENT_METHODS: [&str; 6] = ["GET", "HEAD", "OPTIONS", "TRACE", "PUT", "DELETE"];

pub fn client_transfer_with_options(
    method: &str,
    url: &str,
    body: &[u8],
    extra_headers: &[(String, String)],
    policy: &crate::web::EgressPolicy,
    max_response_bytes: usize,
    options: Option<&crate::web_abi::client_options::ClientOptions>,
) -> Result<crate::web::ClientReply, WebFailure> {
    let resolver = SystemAddressResolver;
    let attempts = match options {
        Some(options) if IDEMPOTENT_METHODS.contains(&method) => options.retry.attempts.max(1),
        _ => 1,
    };
    let delay_ms = options.map_or(0, |o| o.retry.delay_ms);
    let mut last_err = None;
    for attempt in 0..attempts {
        match client_transfer_with_resolver_and_options(
            method,
            url,
            body,
            extra_headers,
            &resolver,
            policy,
            max_response_bytes,
            options,
        ) {
            Ok(reply) => return Ok(reply),
            Err(err) => {
                let retryable = matches!(
                    err,
                    WebFailure::ConnectionFailed(_)
                        | WebFailure::Timeout(_)
                        | WebFailure::HttpFailed(_)
                );
                if !retryable || attempt + 1 >= attempts {
                    return Err(err);
                }
                last_err = Some(err);
                if delay_ms > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| WebFailure::HttpFailed(txt::MSG_TRANSFER_FAILED.into())))
}

pub fn client_transfer_with_policy_bounded(
    method: &str,
    url: &str,
    body: &[u8],
    extra_headers: &[(String, String)],
    policy: &crate::web::EgressPolicy,
    max_response_bytes: usize,
) -> Result<crate::web::ClientReply, WebFailure> {
    let resolver = SystemAddressResolver;
    client_transfer_with_resolver_and_policy_bounded(
        method,
        url,
        body,
        extra_headers,
        &resolver,
        policy,
        max_response_bytes,
    )
}

/// The one deadline of a client request: `totalDeadlineMs` from its start
/// bounds the trust roots, resolution, connection, TLS, the HTTP handshake, the request and
/// the body, across every redirect (bnweb.md, Egress policy).
#[derive(Clone, Copy, Debug)]
pub(super) struct Deadline(std::time::Instant);

impl Deadline {
    fn after(milliseconds: u64) -> Self {
        Self(std::time::Instant::now() + std::time::Duration::from_millis(milliseconds))
    }

    /// The time left, or `TIMEOUT` once it is gone.
    fn remaining(self) -> Result<std::time::Duration, WebFailure> {
        let left = self.0.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            Err(WebFailure::Timeout(
                crate::catalog::text("client.deadline").into(),
            ))
        } else {
            Ok(left)
        }
    }

    /// `future` within the time left; `timed_out` names the step that ran
    /// past it.
    async fn within<T>(
        self,
        future: impl std::future::Future<Output = T>,
        timed_out: impl FnOnce() -> WebFailure,
    ) -> Result<T, WebFailure> {
        tokio::time::timeout(self.remaining()?, future)
            .await
            .map_err(|_| timed_out())
    }
}

fn timeout_of(key: &str) -> impl FnOnce() -> WebFailure + '_ {
    move || WebFailure::Timeout(crate::catalog::text(key).into())
}

#[cfg(test)]
pub(super) fn client_transfer_with_resolver_and_policy(
    method: &str,
    url: &str,
    body: &[u8],
    extra_headers: &[(String, String)],
    resolver: &dyn AddressResolver,
    policy: &crate::web::EgressPolicy,
) -> Result<crate::web::ClientReply, WebFailure> {
    client_transfer_with_resolver_and_policy_bounded(
        method,
        url,
        body,
        extra_headers,
        resolver,
        policy,
        crate::web_limits().max_response_body_bytes,
    )
}

pub(super) fn client_transfer_with_resolver_and_policy_bounded(
    method: &str,
    url: &str,
    body: &[u8],
    extra_headers: &[(String, String)],
    resolver: &dyn AddressResolver,
    policy: &crate::web::EgressPolicy,
    max_response_bytes: usize,
) -> Result<crate::web::ClientReply, WebFailure> {
    client_transfer_with_resolver_and_options(
        method,
        url,
        body,
        extra_headers,
        resolver,
        policy,
        max_response_bytes,
        None,
    )
}

/// The headers that describe a body, dropped with it (RFC 9110, section 15.4).
const BODY_HEADERS: [&str; 5] = [
    "content-type",
    "content-length",
    "content-encoding",
    "content-language",
    "content-location",
];

/// Whether a redirect with `status` turns a request of `method` into a `GET`
/// without a body (RFC 9110, sections 15.4.2 to 15.4.4).
fn becomes_get(status: u16, method: &str) -> bool {
    match status {
        301 | 302 => method == "POST",
        303 => !matches!(method, "GET" | "HEAD"),
        _ => false,
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "internal transfer driver carrying resolver, policy, limit, and client options"
)]
fn client_transfer_with_resolver_and_options(
    method: &str,
    url: &str,
    body: &[u8],
    extra_headers: &[(String, String)],
    resolver: &dyn AddressResolver,
    policy: &crate::web::EgressPolicy,
    max_response_bytes: usize,
    options: Option<&crate::web_abi::client_options::ClientOptions>,
) -> Result<crate::web::ClientReply, WebFailure> {
    let deadline = Deadline::after(policy.total_deadline_ms());
    let mut current = crate::web::url::ClientUrl::parse(url)?;
    let mut current_method = method;
    let mut current_body = body;
    let mut current_headers = extra_headers.to_vec();
    let explicit_cookie = extra_headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("cookie"));
    for _ in 0..=policy.max_redirects() {
        let mut hop_headers = current_headers.clone();
        if !explicit_cookie
            && !hop_headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("cookie"))
            && let Some(jar_arc) = options.and_then(|o| o.cookie_jar.as_ref())
        {
            let mut jar = jar_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(cookie_hdr) = jar.header_for(
                current.host(),
                current.target(),
                current.scheme() == crate::web::url::Scheme::Https,
            ) {
                hop_headers.push(("cookie".into(), cookie_hdr));
            }
        }
        let reply = client_transfer_once_bounded(
            current_method,
            &current,
            current_body,
            &hop_headers,
            resolver,
            policy,
            deadline,
            max_response_bytes,
            options,
        )?;
        if let Some(jar_arc) = options.and_then(|o| o.cookie_jar.as_ref()) {
            let mut jar = jar_arc
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (name, value) in &reply.headers {
                if name.eq_ignore_ascii_case("set-cookie") {
                    jar.ingest_set_cookie(
                        value,
                        current.host(),
                        current.target(),
                        current.scheme() == crate::web::url::Scheme::Https,
                    );
                }
            }
        }
        match reply.status {
            301..=303 | 307 | 308 => {}
            305 => {
                return Err(WebFailure::RedirectFailed(
                    txt::MSG_305_USE_PROXY_REDIRECT_IS_NOT_FOLLOWED.into(),
                ));
            }
            _ => return Ok(reply),
        }
        let location = reply
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("location"))
            .map(|(_, value)| value.clone())
            .ok_or(WebFailure::MissingRedirectLocation)?;
        let next = current.resolve(&location)?;
        if current.scheme() == crate::web::url::Scheme::Https
            && next.scheme() == crate::web::url::Scheme::Http
        {
            return Err(WebFailure::RedirectFailed(
                txt::MSG_HTTPS_TO_HTTP_REDIRECT_DOWNGRADE_IS_REFUSED.into(),
            ));
        }
        let same_origin = next.scheme() == current.scheme()
            && next.host().eq_ignore_ascii_case(current.host())
            && next.port() == current.port();
        if !same_origin {
            current_headers.retain(|(name, _)| {
                !name.eq_ignore_ascii_case("authorization")
                    && !name.eq_ignore_ascii_case("proxy-authorization")
                    && !name.eq_ignore_ascii_case("cookie")
            });
        }
        if becomes_get(reply.status, current_method) {
            current_method = "GET";
            current_body = &[];
            current_headers.retain(|(name, _)| {
                !BODY_HEADERS
                    .iter()
                    .any(|header| header.eq_ignore_ascii_case(name))
            });
        }
        current = next;
    }
    Err(WebFailure::RedirectLimitExceeded)
}

#[cfg(test)]
pub(super) fn client_request_with_resolver_and_policy(
    method: &str,
    url: &str,
    body: &str,
    resolver: &dyn AddressResolver,
    policy: &crate::web::EgressPolicy,
) -> Result<crate::web::Response, WebFailure> {
    let reply = client_transfer_with_resolver_and_policy(
        method,
        url,
        body.as_bytes(),
        &[],
        resolver,
        policy,
    )?;
    crate::web::client::text_response(reply)
}

/// One exchange with the destination of `url`, under `deadline`.
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "internal transfer step carrying resolved parameters, proxy, TLS, and streaming limit"
)]
pub(super) fn client_transfer_once_bounded(
    method: &str,
    url: &crate::web::url::ClientUrl,
    body: &[u8],
    extra_headers: &[(String, String)],
    resolver: &dyn AddressResolver,
    policy: &crate::web::EgressPolicy,
    deadline: Deadline,
    max_response_bytes: usize,
    options: Option<&crate::web_abi::client_options::ClientOptions>,
) -> Result<crate::web::ClientReply, WebFailure> {
    let total_start = std::time::Instant::now();
    let body_limit = crate::web_limits().max_body_bytes;
    if body.len() > body_limit {
        return Err(WebFailure::TooLarge {
            what: crate::web_error::SizeLimit::RequestBody,
            limit: body_limit,
        });
    }
    let proxy = options.and_then(|options| options.proxy.as_ref());
    let proxy_auth = proxy.and_then(|proxy| proxy.basic_auth.as_deref());
    let (connect_host, connect_port) = proxy.map_or_else(
        || (url.host(), url.port()),
        |proxy| (proxy.host.as_str(), proxy.port),
    );
    let tls_config = match url.scheme() {
        crate::web::url::Scheme::Https => Some(Arc::new(crate::tls::client_config_for(
            options.map(|o| &o.tls),
            deadline.remaining()?,
        )?)),
        crate::web::url::Scheme::Http => None,
    };
    let mut addresses = resolve_allowed_addresses(
        connect_host,
        connect_port,
        resolver,
        policy,
        url.scheme().as_str(),
        deadline.remaining()?,
    )?;
    if let Some(family) = options.map(|o| o.address_family) {
        if family == crate::codes::ADDRESS_IPV4 {
            addresses.retain(std::net::IpAddr::is_ipv4);
        } else if family == crate::codes::ADDRESS_IPV6 {
            addresses.retain(std::net::IpAddr::is_ipv6);
        }
    }
    if addresses.is_empty() {
        return Err(WebFailure::NoResolvedAddresses);
    }
    let connect_start = std::time::Instant::now();
    let (stream, peer) = connect_first(&addresses, connect_port, deadline)?;
    let (std_stream, permit) = stream.into_std();
    std_stream
        .set_nonblocking(true)
        .map_err(|error| WebFailure::HttpFailed(error.to_string()))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| WebFailure::HttpFailed(error.to_string()))?;
    let mut reply = runtime.block_on(async move {
        let _permit = permit;
        let stream = tokio::net::TcpStream::from_std(std_stream)
            .map_err(|error| WebFailure::HttpFailed(error.to_string()))?;
        let exchange = Exchange {
            method,
            url,
            proxy: None,
            body,
            extra_headers,
            deadline,
            max_response_bytes,
            connect_ms: 0,
        };
        let Some(config) = tls_config else {
            let connect_ms = i64::try_from(connect_start.elapsed().as_millis()).unwrap_or(i64::MAX);
            return Exchange {
                proxy: proxy.map(|_| ViaProxy {
                    target: url.to_string(),
                    credentials: proxy_auth,
                }),
                connect_ms,
                ..exchange
            }
            .perform(stream)
            .await;
        };
        let server_name =
            rustls::pki_types::ServerName::try_from(url.host().to_owned()).map_err(|_| {
                WebFailure::InvalidUrl(crate::catalog::text("client.tls_server_name").into())
            })?;
        let connector = TlsConnector::from(config);
        let connected = || i64::try_from(connect_start.elapsed().as_millis()).unwrap_or(i64::MAX);
        if proxy.is_some() {
            let tunnel = tunnel(stream, url, proxy_auth, deadline).await?;
            let stream = secure(connector, server_name, tunnel, deadline).await?;
            Exchange {
                connect_ms: connected(),
                ..exchange
            }
            .perform(stream)
            .await
        } else {
            let stream = secure(connector, server_name, stream, deadline).await?;
            Exchange {
                connect_ms: connected(),
                ..exchange
            }
            .perform(stream)
            .await
        }
    })?;
    reply.total_ms = i64::try_from(total_start.elapsed().as_millis()).unwrap_or(i64::MAX);
    reply.peer = Some(peer);
    Ok(reply)
}

/// The TLS handshake with `name` over `stream`.
async fn secure<I>(
    connector: TlsConnector,
    name: rustls::pki_types::ServerName<'static>,
    stream: I,
    deadline: Deadline,
) -> Result<tokio_rustls::client::TlsStream<I>, WebFailure>
where
    I: AsyncRead + AsyncWrite + Unpin,
{
    deadline
        .within(
            connector.connect(name, stream),
            timeout_of("client.tls_timeout"),
        )
        .await?
        .map_err(|error| {
            WebFailure::TlsHandshakeFailed(crate::catalog::fill(
                "client.tls_handshake",
                &[("error", &error.to_string())],
            ))
        })
}

/// A tunnel to the server of `url` through the proxy at the end of `stream` (RFC
/// 9110 §9.3.6). The proxy sees the host, the port and its own credentials;
/// what the tunnel carries is encrypted with the server.
async fn tunnel(
    stream: tokio::net::TcpStream,
    url: &crate::web::url::ClientUrl,
    credentials: Option<&str>,
    deadline: Deadline,
) -> Result<TokioIo<hyper::upgrade::Upgraded>, WebFailure> {
    let failed = |error: hyper::Error| WebFailure::HttpFailed(error.to_string());
    let (mut sender, connection) = deadline
        .within(
            hyper::client::conn::http1::handshake(TokioIo::new(stream)),
            || WebFailure::HandshakeTimeout,
        )
        .await?
        .map_err(failed)?;
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    let destination = if url.host().contains(':') {
        format!("[{}]:{}", url.host(), url.port())
    } else {
        format!("{}:{}", url.host(), url.port())
    };
    let mut builder = Request::connect(&destination).header("host", &destination);
    if let Some(credentials) = credentials {
        builder = builder.header(PROXY_AUTHORIZATION, credentials);
    }
    let request = builder
        .body(Full::new(Bytes::new()))
        .map_err(|error| WebFailure::InvalidHeader(error.to_string()))?;
    let answer = deadline
        .within(
            sender.send_request(request),
            timeout_of("client.request_timeout"),
        )
        .await?
        .map_err(failed)?;
    if !answer.status().is_success() {
        return Err(WebFailure::HttpStatus(answer.status().as_u16().into()));
    }
    let upgraded = deadline
        .within(
            hyper::upgrade::on(answer),
            timeout_of("client.request_timeout"),
        )
        .await?
        .map_err(failed)?;
    Ok(TokioIo::new(upgraded))
}

/// The first allowed address that accepts a connection before `deadline`.
fn connect_first(
    addresses: &[std::net::IpAddr],
    port: u16,
    deadline: Deadline,
) -> Result<(bn_core_net::TcpStream, std::net::IpAddr), WebFailure> {
    let mut connect_error = None;
    for address in addresses {
        let Ok(parsed) = bn_core_net::Address::parse(&address.to_string()) else {
            continue;
        };
        let endpoint = bn_core_net::Endpoint::new(parsed, port);
        match bn_core_net::TcpStream::connect(endpoint, deadline.remaining()?) {
            Ok(connected) => return Ok((connected, *address)),
            Err(err) => {
                let failure = connect_failure(&err);
                if failure.code() == crate::codes::LIMIT {
                    return Err(failure);
                }
                connect_error = Some(failure);
            }
        }
    }
    Err(connect_error.unwrap_or_else(|| {
        WebFailure::ConnectionFailed(crate::catalog::text("client.connect_failed").into())
    }))
}

/// A request that a proxy reads and forwards: the whole URL is its target.
struct ViaProxy<'a> {
    target: String,
    credentials: Option<&'a str>,
}

/// One HTTP/1.1 exchange on a connected stream.
struct Exchange<'a> {
    method: &'a str,
    url: &'a crate::web::url::ClientUrl,
    proxy: Option<ViaProxy<'a>>,
    body: &'a [u8],
    extra_headers: &'a [(String, String)],
    deadline: Deadline,
    max_response_bytes: usize,
    connect_ms: i64,
}

impl Exchange<'_> {
    async fn perform<I>(self, stream: I) -> Result<crate::web::ClientReply, WebFailure>
    where
        I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let deadline = self.deadline;
        let (mut sender, connection) = deadline
            .within(
                hyper::client::conn::http1::handshake(TokioIo::new(stream)),
                || WebFailure::HandshakeTimeout,
            )
            .await?
            .map_err(|error| WebFailure::HttpFailed(error.to_string()))?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut builder = Request::builder()
            .method(self.method)
            .uri(
                self.proxy
                    .as_ref()
                    .map_or_else(|| self.url.target(), |proxy| proxy.target.as_str()),
            )
            .header("host", self.url.authority());
        if let Some(credentials) = self.proxy.as_ref().and_then(|proxy| proxy.credentials) {
            builder = builder.header(PROXY_AUTHORIZATION, credentials);
        }
        for (name, value) in self.extra_headers {
            builder = if name.eq_ignore_ascii_case(COOKIE.as_str()) {
                // A cookie goes back as it came, bytes outside ASCII included.
                builder.header(COOKIE, value.as_bytes())
            } else {
                builder.header(name.as_str(), value.as_str())
            };
        }
        if !self.body.is_empty() {
            builder = builder.header("content-length", self.body.len());
        }
        let request = builder
            .body(Full::new(Bytes::copy_from_slice(self.body)))
            .map_err(|error| WebFailure::InvalidHeader(error.to_string()))?;
        let response = deadline
            .within(
                sender.send_request(request),
                timeout_of("client.request_timeout"),
            )
            .await?
            .map_err(|error| WebFailure::HttpFailed(error.to_string()))?;
        let status = response.status().as_u16();
        let http_version = match response.version() {
            hyper::Version::HTTP_09 => "HTTP/0.9",
            hyper::Version::HTTP_10 => "HTTP/1.0",
            hyper::Version::HTTP_2 => "HTTP/2",
            hyper::Version::HTTP_3 => "HTTP/3",
            _ => "HTTP/1.1",
        }
        .to_owned();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| (name.as_str().to_owned(), field_text(value.as_bytes())))
            .collect::<Vec<_>>();
        let effective_limit = self
            .max_response_bytes
            .min(crate::web_limits().max_response_body_bytes);
        let mut incoming = response.into_body();
        // The length of the body that comes, not the one a header tells: a reply
        // to `HEAD` and a `304` tell the size of a body they do not have.
        let announced = hyper::body::Body::size_hint(&incoming).exact();
        if let Some(length) = announced
            && length > u64::try_from(effective_limit).unwrap_or(u64::MAX)
        {
            return Err(WebFailure::BodyLimitExceeded(format!(
                "{length}/{effective_limit}"
            )));
        }
        let mut body_bytes = Vec::new();
        while let Some(frame_res) = deadline
            .within(incoming.frame(), timeout_of("client.body_timeout"))
            .await?
        {
            let frame = frame_res.map_err(|error| WebFailure::HttpFailed(error.to_string()))?;
            if let Some(data) = frame.data_ref() {
                let next_len = body_bytes.len().saturating_add(data.len());
                if next_len > effective_limit {
                    return Err(WebFailure::BodyLimitExceeded(format!(
                        "{next_len}/{effective_limit}"
                    )));
                }
                body_bytes.extend_from_slice(data);
            }
        }
        Ok(crate::web::ClientReply {
            status,
            http_version,
            body_size: body_bytes.len(),
            total_ms: 0,
            connect_ms: self.connect_ms,
            headers,
            body: body_bytes,
            peer: None,
            closed: false,
        })
    }
}

/// The text of a field value (RFC 9110, section 5.5): UTF-8 when it is valid
/// UTF-8, otherwise ISO-8859-1, where each byte is the character of its number.
fn field_text(value: &[u8]) -> String {
    std::str::from_utf8(value).map_or_else(
        |_| value.iter().copied().map(char::from).collect(),
        str::to_owned,
    )
}

#[cfg(test)]
pub(super) fn resolve_validated_addresses(
    host: &str,
    port: u16,
    resolver: &dyn AddressResolver,
) -> Result<Vec<std::net::IpAddr>, WebFailure> {
    let policy = crate::web::EgressPolicy::default();
    let timeout = std::time::Duration::from_millis(policy.total_deadline_ms());
    resolve_allowed_addresses(host, port, resolver, &policy, "http", timeout)
}

#[cfg(test)]
pub(super) fn resolve_validated_addresses_with_policy(
    host: &str,
    port: u16,
    resolver: &dyn AddressResolver,
    policy: &crate::web::EgressPolicy,
    scheme: &str,
) -> Result<Vec<std::net::IpAddr>, WebFailure> {
    let timeout = std::time::Duration::from_millis(policy.total_deadline_ms());
    resolve_allowed_addresses(host, port, resolver, policy, scheme, timeout)
}

/// The resolved addresses of `host` the policy allows, resolved within `timeout`.
pub(super) fn resolve_allowed_addresses(
    host: &str,
    port: u16,
    resolver: &dyn AddressResolver,
    policy: &crate::web::EgressPolicy,
    scheme: &str,
    timeout: std::time::Duration,
) -> Result<Vec<std::net::IpAddr>, WebFailure> {
    let addresses = resolver
        .resolve(
            host,
            port,
            crate::web_limits().resolved_addresses_max,
            timeout,
        )?
        .into_iter()
        .map(bn_core_net::Address::as_std)
        .collect::<Vec<_>>();
    policy.filter_allowed_addresses(scheme, port, &addresses)
}

#[cfg(test)]
pub(super) fn resolve_redirect(base: &str, location: &str) -> Result<String, WebFailure> {
    Ok(crate::web::url::ClientUrl::parse(base)?
        .resolve(location)?
        .to_string())
}

#[cfg(test)]
pub(super) fn parse_authority(authority: &str) -> Result<(String, u16), WebFailure> {
    crate::web::url::parse_authority(authority, 80)
}

/// The failure of one outbound connection attempt: a process socket quota is
/// `LIMIT`; any other refusal is `HTTP_FAILED` with the system's reason.
pub(super) fn connect_failure(error: &std::io::Error) -> WebFailure {
    if bn_core_net::is_quota_error(error) {
        WebFailure::LimitExceeded(error.to_string())
    } else {
        WebFailure::ConnectionFailed(error.to_string())
    }
}

#[cfg(test)]
mod tests;
