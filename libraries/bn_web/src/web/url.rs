// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The URL of a client request, parsed once. [`ClientUrl::parse`] is the one
//! place a client URL is split into scheme, authority, host, port and target;
//! the client, the policy check and the redirect follow read its parts.

use crate::web_error::WebFailure;

/// The separator between a URL's scheme and its authority.
const SCHEME_SEPARATOR: &str = "://";
/// The default ports of the two client schemes.
const HTTP_PORT: u16 = 80;
const HTTPS_PORT: u16 = 443;

fn invalid(key: &str) -> WebFailure {
    WebFailure::InvalidUrl(crate::catalog::text(key).into())
}

/// Extracts `(remote_host, path_without_query_or_fragment)` from a client URL,
/// stripping scheme, userinfo, query, and fragment so secrets never enter logs.
#[must_use]
pub fn sanitized_url_parts(url: &str) -> (String, String) {
    let without_scheme = url
        .split_once(SCHEME_SEPARATOR)
        .map_or(url, |(_, rest)| rest);
    let without_frag = without_scheme.split('#').next().unwrap_or("");
    let without_query = without_frag.split('?').next().unwrap_or("");
    let (authority, path) = match without_query.find('/') {
        Some(idx) => {
            let (a, p) = without_query.split_at(idx);
            (a, if p.is_empty() { "/" } else { p })
        }
        None => (without_query, "/"),
    };
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, rest)| rest);
    let host = if host_port.starts_with('[') {
        host_port
            .find(']')
            .map_or(host_port, |end| &host_port[..=end])
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    (host.to_owned(), path.to_owned())
}

/// `http` or `https`: the only schemes a client sends to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    /// The scheme `name` says, in any case (RFC 3986, section 3.1).
    fn named(name: &str) -> Option<Self> {
        [Self::Http, Self::Https]
            .into_iter()
            .find(|scheme| scheme.as_str().eq_ignore_ascii_case(name))
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }

    const fn default_port(self) -> u16 {
        match self {
            Self::Http => HTTP_PORT,
            Self::Https => HTTPS_PORT,
        }
    }
}

/// A client URL: `scheme://authority` and an origin-form target.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientUrl {
    scheme: Scheme,
    authority: String,
    host: String,
    port: u16,
    target: String,
}

