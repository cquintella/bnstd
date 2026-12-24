// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI exports for `TLSClientConfig`, `Proxy`, `RetryPolicy`, and
//! `Client.NewUnverified` / `Client.Use*` options (WEB-OPTIONS-1).

use crate::catalog::generated::web as txt;
use std::ffi::{CStr, c_char, c_void};
use std::sync::{Arc, Mutex};

use bn_provider_abi::host::destroy_arc_payload;

use super::{
    BN_WEB_OK, CLIENT_ARC_CLASS, COOKIE_JAR_ARC_CLASS, ClientEntry, WebFailure, arc_register,
    bn_ctx, bn_web_client_destroy, guarded, read_crypto_bytes, record_failure, string_text,
    with_arc, write_handle,
};

pub(crate) const TLS_CLIENT_CONFIG_ARC_CLASS: &CStr =
    bn_provider_abi::c_text!(txt::CLASS_TLS_CLIENT_CONFIG);
pub(crate) const PROXY_ARC_CLASS: &CStr = bn_provider_abi::c_text!(txt::CLASS_PROXY);
pub(crate) const RETRY_POLICY_ARC_CLASS: &CStr = bn_provider_abi::c_text!(txt::CLASS_RETRY_POLICY);

const MAX_RETRY_ATTEMPTS: i32 = 10;
const MAX_RETRY_DELAY_MS: i32 = 60_000;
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

// ---- Destructors ---------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_client_config_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<TlsClientOptions>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_proxy_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<Option<ProxyConfig>>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_retry_policy_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<RetryConfig>>(payload);
}

// ---- TLSClientConfig -----------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_client_config_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            TLS_CLIENT_CONFIG_ARC_CLASS,
            TlsClientOptions::default(),
            bn_web_tls_client_config_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_client_config_system_trust(
    ctx: *const bn_ctx,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let handle = arc_register(
            ctx,
            TLS_CLIENT_CONFIG_ARC_CLASS,
            TlsClientOptions::default(),
            bn_web_tls_client_config_destroy,
        );
        write_handle(ctx, out_handle, handle)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_client_config_unverified(
    ctx: *const bn_ctx,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let handle = arc_register(
            ctx,
            TLS_CLIENT_CONFIG_ARC_CLASS,
            TlsClientOptions {
                unverified: true,
                ..TlsClientOptions::default()
            },
            bn_web_tls_client_config_destroy,
        );
        write_handle(ctx, out_handle, handle)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_client_config_only_tls12(
    ctx: *const bn_ctx,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let handle = arc_register(
            ctx,
            TLS_CLIENT_CONFIG_ARC_CLASS,
            TlsClientOptions {
                only_tls12: true,
                ..TlsClientOptions::default()
            },
            bn_web_tls_client_config_destroy,
        );
        write_handle(ctx, out_handle, handle)
    })
}

fn tls_config_add_pin(
    ctx: *const bn_ctx,
    operation: &str,
    handle: u64,
    digest_handle: u64,
    out_handle: *mut u64,
) -> i32 {
    let Some(bytes) = read_crypto_bytes(ctx, digest_handle) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument(txt::MSG_PIN_DIGEST_HANDLE_IS_NOT_LIVE.into()),
        );
    };
    let Ok(pin): Result<[u8; SHA256_BYTES], _> = bytes.try_into() else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument(txt::MSG_TLS_PIN_DIGEST_MUST_BE_32_BYTES_SHA.into()),
        );
    };
    let Some(mut next) =
        with_arc::<TlsClientOptions, _>(ctx, handle, TLS_CLIENT_CONFIG_ARC_CLASS, |c| c.clone())
    else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::Closed(txt::MSG_TLSCLIENTCONFIG_HANDLE_IS_NOT_LIVE.into()),
        );
    };
    next.pins.push(pin);
    let new_handle = arc_register(
        ctx,
        TLS_CLIENT_CONFIG_ARC_CLASS,
        next,
        bn_web_tls_client_config_destroy,
    );
    write_handle(ctx, out_handle, new_handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_client_config_with_pin(
    ctx: *const bn_ctx,
    handle: u64,
    digest_handle: u64,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        tls_config_add_pin(
            ctx,
            "TLSClientConfig.WithPin",
            handle,
            digest_handle,
            out_handle,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_client_config_add_pin(
    ctx: *const bn_ctx,
    handle: u64,
    digest_handle: u64,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        tls_config_add_pin(
            ctx,
            "TLSClientConfig.AddPin",
            handle,
            digest_handle,
            out_handle,
        )
    })
}

// ---- Proxy ---------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_proxy_create(ctx: *const bn_ctx, url: *const c_char) -> u64 {
    std::panic::catch_unwind(|| {
        let parsed =
            string_text(ctx, url).and_then(|u| parse_proxy(&u, ProxyKind::Http, None).ok());
        arc_register(ctx, PROXY_ARC_CLASS, parsed, bn_web_proxy_destroy)
    })
    .unwrap_or(0)
}

