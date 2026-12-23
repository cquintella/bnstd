// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(unsafe_code)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::must_use_candidate)]
#![allow(clippy::too_many_arguments)]

//! Isolated ABI-0 C ABI for `BNWeb` (`binding 2`).
//!
//! Provides `bn_web_*` symbols for `bni`, static `bnc`, and `bnc --dynamic-libraries`.
//! Every host interaction (strings, ARC handles, error reports, capabilities,
//! and policy-checked files) crosses through `bn_provider_abi` and the host
//! table `bn_host_v1`; this crate carries zero `bn_rt_*` imports.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::io::Read as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use bn_provider_abi::abi_types::{
    ABI_VERSION, BN_NULL_ARGUMENT, BN_OK, BnCallbackDropFn, BnCallbackError, BnCallbackFn,
    BnCallbackPayload, BnCallbackValue, BnCallbackValueKind, bn_ctx, bn_host_v1,
};
use bn_provider_abi::host::{
    alloc_host_string, destroy_arc_payload, guarded, host_allows, is_valid_out_ptr,
    read_host_string, record_error, register_arc_payload, release_arc_handle, resolve_arc_ref,
    with_validated_ctx,
};

use crate::web_error::WebFailure;
use crate::web_state::CookieOptions;

// ---- Validated Context & String Marshalling ------------------------------

pub(crate) fn with_ctx<R>(ctx: *const bn_ctx, f: impl FnOnce(Option<&bn_ctx>) -> R) -> R {
    // SAFETY: the host guarantees `ctx` is readable for the duration of the call.
    unsafe { with_validated_ctx(ctx, f) }
}

pub(crate) fn c_string(ctx: *const bn_ctx, text: &str) -> *mut c_char {
    with_ctx(ctx, |c| c.and_then(|c| alloc_host_string(c, text))).unwrap_or(std::ptr::null_mut())
}

/// A STRING payload as owned text. Null, any other pointer and invalid UTF-8
/// are `None`: the reader never guesses a C string.
pub(crate) fn string_text(ctx: *const bn_ctx, ptr: *const c_char) -> Option<String> {
    with_ctx(ctx, |c| {
        c.and_then(|c| read_host_string(c, ptr)).map(str::to_owned)
    })
}

/// Writes the value of a `STRING OR Error` export through its out-parameter
/// and returns the success status. A failure returns its status and leaves
/// the slot as the caller set it; a null/unaligned slot allocates nothing.
pub(crate) fn write_string(ctx: *const bn_ctx, out: *mut *mut c_char, text: &str) -> i32 {
    if !is_valid_out_ptr(out) {
        return BN_NULL_ARGUMENT;
    }
    let Some(s) = with_ctx(ctx, |c| c.and_then(|c| alloc_host_string(c, text))) else {
        return record_failure(
            ctx,
            "BNWeb.String",
            &WebFailure::Unavailable("host string allocation failed".into()),
        );
    };
    // SAFETY: `out` is validated non-null and aligned for `*mut c_char`.
    unsafe { out.write(s) };
    BN_WEB_OK
}

/// Writes a newly registered handle to `out`, releasing it if `out` is invalid.
pub(crate) fn write_handle(ctx: *const bn_ctx, out: *mut u64, handle: u64) -> i32 {
    if handle == 0 {
        return record_failure(
            ctx,
            "BNWeb.Handle",
            &WebFailure::Unavailable("host handle registration failed".into()),
        );
    }
    if !is_valid_out_ptr(out) {
        arc_release_handle(ctx, handle);
        return BN_NULL_ARGUMENT;
    }
    // SAFETY: `out` is validated non-null and aligned for `u64`.
    unsafe { out.write(handle) };
    BN_WEB_OK
}

// ---- Static File Reader (via Host File Table or Authorized Mount) --------

