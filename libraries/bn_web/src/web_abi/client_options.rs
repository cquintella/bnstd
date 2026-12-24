// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The members of `TLSClientConfig`, `Proxy` and `RetryPolicy`, and the
//! `Client.NewUnverified` and `Client.Use*` options (WEB-OPTIONS-1).

use std::ffi::c_char;
use std::sync::{Arc, Mutex};

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::shared_bytes::read_shared_bytes;
use bn_provider_abi::{member, stop_member, void_member};

use super::handles::{
    ClientEntry, ClientValue, CookieJarValue, ProxyValue, RetryValue, TlsClientValue, publish, with,
};
use super::outcome::{Done, Fail, not_live, text};
use crate::catalog::generated::web as txt;
use crate::web_error::WebFailure;

/// The attempts and the delay a `RetryPolicy` accepts.
const RETRY_ATTEMPTS: std::ops::RangeInclusive<i32> = 1..=8;
const RETRY_DELAY_MS: std::ops::RangeInclusive<i32> = 0..=60_000;
/// `ADDRESS_ANY`, `ADDRESS_IPV4` and `ADDRESS_IPV6`.
const ADDRESS_FAMILIES: std::ops::RangeInclusive<i32> = 0..=2;
const SHA256_BYTES: usize = 32;

/// TLS client verification and protocol options.
#[derive(Clone, Debug, Default)]
pub struct TlsClientOptions {
    pub unverified: bool,
    pub only_tls12: bool,
    pub pins: Vec<[u8; SHA256_BYTES]>,
}

/// Proxy scheme variant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProxyKind {
    Http,
    Https,
    Socks5,
    Socks5Hostname,
}

