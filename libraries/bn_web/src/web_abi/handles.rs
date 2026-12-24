// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNWeb` handle classes as host ARC payloads (`HOST.NativeHandle`).
//! A live server of `bni` runs its handlers on threads with no host context
//! of their own, so their `Request` and `Response` live in this library.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::arc::{ArcClass, publish_arc, with_arc};
use bn_provider_abi::define_arc_class;

use super::callback::CallbackHandler;
use super::client_options::{ClientOptions, ProxyConfig, RetryConfig, TlsClientOptions};
use super::outcome::{Done, not_live};
use crate::catalog::generated::{web as txt, web_abi as names};
use crate::web_error::WebFailure;

/// A handle class with the text of a handle that is not live.
pub(crate) trait WebClass: ArcClass {
    const NOT_LIVE: &'static str;
}

macro_rules! web_class {
    ($wrapper:ident($payload:ty), $name:expr, $destroy:ident, $not_live:literal) => {
        define_arc_class!(pub(crate) $wrapper($payload), $name, $destroy);

        impl WebClass for $wrapper {
            const NOT_LIVE: &'static str = $not_live;
        }
    };
}

/// The state of a `Server` and the BN functions it calls.
pub(crate) struct ServerEntry {
    pub(crate) state: Arc<Mutex<crate::web::ServerState>>,
    pub(crate) filters: Vec<CallbackHandler>,
    pub(crate) routes: Vec<(String, String, CallbackHandler)>,
}

#[derive(Default)]
pub(crate) struct ClientEntry {
    pub(crate) access_logs: crate::web::AccessLogQueue,
    pub(crate) closed: bool,
    pub(crate) options: ClientOptions,
}

web_class!(
    AccessRecordValue(crate::web::AccessLogRecord),
    bn_provider_abi::c_text!(txt::CLASS_ACCESS_RECORD),
    bn_web_access_record_destroy,
    "values.closed"
);
web_class!(
    ClientValue(ClientEntry),
    bn_provider_abi::c_text!(names::CLASS_CLIENT),
    bn_web_client_destroy,
    "client.closed"
);
web_class!(
    ReplyValue(crate::web::ClientReply),
    bn_provider_abi::c_text!(names::CLASS_CLIENT_REPLY),
    bn_web_client_reply_destroy,
    "values.closed"
);
web_class!(
    CookieJarValue(Arc<Mutex<crate::web_state::CookieJar>>),
    bn_provider_abi::c_text!(names::CLASS_COOKIE_JAR),
    bn_web_cookie_jar_destroy,
    "cookie.jar_closed"
);
web_class!(
    FieldsValue(crate::web::Fields),
    bn_provider_abi::c_text!(names::CLASS_FIELDS),
    bn_web_fields_destroy,
    "msg.fields_handle_is_not_live"
);
web_class!(
    FormValue(crate::web::Form),
    bn_provider_abi::c_text!(names::CLASS_FORM),
    bn_web_form_destroy,
    "msg.form_handle_is_not_live"
);
web_class!(
    HeaderValuesValue(crate::web::HeaderValues),
    bn_provider_abi::c_text!(names::CLASS_HEADER_VALUES),
    bn_web_header_values_destroy,
    "values.closed"
);
web_class!(
    HeadersValue(crate::web::Headers),
    bn_provider_abi::c_text!(names::CLASS_HEADERS),
    bn_web_headers_destroy,
    "msg.headers_handle_is_not_live"
);
web_class!(
    ProxyValue(Result<ProxyConfig, WebFailure>),
    bn_provider_abi::c_text!(txt::CLASS_PROXY),
    bn_web_proxy_destroy,
    "msg.proxy_handle_is_not_live_or_valid"
);
web_class!(
    QueryValue(crate::web::Query),
    bn_provider_abi::c_text!(names::CLASS_QUERY),
    bn_web_query_destroy,
    "msg.query_handle_is_not_live"
);
web_class!(
    QueryValuesValue(crate::web::QueryValues),
    bn_provider_abi::c_text!(names::CLASS_QUERY_VALUES),
    bn_web_query_values_destroy,
    "values.closed"
);
web_class!(
    RequestValue(crate::web::Request),
    bn_provider_abi::c_text!(names::CLASS_REQUEST),
    bn_web_request_destroy,
    "request.closed"
);
web_class!(
    ResponseValue(crate::web::Response),
    bn_provider_abi::c_text!(names::CLASS_RESPONSE),
    bn_web_response_destroy,
    "response.closed"
);
web_class!(
    RetryValue(RetryConfig),
    bn_provider_abi::c_text!(txt::CLASS_RETRY_POLICY),
    bn_web_retry_policy_destroy,
    "msg.retrypolicy_handle_is_not_live"
);
web_class!(
    ScraperValue(Result<crate::web_state::Scraper, WebFailure>),
    bn_provider_abi::c_text!(names::CLASS_SCRAPER),
    bn_web_scraper_destroy,
    "scraper.closed"
);
web_class!(
    ServerValue(ServerEntry),
    bn_provider_abi::c_text!(names::CLASS_SERVER),
    bn_web_server_destroy,
    "server.closed"
);
web_class!(
    ServerOptionsValue(crate::web::ServerOptions),
    bn_provider_abi::c_text!(names::CLASS_SERVER_OPTIONS),
    bn_web_server_options_destroy,
    "server.options_not_live"
);
web_class!(
    SessionValue(Option<crate::web::sessions::RequestSession>),
    bn_provider_abi::c_text!(names::CLASS_SESSION),
    bn_web_session_destroy,
    "session.closed"
);
web_class!(
    SessionStoreValue(Result<crate::web_state::SessionStore, WebFailure>),
    bn_provider_abi::c_text!(names::CLASS_SESSION_STORE),
    bn_web_session_store_destroy,
    "session.store_closed"
);
web_class!(
    TlsClientValue(TlsClientOptions),
    bn_provider_abi::c_text!(txt::CLASS_TLS_CLIENT_CONFIG),
    bn_web_tls_client_config_destroy,
    "msg.tlsclientconfig_handle_is_not_live"
);
web_class!(
    TlsConfigValue(Result<Arc<rustls::ServerConfig>, WebFailure>),
    bn_provider_abi::c_text!(names::CLASS_TLS_CONFIG),
    bn_web_tls_config_destroy,
    "server.tls_config_not_live"
);