fn create_proxy_checked(
    ctx: *const bn_ctx,
    operation: &str,
    url: *const c_char,
    kind: ProxyKind,
    basic_auth: Option<String>,
    out_handle: *mut u64,
) -> i32 {
    let Some(url_str) = string_text(ctx, url) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidUrl(txt::MSG_INVALID_PROXY_URL.into()),
        );
    };
    let parsed = match parse_proxy(&url_str, kind, basic_auth) {
        Ok(cfg) => cfg,
        Err(err) => return record_failure(ctx, operation, &err),
    };
    let handle = arc_register(ctx, PROXY_ARC_CLASS, Some(parsed), bn_web_proxy_destroy);
    write_handle(ctx, out_handle, handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_proxy_http(
    ctx: *const bn_ctx,
    url: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| create_proxy_checked(ctx, "Proxy.Http", url, ProxyKind::Http, None, out_handle))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_proxy_http_basic(
    ctx: *const bn_ctx,
    url: *const c_char,
    user: *const c_char,
    password: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let (Some(u), Some(p)) = (string_text(ctx, user), string_text(ctx, password)) else {
            return record_failure(
                ctx,
                "Proxy.HttpBasic",
                &WebFailure::InvalidArgument(txt::MSG_INVALID_PROXY_CREDENTIALS.into()),
            );
        };
        let encoded = base64_encode(format!("{u}:{p}").as_bytes());
        create_proxy_checked(
            ctx,
            "Proxy.HttpBasic",
            url,
            ProxyKind::Http,
            Some(format!("Basic {encoded}")),
            out_handle,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_proxy_https(
    ctx: *const bn_ctx,
    url: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| create_proxy_checked(ctx, "Proxy.Https", url, ProxyKind::Https, None, out_handle))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_proxy_socks5(
    ctx: *const bn_ctx,
    url: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        create_proxy_checked(
            ctx,
            "Proxy.Socks5",
            url,
            ProxyKind::Socks5,
            None,
            out_handle,
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_proxy_socks5_hostname(
    ctx: *const bn_ctx,
    url: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        create_proxy_checked(
            ctx,
            "Proxy.Socks5Hostname",
            url,
            ProxyKind::Socks5Hostname,
            None,
            out_handle,
        )
    })
}

// ---- RetryPolicy ---------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_retry_policy_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            RETRY_POLICY_ARC_CLASS,
            RetryConfig::default(),
            bn_web_retry_policy_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_retry_policy_none(ctx: *const bn_ctx, out_handle: *mut u64) -> i32 {
    guarded(|| {
        let handle = arc_register(
            ctx,
            RETRY_POLICY_ARC_CLASS,
            RetryConfig::default(),
            bn_web_retry_policy_destroy,
        );
        write_handle(ctx, out_handle, handle)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_retry_policy_on_transport(
    ctx: *const bn_ctx,
    attempts: i32,
    delay_ms: i32,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        if !(1..=MAX_RETRY_ATTEMPTS).contains(&attempts)
            || !(0..=MAX_RETRY_DELAY_MS).contains(&delay_ms)
        {
            return record_failure(
                ctx,
                "RetryPolicy.OnTransport",
                &WebFailure::InvalidArgument(
                    txt::MSG_RETRY_ATTEMPTS_MUST_BE_1_10_AND_DELAYMS.into(),
                ),
            );
        }
        let cfg = RetryConfig {
            attempts: u32::try_from(attempts).unwrap_or(1),
            delay_ms: u64::try_from(delay_ms).unwrap_or(0),
        };
        let handle = arc_register(
            ctx,
            RETRY_POLICY_ARC_CLASS,
            cfg,
            bn_web_retry_policy_destroy,
        );
        write_handle(ctx, out_handle, handle)
    })
}

// ---- Client.NewUnverified & Client.Use* ----------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_native_new_unverified(
    ctx: *const bn_ctx,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let mut options = ClientOptions::default();
        options.tls.unverified = true;
        let entry = ClientEntry {
            access_logs: crate::web::AccessLogQueue::default(),
            closed: false,
            options,
        };
        let handle = arc_register(ctx, CLIENT_ARC_CLASS, entry, bn_web_client_destroy);
        write_handle(ctx, out_handle, handle)
    })
}

fn mutate_open_client(
    ctx: *const bn_ctx,
    operation: &str,
    client_handle: u64,
    update: impl FnOnce(&mut ClientOptions),
) -> i32 {
    match with_arc::<ClientEntry, _>(ctx, client_handle, CLIENT_ARC_CLASS, |entry| {
        if entry.closed {
            return false;
        }
        update(&mut entry.options);
        true
    }) {
        Some(true) => BN_WEB_OK,
        _ => record_failure(
            ctx,
            operation,
            &WebFailure::Closed(crate::catalog::text("client.closed").into()),
        ),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_use_proxy(
    ctx: *const bn_ctx,
    client_handle: u64,
    proxy_handle: u64,
) -> i32 {
    guarded(|| {
        let Some(Some(proxy_cfg)) =
            with_arc::<Option<ProxyConfig>, _>(ctx, proxy_handle, PROXY_ARC_CLASS, |p| p.clone())
        else {
            return record_failure(
                ctx,
                "Client.UseProxy",
                &WebFailure::InvalidArgument(txt::MSG_PROXY_HANDLE_IS_NOT_LIVE_OR_VALID.into()),
            );
        };
        mutate_open_client(ctx, "Client.UseProxy", client_handle, |opts| {
            opts.proxy = Some(proxy_cfg);
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_use_cookies(
    ctx: *const bn_ctx,
    client_handle: u64,
    jar_handle: u64,
) -> i32 {
    guarded(|| {
        let Some(jar_arc) = with_arc::<Arc<Mutex<crate::web_state::CookieJar>>, _>(
            ctx,
            jar_handle,
            COOKIE_JAR_ARC_CLASS,
            |arc| Arc::clone(arc),
        ) else {
            return record_failure(
                ctx,
                "Client.UseCookies",
                &WebFailure::Closed(txt::MSG_COOKIE_JAR_HANDLE_IS_NOT_LIVE.into()),
            );
        };
        mutate_open_client(ctx, "Client.UseCookies", client_handle, |opts| {
            opts.cookie_jar = Some(jar_arc);
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_use_tls(
    ctx: *const bn_ctx,
    client_handle: u64,
    tls_handle: u64,
) -> i32 {
    guarded(|| {
        let Some(tls_cfg) =
            with_arc::<TlsClientOptions, _>(ctx, tls_handle, TLS_CLIENT_CONFIG_ARC_CLASS, |c| {
                c.clone()
            })
        else {
            return record_failure(
                ctx,
                "Client.UseTLS",
                &WebFailure::Closed(txt::MSG_TLSCLIENTCONFIG_HANDLE_IS_NOT_LIVE.into()),
            );
        };
        mutate_open_client(ctx, "Client.UseTLS", client_handle, |opts| {
            opts.tls = tls_cfg;
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_use_retry(
    ctx: *const bn_ctx,
    client_handle: u64,
    retry_handle: u64,
) -> i32 {
    guarded(|| {
        let Some(retry_cfg) =
            with_arc::<RetryConfig, _>(ctx, retry_handle, RETRY_POLICY_ARC_CLASS, |cfg| *cfg)
        else {
            return record_failure(
                ctx,
                "Client.UseRetry",
                &WebFailure::Closed(txt::MSG_RETRYPOLICY_HANDLE_IS_NOT_LIVE.into()),
            );
        };
        mutate_open_client(ctx, "Client.UseRetry", client_handle, |opts| {
            opts.retry = retry_cfg;
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_use_addresses(
    ctx: *const bn_ctx,
    client_handle: u64,
    family: i32,
) -> i32 {
    guarded(|| {
        if !(0..=2).contains(&family) {
            return record_failure(
                ctx,
                "Client.UseAddresses",
                &WebFailure::InvalidArgument(
                    txt::MSG_ADDRESS_FAMILY_MUST_BE_ADDRESS_ANY_0_ADDRESS.into(),
                ),
            );
        }
        mutate_open_client(ctx, "Client.UseAddresses", client_handle, |opts| {
            opts.address_family = family;
        })
    })
}
