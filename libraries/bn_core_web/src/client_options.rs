// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The options of a client: how it checks TLS, its proxy, its retries.

use std::sync::{Arc, Mutex};

use crate::catalog::generated::web as txt;
use crate::web_error::WebFailure;

/// The bytes of a pinned SHA-256 digest.
pub const PIN_BYTES: usize = 32;
/// The connection to a proxy is not encrypted, so no other scheme is taken: the
/// credentials would go in the clear under a URL that says they do not.
const PROXY_SCHEME: &str = "http://";
const PROXY_PORT: u16 = 8080;

/// TLS client verification and protocol options.
#[derive(Clone, Debug, Default)]
pub struct TlsClientOptions {
    pub unverified: bool,
    pub pins: Vec<[u8; PIN_BYTES]>,
}

/// Validated client proxy configuration.
#[derive(Clone, Debug)]
pub struct ProxyConfig {
    pub host: String,
    pub port: u16,
    pub basic_auth: Option<String>,
}

/// Validated retry policy for transient transport failures.
#[derive(Clone, Copy, Debug)]
pub struct RetryConfig {
    pub attempts: u32,
    pub delay_ms: u64,
}

impl Default for RetryConfig {
    fn default() -> Self {
        Self {
            attempts: 1,
            delay_ms: 0,
        }
    }
}

/// Full per-client runtime options attached to `ClientEntry`.
#[derive(Clone, Default)]
pub struct ClientOptions {
    pub tls: TlsClientOptions,
    pub proxy: Option<ProxyConfig>,
    pub retry: RetryConfig,
    pub address_family: i32,
    pub cookie_jar: Option<Arc<Mutex<crate::web_state::CookieJar>>>,
}

impl std::fmt::Debug for ClientOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientOptions")
            .field("tls", &self.tls)
            .field("proxy", &self.proxy)
            .field("retry", &self.retry)
            .field("address_family", &self.address_family)
            .field("has_cookie_jar", &self.cookie_jar.is_some())
            .finish()
    }
}

/// The proxy `url_str` names.
pub fn parse_proxy(url_str: &str, basic_auth: Option<String>) -> Result<ProxyConfig, WebFailure> {
    let trimmed = url_str.trim();
    let rest = trimmed
        .strip_prefix(PROXY_SCHEME)
        .ok_or_else(|| WebFailure::InvalidUrl(txt::MSG_UNSUPPORTED_PROXY_URL_SCHEME.into()))?;
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let (host, port) = crate::web::url::parse_authority(authority, PROXY_PORT)?;
    Ok(ProxyConfig {
        host,
        port,
        basic_auth,
    })
}