/// Registers `value` with the host ARC and returns its handle.
pub(crate) fn publish<T: ArcClass>(ctx: &bn_ctx, value: T) -> Done<u64> {
    publish_arc(ctx, value).ok_or_else(|| {
        WebFailure::Unavailable(txt::MSG_HOST_HANDLE_REGISTRATION_FAILED.into()).into()
    })
}

/// Runs `operation` on the payload of `handle`. A dead handle, one of another
/// class, or a payload whose earlier call panicked mid-change is refused.
pub(crate) fn with<T: WebClass, R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut T) -> Result<R, WebFailure>,
) -> Result<R, WebFailure> {
    with_arc(ctx, handle, || not_live(T::NOT_LIVE), operation)
}

/// Runs `operation` on the locked state of the `Server` handle.
pub(crate) fn server_state<R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut crate::web::ServerState) -> Result<R, WebFailure>,
) -> Result<R, WebFailure> {
    with(ctx, handle, |server: &mut ServerValue| {
        operation(
            &mut server
                .0
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    })
}

/// Runs `operation` on the locked jar of the `CookieJar` handle.
pub(crate) fn cookie_jar<R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut crate::web_state::CookieJar) -> Result<R, WebFailure>,
) -> Result<R, WebFailure> {
    let jar = with(ctx, handle, |jar: &mut CookieJarValue| {
        Ok(Arc::clone(&jar.0))
    })?;
    let mut jar = jar.lock().unwrap_or_else(PoisonError::into_inner);
    operation(&mut jar)
}

/// The options of an open `Client`.
/// The options of a client that is open and may use the network.
pub(crate) fn active_client(ctx: &bn_ctx, handle: u64) -> Result<ClientOptions, WebFailure> {
    let options = with(ctx, handle, |client: &mut ClientValue| {
        if client.0.closed {
            return Err(not_live(ClientValue::NOT_LIVE));
        }
        Ok(client.0.options.clone())
    })?;
    network_allowed(ctx)?;
    Ok(options)
}