/// Reads a regular file up to `max_bytes`. When a host `bn_ctx` is provided,
/// reads through `bn_provider_abi::host_file::ReadFile` so the host policy
/// governs every open.
pub(crate) fn read_static_with_ctx(
    ctx: Option<&bn_ctx>,
    path: &std::path::Path,
    max_bytes: usize,
) -> Result<crate::web::static_files::StaticFileContent, crate::web::static_files::StaticFileError>
{
    use crate::web::static_files::{StaticFileContent, StaticFileError};
    let Some(path_str) = path.to_str() else {
        return Err(StaticFileError::NotFound);
    };
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(StaticFileError::NotFound);
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err(StaticFileError::Forbidden);
        }
        Err(e) => return Err(StaticFileError::Io(e.to_string())),
    };
    if !meta.is_file() {
        return Err(StaticFileError::NotFound);
    }
    if meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX) {
        return Err(StaticFileError::TooLarge);
    }
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());

    if let Some(ctx) = ctx {
        let mut file =
            bn_provider_abi::host_file::ReadFile::open(ctx, path_str).map_err(|err| {
                let io_err = err.into_io_error();
                match io_err.kind() {
                    std::io::ErrorKind::NotFound => StaticFileError::NotFound,
                    std::io::ErrorKind::PermissionDenied => StaticFileError::Forbidden,
                    _ => StaticFileError::Io(io_err.to_string()),
                }
            })?;
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 8192];
        loop {
            let n = file
                .read(&mut chunk)
                .map_err(|e| StaticFileError::Io(e.into_io_error().to_string()))?;
            if n == 0 {
                break;
            }
            if bytes.len().saturating_add(n) > max_bytes {
                return Err(StaticFileError::TooLarge);
            }
            bytes.extend_from_slice(&chunk[..n]);
        }
        return Ok(StaticFileContent { bytes, mtime_secs });
    }

    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(StaticFileError::NotFound);
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return Err(StaticFileError::Forbidden);
        }
        Err(e) => return Err(StaticFileError::Io(e.to_string())),
    };
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 8192];
    loop {
        let n = file
            .read(&mut chunk)
            .map_err(|e| StaticFileError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        if bytes.len().saturating_add(n) > max_bytes {
            return Err(StaticFileError::TooLarge);
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    Ok(StaticFileContent { bytes, mtime_secs })
}

pub(crate) fn read_static_under_policy(
    path: &std::path::Path,
    max_bytes: usize,
) -> Result<crate::web::static_files::StaticFileContent, crate::web::static_files::StaticFileError>
{
    read_static_with_ctx(None, path, max_bytes)
}

// ---- Error Recording -----------------------------------------------------

pub(crate) const BN_WEB_OK: i32 = BN_OK;
pub(crate) const BN_WEB_FAILED: i32 = 1;
/// A boolean crosses the C ABI as `i32`: this value is false, any other is true.
pub(crate) const BN_FALSE: i32 = 0;

pub(crate) fn record_failure(ctx: *const bn_ctx, operation: &str, failure: &WebFailure) -> i32 {
    let mut parts = operation.rsplit('.');
    let method = parts.next().unwrap_or_default();
    let class = parts.next().unwrap_or_default();
    let op_plain = if class.is_empty() || class == "BNWeb" {
        format!("BNWeb.{method}")
    } else {
        format!("BNWeb.{class}.{method}")
    };
    with_ctx(ctx, |c| {
        let _ = record_error(
            c,
            failure.code(),
            &op_plain,
            &failure.message(),
            &failure.cause(),
        );
    });
    BN_WEB_FAILED
}

// ---- Unified Callback Handler (bni & bnc) --------------------------------

pub(crate) struct SharedCallback {
    task: Option<BnCallbackFn>,
    context: *mut c_void,
    drop_context: BnCallbackDropFn,
}

// SAFETY: `SharedCallback` is constructed either by `bni` (thread-safe `HostEnv` +
// `Module` synchronized via `Mutex`/`Arc`) or by `bnc` (stateless trampoline
// function pointer with null context).
unsafe impl Send for SharedCallback {}
// SAFETY: same as `Send`.
unsafe impl Sync for SharedCallback {}

impl Drop for SharedCallback {
    fn drop(&mut self) {
        if let Some(drop_fn) = self.drop_context {
            drop_fn(self.context);
        }
    }
}

#[derive(Clone)]
pub(crate) struct CallbackHandler(pub(crate) Arc<SharedCallback>);

impl CallbackHandler {
    pub(crate) fn from_parts(
        task: Option<BnCallbackFn>,
        context: *mut c_void,
        drop_context: BnCallbackDropFn,
    ) -> Self {
        Self(Arc::new(SharedCallback {
            task,
            context,
            drop_context,
        }))
    }

    pub(crate) fn call(&self, req_handle: u64, resp_handle: u64) -> bool {
        let Some(task) = self.0.task else {
            return false;
        };
        let args = [
            BnCallbackValue {
                kind: BnCallbackValueKind::Handle,
                flags: 0,
                payload: BnCallbackPayload { handle: req_handle },
            },
            BnCallbackValue {
                kind: BnCallbackValueKind::Handle,
                flags: 0,
                payload: BnCallbackPayload {
                    handle: resp_handle,
                },
            },
        ];
        let mut out = BnCallbackValue::null();
        let mut err = BnCallbackError::empty();
        let status = task(self.0.context, args.as_ptr(), 2, &raw mut out, &raw mut err);
        status == 0
    }
}

// ---- Worker-Thread Request/Response Registry (bni mode) ------------------

/// Handle range reserved for provider-local worker-thread `Request`/`Response`
/// handles when the host context is call-scoped (`bni`). Never collides with
/// host ARC handles (which start at 1).
const WORKER_HANDLE_BASE: u64 = 1_u64 << 62;
static NEXT_WORKER_HANDLE: AtomicU64 = AtomicU64::new(WORKER_HANDLE_BASE);

static ACTIVE_REQUESTS: LazyLock<Mutex<HashMap<u64, Arc<Mutex<crate::web::Request>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static ACTIVE_RESPONSES: LazyLock<Mutex<HashMap<u64, Arc<Mutex<crate::web::Response>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn insert_worker_request(req: crate::web::Request) -> u64 {
    let id = NEXT_WORKER_HANDLE.fetch_add(1, Ordering::Relaxed);
    let mut map = ACTIVE_REQUESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.insert(id, Arc::new(Mutex::new(req)));
    id
}

pub(crate) fn remove_worker_request(id: u64) {
    let mut map = ACTIVE_REQUESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.remove(&id);
}

pub(crate) fn insert_worker_response(resp: crate::web::Response) -> u64 {
    let id = NEXT_WORKER_HANDLE.fetch_add(1, Ordering::Relaxed);
    let mut map = ACTIVE_RESPONSES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.insert(id, Arc::new(Mutex::new(resp)));
    id
}

pub(crate) fn take_worker_response(id: u64) -> Option<crate::web::Response> {
    let arc = {
        let mut map = ACTIVE_RESPONSES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.remove(&id)
    }?;
    let guard = arc
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Some(guard.clone())
}

pub(crate) fn with_request<R>(
    ctx: *const bn_ctx,
    handle: u64,
    f: impl FnOnce(&mut crate::web::Request) -> R,
) -> Option<R> {
    if handle >= WORKER_HANDLE_BASE {
        let arc = {
            let map = ACTIVE_REQUESTS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(&handle).cloned()
        }?;
        let mut guard = arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        return Some(f(&mut guard));
    }
    with_arc::<crate::web::Request, R>(ctx, handle, REQUEST_ARC_CLASS, f)
}

pub(crate) fn with_response<R>(
    ctx: *const bn_ctx,
    handle: u64,
    f: impl FnOnce(&mut crate::web::Response) -> R,
) -> Option<R> {
    if handle >= WORKER_HANDLE_BASE {
        let arc = {
            let map = ACTIVE_RESPONSES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(&handle).cloned()
        }?;
        let mut guard = arc
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        return Some(f(&mut guard));
    }
    with_arc::<crate::web::Response, R>(ctx, handle, RESPONSE_ARC_CLASS, f)
}

/// Process-lifetime host table pointer saved when `ctx.host_context` is null
/// (`bnc` static/dynamic mode), so HTTP worker threads can register `Request`
/// and `Response` in `bnc`'s thread-local ARC core.
#[derive(Clone, Copy)]
pub(crate) struct SendHostTable(pub(crate) *const bn_host_v1);

// SAFETY: `bnc`'s static `bn_host_v1` table has `'static` lifetime and
// thread-safe function pointers when `host_context` is null.
unsafe impl Send for SendHostTable {}
// SAFETY: same as `Send`.
unsafe impl Sync for SendHostTable {}

impl SendHostTable {
    pub(crate) fn make_ctx(self) -> bn_ctx {
        bn_ctx {
            abi_version: ABI_VERSION,
            size: u32::try_from(std::mem::size_of::<bn_ctx>()).unwrap_or(0),
            host: self.0,
            host_context: std::ptr::null_mut(),
            copy: std::ptr::null_mut(),
            report: std::ptr::null_mut(),
        }
    }
}

pub(crate) fn capture_static_host_table(ctx: *const bn_ctx) -> Option<SendHostTable> {
    with_ctx(ctx, |c| {
        let c = c?;
        if c.host_context.is_null() && !c.host.is_null() {
            Some(SendHostTable(c.host))
        } else {
            None
        }
    })
}

// ---- State Table & ARC Classes -------------------------------------------

pub(crate) struct ServerEntry {
    pub(crate) state: Arc<Mutex<crate::web::ServerState>>,
    pub(crate) filters: Vec<CallbackHandler>,
    pub(crate) routes: Vec<(String, String, CallbackHandler)>,
}

pub(crate) const CLIENT_ARC_CLASS: &CStr = c"BNWeb.Client";
pub(crate) const CLIENT_REPLY_ARC_CLASS: &CStr = c"BNWeb.ClientReply";
pub(crate) const COOKIE_JAR_ARC_CLASS: &CStr = c"BNWeb.CookieJar";
pub(crate) const FIELDS_ARC_CLASS: &CStr = c"BNWeb.Fields";
pub(crate) const FORM_ARC_CLASS: &CStr = c"BNWeb.Form";
pub(crate) const HEADER_VALUES_ARC_CLASS: &CStr = c"BNWeb.HeaderValues";
pub(crate) const HEADERS_ARC_CLASS: &CStr = c"BNWeb.Headers";
pub(crate) const QUERY_ARC_CLASS: &CStr = c"BNWeb.Query";
pub(crate) const QUERY_VALUES_ARC_CLASS: &CStr = c"BNWeb.QueryValues";
pub(crate) const REQUEST_ARC_CLASS: &CStr = c"BNWeb.Request";
pub(crate) const RESPONSE_ARC_CLASS: &CStr = c"BNWeb.Response";
pub(crate) const SCRAPER_ARC_CLASS: &CStr = c"BNWeb.Scraper";
pub(crate) const SERVER_ARC_CLASS: &CStr = c"BNWeb.Server";
pub(crate) const SERVER_OPTIONS_ARC_CLASS: &CStr = c"BNWeb.ServerOptions";
pub(crate) const SESSION_ARC_CLASS: &CStr = c"BNWeb.Session";
pub(crate) const SESSION_STORE_ARC_CLASS: &CStr = c"BNWeb.SessionStore";
pub(crate) const TLS_CONFIG_ARC_CLASS: &CStr = c"BNWeb.TLSConfig";
pub(crate) const CRYPTO_BYTES_ARC_CLASS: &CStr = c"BNCrypto.Bytes";
pub(crate) const DISPATCH_QUEUE_ARC_CLASS: &CStr = c"BNDispatch.Queue";
pub(crate) const LOG_LOGGER_ARC_CLASS: &CStr = c"BNLog.Logger";

pub(crate) fn arc_register<T: 'static>(
    ctx: *const bn_ctx,
    class: &'static CStr,
    value: T,
    destructor: extern "C" fn(*mut c_void),
) -> u64 {
    with_ctx(ctx, |c| {
        let Some(c) = c else {
            return 0;
        };
        register_arc_payload(c, class, Mutex::new(value), destructor).unwrap_or(0)
    })
}

pub(crate) fn with_arc<T: 'static, R>(
    ctx: *const bn_ctx,
    handle: u64,
    class: &'static CStr,
    f: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    with_ctx(ctx, |c| {
        let c = c?;
        let mutex = resolve_arc_ref::<Mutex<T>>(c, handle, class)?;
        let mut guard = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(f(&mut guard))
    })
}