/// Validated client proxy configuration.
#[derive(Clone, Debug)]
pub struct ProxyConfig {
    pub kind: ProxyKind,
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

fn parse_proxy(
    url_str: &str,
    kind: ProxyKind,
    basic_auth: Option<String>,
) -> Result<ProxyConfig, WebFailure> {
    let trimmed = url_str.trim();
    let rest = match kind {
        ProxyKind::Http => trimmed
            .strip_prefix("http://")
            .or_else(|| trimmed.strip_prefix("https://")),
        ProxyKind::Https => trimmed.strip_prefix("https://"),
        ProxyKind::Socks5 => trimmed.strip_prefix("socks5://"),
        ProxyKind::Socks5Hostname => trimmed
            .strip_prefix("socks5h://")
            .or_else(|| trimmed.strip_prefix("socks5://")),
    }
    .ok_or_else(|| WebFailure::InvalidUrl(txt::MSG_UNSUPPORTED_PROXY_URL_SCHEME.into()))?;
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    let default_port = match kind {
        ProxyKind::Http => 8080,
        ProxyKind::Https => 443,
        ProxyKind::Socks5 | ProxyKind::Socks5Hostname => 1080,
    };
    let (host, port) = crate::web::url::parse_authority(authority, default_port)?;
    Ok(ProxyConfig {
        kind,
        host,
        port,
        basic_auth,
    })
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

// ---- TLSClientConfig --------------------------------------------------------

stop_member!(bn_web_tls_client_config_create() -> u64, |ctx| {
    publish(ctx, TlsClientValue(TlsClientOptions::default()))
});

member!(
    bn_web_tls_client_config_system_trust() -> u64,
    "TLSClientConfig.SystemTrust",
    |ctx| publish(ctx, TlsClientValue(TlsClientOptions::default()))
);

member!(
    bn_web_tls_client_config_unverified() -> u64,
    "TLSClientConfig.Unverified",
    |ctx| publish(ctx, TlsClientValue(TlsClientOptions {
        unverified: true,
        ..TlsClientOptions::default()
    }))
);

member!(
    bn_web_tls_client_config_only_tls12() -> u64,
    "TLSClientConfig.OnlyTls12",
    |ctx| publish(ctx, TlsClientValue(TlsClientOptions {
        only_tls12: true,
        ..TlsClientOptions::default()
    }))
);

/// A new configuration: the one of `handle` and the pin of `digest`.
fn with_pin(ctx: &bn_ctx, handle: u64, digest: u64) -> Done<u64> {
    let bytes = read_shared_bytes(ctx, digest).ok_or_else(|| {
        WebFailure::InvalidArgument(txt::MSG_PIN_DIGEST_HANDLE_IS_NOT_LIVE.into())
    })?;
    let pin: [u8; SHA256_BYTES] = bytes.try_into().map_err(|_| {
        WebFailure::InvalidArgument(txt::MSG_TLS_PIN_DIGEST_MUST_BE_32_BYTES_SHA.into())
    })?;
    let mut options = with(ctx, handle, |config: &mut TlsClientValue| {
        Ok(config.0.clone())
    })?;
    options.pins.push(pin);
    publish(ctx, TlsClientValue(options))
}

member!(
    bn_web_tls_client_config_with_pin(handle: u64, digest: u64) -> u64,
    "TLSClientConfig.WithPin",
    |ctx| with_pin(ctx, handle, digest)
);

member!(
    bn_web_tls_client_config_add_pin(handle: u64, digest: u64) -> u64,
    "TLSClientConfig.AddPin",
    |ctx| with_pin(ctx, handle, digest)
);

// ---- Proxy ------------------------------------------------------------------

stop_member!(bn_web_proxy_create(url: *const c_char) -> u64, |ctx| {
    // The constructor has no `OR Error`: `Client.UseProxy` refuses the proxy
    // of a URL it cannot use.
    let proxy = text(ctx, url).and_then(|url| parse_proxy(url, ProxyKind::Http, None));
    publish(ctx, ProxyValue(proxy))
});

fn proxy(
    ctx: &bn_ctx,
    url: *const c_char,
    kind: ProxyKind,
    basic_auth: Option<String>,
) -> Done<u64> {
    let proxy = parse_proxy(text(ctx, url)?, kind, basic_auth)?;
    publish(ctx, ProxyValue(Ok(proxy)))
}

member!(bn_web_proxy_http(url: *const c_char) -> u64, "Proxy.Http", |ctx| {
    proxy(ctx, url, ProxyKind::Http, None)
});

member!(
    bn_web_proxy_http_basic(
        url: *const c_char,
        user: *const c_char,
        password: *const c_char
    ) -> u64,
    "Proxy.HttpBasic",
    |ctx| {
        let (user, password) = (text(ctx, user)?, text(ctx, password)?);
        let encoded = base64_encode(format!("{user}:{password}").as_bytes());
        proxy(ctx, url, ProxyKind::Http, Some(format!("Basic {encoded}")))
    }
);

member!(bn_web_proxy_https(url: *const c_char) -> u64, "Proxy.Https", |ctx| {
    proxy(ctx, url, ProxyKind::Https, None)
});

member!(bn_web_proxy_socks5(url: *const c_char) -> u64, "Proxy.Socks5", |ctx| {
    proxy(ctx, url, ProxyKind::Socks5, None)
});

member!(
    bn_web_proxy_socks5_hostname(url: *const c_char) -> u64,
    "Proxy.Socks5Hostname",
    |ctx| proxy(ctx, url, ProxyKind::Socks5Hostname, None)
);

// ---- RetryPolicy ------------------------------------------------------------

stop_member!(bn_web_retry_policy_create() -> u64, |ctx| {
    publish(ctx, RetryValue(RetryConfig::default()))
});

stop_member!(bn_web_retry_policy_none() -> u64, |ctx| {
    publish(ctx, RetryValue(RetryConfig::default()))
});

member!(
    bn_web_retry_policy_on_transport(attempts: i32, delay_ms: i32) -> u64,
    "RetryPolicy.OnTransport",
    |ctx| {
        if !RETRY_ATTEMPTS.contains(&attempts) || !RETRY_DELAY_MS.contains(&delay_ms) {
            return Err(WebFailure::InvalidArgument(crate::catalog::fill(
                "client.retry_bounds",
                &[("attempts", RETRY_ATTEMPTS.end()), ("delay", RETRY_DELAY_MS.end())],
            ))
            .into());
        }
        publish(ctx, RetryValue(RetryConfig {
            attempts: attempts.unsigned_abs(),
            delay_ms: delay_ms.unsigned_abs().into(),
        }))
    }
);

// ---- Client options ---------------------------------------------------------

member!(bn_web_client_native_new_unverified() -> u64, "Client.NewUnverified", |ctx| {
    crate::host_facts::learn(ctx);
    let mut client = ClientEntry::default();
    client.options.tls.unverified = true;
    publish(ctx, ClientValue(client))
});

/// Changes the options of an open `Client`.
fn change(ctx: &bn_ctx, client: u64, change: impl FnOnce(&mut ClientOptions)) -> Done<()> {
    Ok(with(ctx, client, |client: &mut ClientValue| {
        if client.0.closed {
            return Err(not_live("client.closed"));
        }
        change(&mut client.0.options);
        Ok(())
    })?)
}

void_member!(bn_web_client_use_proxy(client: u64, proxy: u64), "Client.UseProxy", |ctx| {
    let proxy = with(ctx, proxy, |proxy: &mut ProxyValue| proxy.0.clone())?;
    change(ctx, client, |options| options.proxy = Some(proxy))
});

void_member!(bn_web_client_use_cookies(client: u64, jar: u64), "Client.UseCookies", |ctx| {
    let jar = with(ctx, jar, |jar: &mut CookieJarValue| Ok(Arc::clone(&jar.0)))?;
    change(ctx, client, |options| options.cookie_jar = Some(jar))
});

void_member!(bn_web_client_use_tls(client: u64, config: u64), "Client.UseTLS", |ctx| {
    let config = with(ctx, config, |config: &mut TlsClientValue| Ok(config.0.clone()))?;
    change(ctx, client, |options| options.tls = config)
});

void_member!(bn_web_client_use_retry(client: u64, retry: u64), "Client.UseRetry", |ctx| {
    let retry = with(ctx, retry, |retry: &mut RetryValue| Ok(retry.0))?;
    change(ctx, client, |options| options.retry = retry)
});

void_member!(
    bn_web_client_use_addresses(client: u64, family: i32),
    "Client.UseAddresses",
    |ctx| {
        if !ADDRESS_FAMILIES.contains(&family) {
            return Err(WebFailure::InvalidArgument(
                txt::MSG_ADDRESS_FAMILY_MUST_BE_ADDRESS_ANY_0_ADDRESS.into(),
            )
            .into());
        }
        change(ctx, client, |options| options.address_family = family)
    }
);