/// Fails when the policy of the program denies `HOST.Net`.
pub(crate) fn network_allowed(ctx: &bn_ctx) -> Result<(), WebFailure> {
    if bn_provider_abi::host::host_allows(ctx, c"Net") {
        Ok(())
    } else {
        let denied = crate::catalog::text("network.denied");
        Err(WebFailure::Unavailable(denied.into()))
    }
}

// ---- Requests and responses of worker threads -------------------------------

/// Handle range of the values this library keeps itself. It never collides
/// with host ARC handles, which start at 1.
const WORKER_HANDLE_BASE: u64 = 1_u64 << 62;
static NEXT_WORKER_HANDLE: AtomicU64 = AtomicU64::new(WORKER_HANDLE_BASE);

/// The values of one class kept for the handlers under way.
struct WorkerValues<T>(Mutex<HashMap<u64, Arc<Mutex<T>>>>);

impl<T> WorkerValues<T> {
    fn new() -> Self {
        Self(Mutex::new(HashMap::new()))
    }

    fn values(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Arc<Mutex<T>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn insert(&self, value: T) -> u64 {
        let id = NEXT_WORKER_HANDLE.fetch_add(1, Ordering::Relaxed);
        self.values().insert(id, Arc::new(Mutex::new(value)));
        id
    }

    fn get(&self, id: u64) -> Option<Arc<Mutex<T>>> {
        self.values().get(&id).cloned()
    }

    fn remove(&self, id: u64) -> Option<Arc<Mutex<T>>> {
        self.values().remove(&id)
    }
}

static WORKER_REQUESTS: LazyLock<WorkerValues<crate::web::Request>> =
    LazyLock::new(WorkerValues::new);
static WORKER_RESPONSES: LazyLock<WorkerValues<crate::web::Response>> =
    LazyLock::new(WorkerValues::new);

pub(crate) fn insert_worker_request(request: crate::web::Request) -> u64 {
    WORKER_REQUESTS.insert(request)
}

pub(crate) fn remove_worker_request(id: u64) {
    drop(WORKER_REQUESTS.remove(id));
}

pub(crate) fn insert_worker_response(response: crate::web::Response) -> u64 {
    WORKER_RESPONSES.insert(response)
}

pub(crate) fn take_worker_response(id: u64) -> Option<crate::web::Response> {
    let response = WORKER_RESPONSES.remove(id)?;
    let response = response.lock().unwrap_or_else(PoisonError::into_inner);
    Some(response.clone())
}

/// Runs `operation` on the `Request` of `handle`; a worker thread without a
/// host context passes none.
pub(crate) fn with_request<R>(
    ctx: Option<&bn_ctx>,
    handle: u64,
    operation: impl FnOnce(&mut crate::web::Request) -> Result<R, WebFailure>,
) -> Result<R, WebFailure> {
    let dead = || not_live(RequestValue::NOT_LIVE);
    if handle >= WORKER_HANDLE_BASE {
        let request = WORKER_REQUESTS.get(handle).ok_or_else(dead)?;
        let mut request = request.lock().unwrap_or_else(PoisonError::into_inner);
        return operation(&mut request);
    }
    with(
        ctx.ok_or_else(dead)?,
        handle,
        |request: &mut RequestValue| operation(&mut request.0),
    )
}

/// Runs `operation` on the `Response` of `handle`, as [`with_request`].
pub(crate) fn with_response<R>(
    ctx: Option<&bn_ctx>,
    handle: u64,
    operation: impl FnOnce(&mut crate::web::Response) -> Result<R, WebFailure>,
) -> Result<R, WebFailure> {
    let dead = || not_live(ResponseValue::NOT_LIVE);
    if handle >= WORKER_HANDLE_BASE {
        let response = WORKER_RESPONSES.get(handle).ok_or_else(dead)?;
        let mut response = response.lock().unwrap_or_else(PoisonError::into_inner);
        return operation(&mut response);
    }
    with(
        ctx.ok_or_else(dead)?,
        handle,
        |response: &mut ResponseValue| operation(&mut response.0),
    )
}