pub(crate) fn arc_release_handle(ctx: *const bn_ctx, handle: u64) {
    with_ctx(ctx, |c| {
        if let Some(c) = c {
            release_arc_handle(c, handle);
        }
    });
}

extern "C" fn destroy_crypto_bytes(payload: *mut c_void) {
    if payload.is_null() || !payload.cast::<Mutex<Vec<u8>>>().is_aligned() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::<Vec<u8>>::new(...)))`.
        let boxed = unsafe { Box::from_raw(payload.cast::<Mutex<Vec<u8>>>()) };
        if let Ok(mut guard) = boxed.into_inner() {
            for byte in &mut guard {
                // SAFETY: volatile zeroization before freeing.
                unsafe { std::ptr::write_volatile(byte, 0) };
            }
            std::sync::atomic::compiler_fence(Ordering::SeqCst);
        }
    }));
}

pub(crate) fn register_crypto_bytes(ctx: *const bn_ctx, bytes: Vec<u8>) -> u64 {
    arc_register(ctx, CRYPTO_BYTES_ARC_CLASS, bytes, destroy_crypto_bytes)
}

pub(crate) fn read_crypto_bytes(ctx: *const bn_ctx, handle: u64) -> Option<Vec<u8>> {
    with_arc::<Vec<u8>, Vec<u8>>(ctx, handle, CRYPTO_BYTES_ARC_CLASS, |buf| buf.clone())
}

// ---- ARC Destructors (panic-safe + alignment-checked via bn_provider_abi) -

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<u64>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_reply_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::ClientReply>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web_state::CookieJar>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_fields_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::Fields>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_form_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::Form>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_headers_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::Headers>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::Query>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::Request>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::Response>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_scraper_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web_state::Scraper>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<ServerEntry>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_options_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::ServerOptions>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web_state::SessionStore>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_tls_config_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<Arc<rustls::ServerConfig>>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_header_values_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::HeaderValues>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_query_values_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<crate::web::QueryValues>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Mutex<Option<crate::web::sessions::RequestSession>>>(payload);
}

// ---- Response C ABI ------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            RESPONSE_ARC_CLASS,
            crate::web::Response::default(),
            bn_web_response_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_set_status(ctx: *const bn_ctx, handle: u64, status: i32) -> i32 {
    guarded(|| {
        let Ok(u16_status) = u16::try_from(status) else {
            return record_failure(
                ctx,
                "Response.SetStatus",
                &WebFailure::InvalidArgument("status code out of range".into()),
            );
        };
        let Some(res) = with_response(ctx, handle, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.set_status(u16_status)
        }) else {
            return record_failure(
                ctx,
                "Response.SetStatus",
                &WebFailure::Closed("response handle closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Response.SetStatus", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_status(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| with_response(ctx, handle, |r| i32::from(r.status)).unwrap_or(200))
        .unwrap_or(200)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_set_header(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    value: *const c_char,
) -> i32 {
    guarded(|| {
        let (Some(name_str), Some(val_str)) = (string_text(ctx, name), string_text(ctx, value))
        else {
            return record_failure(
                ctx,
                "Response.SetHeader",
                &WebFailure::InvalidArgument("invalid string".into()),
            );
        };
        let Some(res) = with_response(ctx, handle, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.set_header(&name_str, &val_str)
        }) else {
            return record_failure(
                ctx,
                "Response.SetHeader",
                &WebFailure::Closed("response handle closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Response.SetHeader", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_header(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(name_str) = string_text(ctx, name) else {
            return record_failure(
                ctx,
                "Response.Header",
                &WebFailure::InvalidArgument("invalid header name".into()),
            );
        };
        let Some(val) = with_response(ctx, handle, |response| {
            response.header(&name_str).map(str::to_owned)
        }) else {
            return record_failure(
                ctx,
                "Response.Header",
                &WebFailure::Closed("response closed".into()),
            );
        };
        if let Some(val) = val {
            write_string(ctx, out, &val)
        } else {
            record_failure(
                ctx,
                "Response.Header",
                &WebFailure::HeaderNotFound("response header is not present".into()),
            )
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_set_cookie(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i32,
) -> i32 {
    guarded(|| {
        set_response_cookie(
            ctx,
            handle,
            "Response.SetCookie",
            name,
            val,
            domain,
            path,
            i64::from(max_age_ms),
            Ok(CookieOptions::default()),
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_set_cookie_with_policy(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i32,
    secure: i32,
    http_only: i32,
    same_site: *const c_char,
) -> i32 {
    guarded(|| {
        set_response_cookie(
            ctx,
            handle,
            "Response.SetCookieWithPolicy",
            name,
            val,
            domain,
            path,
            i64::from(max_age_ms),
            cookie_policy(ctx, secure, http_only, same_site),
        )
    })
}

/// The policy a `WithPolicy` export names; a null `same_site` is `Lax`.
fn cookie_policy(
    ctx: *const bn_ctx,
    secure: i32,
    http_only: i32,
    same_site: *const c_char,
) -> Result<CookieOptions, WebFailure> {
    let same_site_str = string_text(ctx, same_site).unwrap_or_else(|| "Lax".to_string());
    CookieOptions::from_policy(secure != BN_FALSE, http_only != BN_FALSE, &same_site_str)
}

/// `Response.SetCookie` with the default policy or the one its arguments name.
fn set_response_cookie(
    ctx: *const bn_ctx,
    handle: u64,
    operation: &str,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i64,
    policy: Result<CookieOptions, WebFailure>,
) -> i32 {
    let (Some(name_str), Some(val_str)) = (string_text(ctx, name), string_text(ctx, val)) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument("invalid cookie name or value".into()),
        );
    };
    let domain_str = string_text(ctx, domain).unwrap_or_default();
    let path_str = string_text(ctx, path).unwrap_or_default();
    let options = match policy {
        Ok(opt) => opt,
        Err(err) => {
            return record_failure(ctx, operation, &err);
        }
    };
    let max_age = match crate::web_state::cookie_max_age(max_age_ms.into()) {
        Ok(age) => (!age.is_zero()).then_some(age),
        Err(err) => return record_failure(ctx, operation, &err),
    };
    let domain_opt = (!domain_str.is_empty()).then_some(domain_str.as_str());

    let Some(res) = with_response(ctx, handle, |response| {
        if response.is_committed() {
            return Err(WebFailure::ResponseCommittedOrClosed);
        }
        response.set_cookie(&name_str, &val_str, domain_opt, &path_str, max_age, options)
    }) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::Closed("response closed".into()),
        );
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, operation, &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_clear_cookie(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    domain: *const c_char,
    path: *const c_char,
) -> i32 {
    guarded(|| {
        let Some(name_str) = string_text(ctx, name) else {
            return record_failure(
                ctx,
                "Response.ClearCookie",
                &WebFailure::InvalidArgument("invalid cookie name".into()),
            );
        };
        let domain_str = string_text(ctx, domain).unwrap_or_default();
        let path_str = string_text(ctx, path).unwrap_or_default();
        let domain_opt = (!domain_str.is_empty()).then_some(domain_str.as_str());

        let Some(res) = with_response(ctx, handle, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.clear_cookie(&name_str, domain_opt, &path_str)
        }) else {
            return record_failure(
                ctx,
                "Response.ClearCookie",
                &WebFailure::Closed("response closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Response.ClearCookie", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_write(
    ctx: *const bn_ctx,
    handle: u64,
    body: *const c_char,
) -> i32 {
    guarded(|| {
        let body_str = string_text(ctx, body).unwrap_or_default();
        let Some(res) = with_response(ctx, handle, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.write(&body_str)
        }) else {
            return record_failure(
                ctx,
                "Response.Write",
                &WebFailure::Closed("response closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Response.Write", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_commit(ctx: *const bn_ctx, handle: u64) -> i32 {
    guarded(|| {
        let Some(res) = with_response(ctx, handle, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.commit()
        }) else {
            return record_failure(
                ctx,
                "Response.Commit",
                &WebFailure::Closed("response closed".into()),
            );
        };
        match res {
            Ok(()) => BN_WEB_OK,
            Err(err) => record_failure(ctx, "Response.Commit", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_is_committed(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        i32::from(with_response(ctx, handle, |r| r.is_committed()).unwrap_or(false))
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_close(ctx: *const bn_ctx, handle: u64) -> i32 {
    guarded(|| {
        let _ = with_response(ctx, handle, |response| {
            response.close();
        });
        BN_WEB_OK
    })
}

// ---- Request C ABI -------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            REQUEST_ARC_CLASS,
            crate::web::Request::default(),
            bn_web_request_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_method(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    std::panic::catch_unwind(|| {
        with_request(ctx, handle, |r| c_string(ctx, &r.method))
            .unwrap_or_else(|| c_string(ctx, "GET"))
    })
    .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_target(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    std::panic::catch_unwind(|| {
        with_request(ctx, handle, |r| c_string(ctx, &r.target.path))
            .unwrap_or_else(|| c_string(ctx, "/"))
    })
    .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_header(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(name_str) = string_text(ctx, name) else {
            return record_failure(
                ctx,
                "Request.Header",
                &WebFailure::InvalidArgument("invalid header name".into()),
            );
        };
        let Some(res) = with_request(ctx, handle, |request| {
            request
                .header(&name_str)
                .map(|vals| vals.get(0).unwrap_or("").to_owned())
        }) else {
            return record_failure(
                ctx,
                "Request.Header",
                &WebFailure::Closed("request closed".into()),
            );
        };
        match res {
            Ok(val) => write_string(ctx, out, &val),
            Err(err) => record_failure(ctx, "Request.Header", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_param(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(name_str) = string_text(ctx, name) else {
            return record_failure(
                ctx,
                "Request.Param",
                &WebFailure::InvalidArgument("invalid param name".into()),
            );
        };
        let Some(val) = with_request(ctx, handle, |request| {
            request.param(&name_str).map(str::to_owned)
        }) else {
            return record_failure(
                ctx,
                "Request.Param",
                &WebFailure::Closed("request closed".into()),
            );
        };
        if let Some(val) = val {
            write_string(ctx, out, &val)
        } else {
            record_failure(ctx, "Request.Param", &WebFailure::RouteParameterNotFound)
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_cookie(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(name_str) = string_text(ctx, name) else {
            return record_failure(
                ctx,
                "Request.Cookie",
                &WebFailure::InvalidArgument("invalid cookie name".into()),
            );
        };
        let Some(val) = with_request(ctx, handle, |request| {
            request.cookie(&name_str).map(str::to_owned)
        }) else {
            return record_failure(
                ctx,
                "Request.Cookie",
                &WebFailure::Closed("request closed".into()),
            );
        };
        if let Some(val) = val {
            write_string(ctx, out, &val)
        } else {
            record_failure(ctx, "Request.Cookie", &WebFailure::RequestCookieNotFound)
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_body(
    ctx: *const bn_ctx,
    handle: u64,
    max_bytes: i32,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(res) = with_request(ctx, handle, |request| {
            request.body(i128::from(max_bytes)).map(str::to_owned)
        }) else {
            return record_failure(
                ctx,
                "Request.Body",
                &WebFailure::Closed("request closed".into()),
            );
        };
        match res {
            Ok(text) => write_string(ctx, out, &text),
            Err(err) => record_failure(ctx, "Request.Body", &err),
        }
    })
}

include!("web_abi/server.rs");
include!("web_abi/services.rs");

#[path = "web_abi/client_bodies.rs"]
mod client_bodies;
#[path = "web_abi/client_transfer.rs"]
mod client_transfer;
#[path = "web_abi/client_values.rs"]
mod client_values;
#[path = "web_abi/sessions_abi.rs"]
mod sessions_abi;

pub use client_bodies::*;
pub use client_transfer::*;
pub use client_values::*;
pub use sessions_abi::*;

#[cfg(test)]
include!("web_abi/tests.rs");