impl ClientUrl {
    /// Parses an absolute `http` or `https` URL with no fragment and no
    /// userinfo.
    ///
    /// # Errors
    ///
    /// `INVALID_ARGUMENT` (`WebFailure::InvalidUrl`) naming what is wrong.
    pub fn parse(url: &str) -> Result<Self, WebFailure> {
        let (scheme, rest) = url
            .split_once(SCHEME_SEPARATOR)
            .ok_or_else(|| invalid("client.url_authority_missing"))?;
        let scheme = Scheme::named(scheme).ok_or_else(|| invalid("client.url_scheme"))?;
        if rest.is_empty() || rest.contains('#') {
            return Err(invalid("client.url_ambiguous"));
        }
        let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, target) = rest.split_at(authority_end);
        if authority.is_empty()
            || authority.contains('@')
            || authority.bytes().any(|byte| byte < 0x21 || byte == 0x7f)
        {
            return Err(invalid("client.url_authority"));
        }
        let (host, port) = parse_authority(authority, scheme.default_port())?;
        let target = match target.chars().next() {
            None => "/".to_owned(),
            Some('?') => format!("/{target}"),
            Some(_) => target.to_owned(),
        };
        Ok(Self {
            scheme,
            authority: authority.to_owned(),
            host,
            port,
            target,
        })
    }

    /// The URL a redirect's `Location` names, relative to this one (RFC 3986,
    /// section 5.2), without its fragment.
    ///
    /// # Errors
    ///
    /// `INVALID_ARGUMENT` for a `Location` with a line break, or one that
    /// resolves to an invalid URL.
    pub fn resolve(&self, location: &str) -> Result<Self, WebFailure> {
        if location.contains(['\n', '\r']) {
            return Err(invalid("client.redirect_location"));
        }
        let reference = ascii_reference(location.split('#').next().unwrap_or(""));
        if has_scheme(&reference) {
            return Ok(Self::parse(&reference)?.without_dot_segments());
        }
        let scheme = self.scheme.as_str();
        if let Some(network) = reference.strip_prefix("//") {
            let named = Self::parse(&format!("{scheme}{SCHEME_SEPARATOR}{network}"))?;
            return Ok(named.without_dot_segments());
        }
        let base_path = self.target.split('?').next().unwrap_or("/");
        let target = if reference.is_empty() {
            self.target.clone()
        } else if reference.starts_with('/') {
            reference
        } else if reference.starts_with('?') {
            format!("{base_path}{reference}")
        } else {
            let directory = base_path
                .rsplit_once('/')
                .map_or("", |(directory, _)| directory);
            format!("{directory}/{reference}")
        };
        let resolved = Self::parse(&format!(
            "{scheme}{SCHEME_SEPARATOR}{}{target}",
            self.authority
        ))?;
        Ok(resolved.without_dot_segments())
    }

    /// This URL with the `.` and `..` segments of its path resolved (RFC 3986,
    /// section 5.2.4). The query keeps its own.
    fn without_dot_segments(mut self) -> Self {
        let path = self.target.split('?').next().unwrap_or("/");
        let query = &self.target[path.len()..];
        let mut kept: Vec<&str> = Vec::new();
        let mut segments = path.split('/').skip(1).peekable();
        while let Some(segment) = segments.next() {
            let is_dots = matches!(segment, "." | "..");
            if segment == ".." {
                kept.pop();
            }
            if !is_dots {
                kept.push(segment);
            } else if segments.peek().is_none() {
                // A path that ends in dots names a directory.
                kept.push("");
            }
        }
        self.target = format!("/{}{query}", kept.join("/"));
        self
    }

    #[must_use]
    pub const fn scheme(&self) -> Scheme {
        self.scheme
    }
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }
    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }
    /// The origin-form target: a path, with its query.
    #[must_use]
    pub fn target(&self) -> &str {
        &self.target
    }
}

impl std::fmt::Display for ClientUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}{SCHEME_SEPARATOR}{}{}",
            self.scheme.as_str(),
            self.authority,
            self.target
        )
    }
}

/// `host[:port]` or `[ipv6][:port]`, with `default_port` when none is given.
///
/// # Errors
///
/// `INVALID_ARGUMENT` for an empty host, userinfo, a bad IPv6 literal or a
/// port outside `u16`.
pub fn parse_authority(authority: &str, default_port: u16) -> Result<(String, u16), WebFailure> {
    if authority.is_empty() || authority.contains('@') {
        return Err(invalid("client.url_authority"));
    }
    let port_of = |text: &str| text.parse::<u16>().map_err(|_| invalid("client.port"));
    if let Some(host) = authority.strip_prefix('[') {
        let close = host
            .find(']')
            .ok_or_else(|| invalid("client.ipv6_authority"))?;
        let (address, suffix) = host.split_at(close);
        if address.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(invalid("client.ipv6_authority"));
        }
        let port = match suffix.get(1..).filter(|suffix| !suffix.is_empty()) {
            None => default_port,
            Some(suffix) => port_of(
                suffix
                    .strip_prefix(':')
                    .ok_or_else(|| invalid("client.ipv6_authority"))?,
            )?,
        };
        return Ok((address.to_owned(), port));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port_of(port)?),
        None => (authority, default_port),
    };
    if host.is_empty() {
        return Err(invalid("client.url_authority"));
    }
    Ok((host.to_owned(), port))
}

/// Whether `reference` starts with a scheme (RFC 3986, section 3.1).
fn has_scheme(reference: &str) -> bool {
    let end = reference.find([':', '/', '?']).unwrap_or(reference.len());
    let (name, rest) = reference.split_at(end);
    rest.starts_with(':')
        && name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte))
}

/// `reference` with every byte outside ASCII percent-encoded: a request target
/// holds ASCII only (RFC 3986, section 2.1).
fn ascii_reference(reference: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(reference.len());
    for byte in reference.bytes() {
        if byte.is_ascii() {
            out.push(char::from(byte));
        } else {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
