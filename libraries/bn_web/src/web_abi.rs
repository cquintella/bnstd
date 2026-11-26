// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(unsafe_code)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::must_use_candidate)]
#![allow(clippy::too_many_arguments)]

//! C ABI for `BNWeb` compiled code (`bnc`).
//!
//! Provides `bn_web_*` symbols linked when native executables use `BNWeb`.
//! Handles are ARC objects registered in the program or interpreter core.
//! Error reports are recorded for `bn_rt_error_take` via `bn_rt_error_set_report`.
//!
//! # Safety contract
//!
//! The exports are called from emitted code, never from Rust. Each takes as
//! a precondition of its C ABI that a string argument is a STRING payload or
//! null (checked by `string_text`, never guessed), and that a non-null
//! out-parameter points at a writable slot of its type, which `bnc` reserves
//! at function entry and initialises before the call. A failed call leaves
//! the slot as the caller set it.

use std::ffi::{CStr, c_char, c_void};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use crate::web_error::WebFailure;
use crate::web_state::CookieOptions;
use bn_abi::bn_ctx;

// SAFETY: the foreign signature matches the C or system function this module calls.
unsafe extern "C" {
    fn bn_rt_error_set_report(
        code: i32,
        operation: *const c_char,
        message: *const c_char,
        cause: *const c_char,
    );
    fn bn_abi_program_context() -> *const bn_ctx;
    fn bn_rt_str_from_bytes(bytes: *const u8, len: usize) -> *mut c_char;
    fn bn_rt_str_utf8_bytes(ptr: *const c_char, out_len: *mut usize) -> *const u8;
    fn bn_rt_static_file_read_under_policy(
        path_ptr: *const u8,
        path_len: usize,
        max_bytes: usize,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
        out_mtime: *mut u64,
        err_ptr: *mut u8,
        err_cap: usize,
        err_len: *mut usize,
    ) -> i32;
    fn bn_rt_static_file_free(ptr: *mut u8, len: usize);
}

// ---- Native String Marshalling -------------------------------------------

// One STRING layout for the whole runtime: calls cross into `bn_rt_*` via
// the C ABI so a `staticlib` archive never carries a second `bn_rt` copy.

pub(crate) fn c_string_from_bytes(bytes: &[u8]) -> *mut c_char {
    let ptr = if bytes.is_empty() {
        std::ptr::null()
    } else {
        bytes.as_ptr()
    };
    // SAFETY: `ptr` is null for empty slices or points to `bytes.len()` valid bytes.
    unsafe { bn_rt_str_from_bytes(ptr, bytes.len()) }
}

/// A STRING payload as owned text. Null, any other pointer and invalid UTF-8
/// are `None`: the reader never guesses a C string.
pub(crate) fn string_text(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0_usize;
    // SAFETY: `ptr` is checked non-null and `out_len` points to stack storage.
    let bytes_ptr = unsafe { bn_rt_str_utf8_bytes(ptr, &raw mut len) };
    if bytes_ptr.is_null() {
        return None;
    }
    let slice = if len == 0 {
        &[][..]
    } else {
        // SAFETY: `bn_rt_str_utf8_bytes` guarantees `bytes_ptr` holds `len` valid UTF-8 bytes.
        unsafe { std::slice::from_raw_parts(bytes_ptr, len) }
    };
    std::str::from_utf8(slice).ok().map(str::to_owned)
}

/// Reads a regular file under the process filesystem policy through the C ABI
/// of the single linked `bn_rt` archive.
pub(crate) fn read_static_under_policy(
    path: &std::path::Path,
    max_bytes: usize,
) -> Result<crate::web::static_files::StaticFileContent, crate::web::static_files::StaticFileError>
{
    use crate::web::static_files::{StaticFileContent, StaticFileError};
    let Some(path_str) = path.to_str() else {
        return Err(StaticFileError::NotFound);
    };
    let path_bytes = path_str.as_bytes();
    let mut out_ptr: *mut u8 = std::ptr::null_mut();
    let mut out_len: usize = 0;
    let mut out_mtime: u64 = 0;
    let mut err_buf = [0_u8; 512];
    let mut err_len: usize = 0;
    // SAFETY: every pointer passes a live buffer or stack slot for this call.
    let status = unsafe {
        bn_rt_static_file_read_under_policy(
            path_bytes.as_ptr(),
            path_bytes.len(),
            max_bytes,
            &raw mut out_ptr,
            &raw mut out_len,
            &raw mut out_mtime,
            err_buf.as_mut_ptr(),
            err_buf.len(),
            &raw mut err_len,
        )
    };
    match status {
        0 => {
            let bytes = if out_ptr.is_null() || out_len == 0 {
                Vec::new()
            } else {
                // SAFETY: `bn_rt_static_file_read_under_policy` allocated `(out_ptr, out_len)`.
                let slice = unsafe { std::slice::from_raw_parts(out_ptr, out_len) };
                let owned = slice.to_vec();
                // SAFETY: matches the buffer returned above; freed exactly once.
                unsafe { bn_rt_static_file_free(out_ptr, out_len) };
                owned
            };
            Ok(StaticFileContent {
                bytes,
                mtime_secs: out_mtime,
            })
        }
        1 => Err(StaticFileError::NotFound),
        2 => Err(StaticFileError::Forbidden),
        3 => Err(StaticFileError::TooLarge),
        _ => {
            let msg = String::from_utf8_lossy(&err_buf[..err_len.min(err_buf.len())]).into_owned();
            Err(StaticFileError::Io(msg))
        }
    }
}

pub(crate) fn c_string(text: &str) -> *mut c_char {
    c_string_from_bytes(text.as_bytes())
}

/// Writes the value of a `STRING OR Error` export through its out-parameter
/// and returns the success status. A failure returns its status and leaves
/// the slot as the caller set it; a null slot allocates nothing.
pub(crate) fn write_string(out: *mut *mut c_char, text: &str) -> i32 {
    if !out.is_null() {
        // SAFETY: checked non-null; the C ABI precondition of every export is that a non-null out-parameter points at a writable slot of its type.
        unsafe { *out = c_string(text) };
    }
    BN_WEB_OK
}

// ---- Error Recording -----------------------------------------------------

pub(crate) const BN_WEB_OK: i32 = 0;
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
    if !ctx.is_null() {
        let _ = bn_abi::report_failure(
            ctx,
            failure.code(),
            &op_plain,
            &failure.message(),
            &failure.cause(),
        );
    }
    let op_name = format!("{op_plain}\0");
    let msg = format!("{}\0", failure.message());
    let cause = format!("{}\0", failure.cause());
    // SAFETY: the three strings were just built with a trailing NUL and live for this call.
    unsafe {
        bn_rt_error_set_report(
            failure.code(),
            op_name.as_ptr().cast(),
            msg.as_ptr().cast(),
            cause.as_ptr().cast(),
        );
    }
    BN_WEB_FAILED
}

// ---- State Table ---------------------------------------------------------

pub(crate) struct InterpretedCallback(pub(crate) bn_abi::callback::BnCallback);

// SAFETY: `BnCallback` is constructed by the interpreter for a thread-safe `HostEnv` + `Module`
// and invoked through `interp_web_trampoline` which synchronizes via `Mutex`/`Arc`.
unsafe impl Send for InterpretedCallback {}
// SAFETY: same as `Send`.
unsafe impl Sync for InterpretedCallback {}

impl Drop for InterpretedCallback {
    fn drop(&mut self) {
        if let Some(drop_fn) = self.0.drop_context {
            drop_fn(self.0.context);
        }
    }
}

#[derive(Clone)]
pub(crate) enum CallbackHandler {
    Native(extern "C" fn(u64, u64)),
    Interpreted(Arc<InterpretedCallback>),
}

impl CallbackHandler {
    pub(crate) fn call(&self, req_handle: u64, resp_handle: u64) -> bool {
        match self {
            Self::Native(func) => {
                func(req_handle, resp_handle);
                true
            }
            Self::Interpreted(cb) => {
                let Some(task) = cb.0.task else {
                    return false;
                };
                let args = [
                    bn_abi::callback::BnCallbackValue {
                        kind: bn_abi::callback::BnCallbackValueKind::Handle,
                        flags: 0,
                        payload: bn_abi::callback::BnCallbackPayload { handle: req_handle },
                    },
                    bn_abi::callback::BnCallbackValue {
                        kind: bn_abi::callback::BnCallbackValueKind::Handle,
                        flags: 0,
                        payload: bn_abi::callback::BnCallbackPayload {
                            handle: resp_handle,
                        },
                    },
                ];
                let mut out = bn_abi::callback::BnCallbackValue::null();
                let mut err = bn_abi::callback::BnCallbackError::empty();
                let status = task(cb.0.context, args.as_ptr(), 2, &raw mut out, &raw mut err);
                status == 0
            }
        }
    }
}

pub(crate) struct ServerEntry {
    pub(crate) state: Arc<Mutex<crate::web::ServerState>>,
    pub(crate) filters: Vec<CallbackHandler>,
    pub(crate) routes: Vec<(String, String, CallbackHandler)>,
}

pub(crate) const ACL_ARC_CLASS: &CStr = c"BNWeb.ACL";
pub(crate) const CLIENT_ARC_CLASS: &CStr = c"BNWeb.Client";
pub(crate) const CLIENT_REPLY_ARC_CLASS: &CStr = c"BNWeb.ClientReply";
pub(crate) const COOKIE_JAR_ARC_CLASS: &CStr = c"BNWeb.CookieJar";
pub(crate) const EGRESS_POLICY_ARC_CLASS: &CStr = c"BNWeb.EgressPolicy";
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

pub(crate) fn effective_ctx(ctx: *const bn_ctx) -> *const bn_ctx {
    if ctx.is_null() {
        // SAFETY: fallback to the thread program context when tests pass null.
        unsafe { bn_abi_program_context() }
    } else {
        ctx
    }
}

pub(crate) fn arc_register<T: 'static>(
    ctx: *const bn_ctx,
    class: &CStr,
    value: T,
    destructor: extern "C" fn(*mut c_void),
) -> u64 {
    let ctx = effective_ctx(ctx);
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: `ctx` is non-null and valid for the active call.
    let host = unsafe { (*ctx).host };
    // SAFETY: `ctx` is valid.
    let host_context = unsafe { (*ctx).host_context };
    if host.is_null() {
        return 0;
    }
    // SAFETY: `host` is a live `bn_host_v1`.
    let arc_register_fn = unsafe { (*host).arc_register };
    let payload = Box::into_raw(Box::new(Mutex::new(value))).cast::<c_void>();
    arc_register_fn(host_context, class.as_ptr(), payload, Some(destructor))
}

pub(crate) fn arc_resolve_ptr(ctx: *const bn_ctx, handle: u64, class: &CStr) -> *mut c_void {
    let ctx = effective_ctx(ctx);
    if ctx.is_null() || handle == 0 {
        return std::ptr::null_mut();
    }
    // SAFETY: `ctx` is non-null and valid for the active call.
    let host = unsafe { (*ctx).host };
    // SAFETY: `ctx` is valid.
    let host_context = unsafe { (*ctx).host_context };
    if host.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: `host` is a live `bn_host_v1`.
    let arc_resolve_fn = unsafe { (*host).arc_resolve };
    arc_resolve_fn(host_context, handle, class.as_ptr())
}

pub(crate) fn with_arc<T, R>(
    ctx: *const bn_ctx,
    handle: u64,
    class: &CStr,
    f: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    let ptr = arc_resolve_ptr(ctx, handle, class);
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `ptr` was registered with `Mutex<T>` under `class` and is live during this call.
    let mutex = unsafe { &*ptr.cast::<Mutex<T>>() };
    let mut guard = mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Some(f(&mut guard))
}

pub(crate) fn arc_release_handle(ctx: *const bn_ctx, handle: u64) {
    let ctx = effective_ctx(ctx);
    if ctx.is_null() || handle == 0 {
        return;
    }
    // SAFETY: `ctx` is valid.
    let host = unsafe { (*ctx).host };
    // SAFETY: `ctx` is valid.
    let host_context = unsafe { (*ctx).host_context };
    if host.is_null() {
        return;
    }
    // SAFETY: `host` is a live `bn_host_v1`.
    let arc_release_fn = unsafe { (*host).arc_release };
    arc_release_fn(host_context, handle);
}

extern "C" fn destroy_crypto_bytes(payload: *mut c_void) {
    if payload.is_null() {
        return;
    }
    // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::<Vec<u8>>::new(...)))`.
    let boxed = unsafe { Box::from_raw(payload.cast::<Mutex<Vec<u8>>>()) };
    if let Ok(mut guard) = boxed.into_inner() {
        for byte in &mut guard {
            // SAFETY: volatile zeroization before freeing.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

pub(crate) fn register_crypto_bytes(ctx: *const bn_ctx, bytes: Vec<u8>) -> u64 {
    arc_register(ctx, CRYPTO_BYTES_ARC_CLASS, bytes, destroy_crypto_bytes)
}

pub(crate) fn read_crypto_bytes(ctx: *const bn_ctx, handle: u64) -> Option<Vec<u8>> {
    with_arc::<Vec<u8>, Vec<u8>>(ctx, handle, CRYPTO_BYTES_ARC_CLASS, |buf| buf.clone())
}

fn drop_arc_payload<T>(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::<T>::new(...)))`.
        drop(unsafe { Box::from_raw(payload.cast::<Mutex<T>>()) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_acl_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web_state::Acl>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_client_destroy(payload: *mut c_void) {
    drop_arc_payload::<u64>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_client_reply_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::ClientReply>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_cookie_jar_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web_state::CookieJar>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_egress_policy_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::EgressPolicy>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_fields_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::Fields>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_form_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::Form>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_headers_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::Headers>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_query_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::Query>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_request_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::Request>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_response_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::Response>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_scraper_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web_state::Scraper>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_server_destroy(payload: *mut c_void) {
    drop_arc_payload::<ServerEntry>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_server_options_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::ServerOptions>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_session_store_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web_state::SessionStore>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_tls_config_destroy(payload: *mut c_void) {
    drop_arc_payload::<Arc<rustls::ServerConfig>>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_header_values_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::HeaderValues>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_query_values_destroy(payload: *mut c_void) {
    drop_arc_payload::<crate::web::QueryValues>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_web_session_destroy(payload: *mut c_void) {
    drop_arc_payload::<Option<crate::web::sessions::RequestSession>>(payload);
}

// ---- Response C ABI ------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_create(ctx: *const bn_ctx) -> u64 {
    arc_register(
        ctx,
        RESPONSE_ARC_CLASS,
        crate::web::Response::default(),
        bn_rt_web_response_destroy,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_set_status(ctx: *const bn_ctx, handle: u64, status: i64) -> i32 {
    let Ok(u16_status) = u16::try_from(status) else {
        return record_failure(
            ctx,
            "Response.SetStatus",
            &WebFailure::InvalidArgument("status code out of range".into()),
        );
    };
    let Some(res) =
        with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.set_status(u16_status)
        })
    else {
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
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_status(ctx: *const bn_ctx, handle: u64) -> i64 {
    with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |r| r.status.into())
        .unwrap_or(200)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_set_header(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    value: *const c_char,
) -> i32 {
    let (Some(name_str), Some(val_str)) = (string_text(name), string_text(value)) else {
        return record_failure(
            ctx,
            "Response.SetHeader",
            &WebFailure::InvalidArgument("invalid string".into()),
        );
    };
    let Some(res) =
        with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.set_header(&name_str, &val_str)
        })
    else {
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
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_header(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(name_str) = string_text(name) else {
        return record_failure(
            ctx,
            "Response.Header",
            &WebFailure::InvalidArgument("invalid header name".into()),
        );
    };
    let Some(val) =
        with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |response| {
            response.header(&name_str).map(str::to_owned)
        })
    else {
        return record_failure(
            ctx,
            "Response.Header",
            &WebFailure::Closed("response closed".into()),
        );
    };
    if let Some(val) = val {
        write_string(out, &val)
    } else {
        record_failure(
            ctx,
            "Response.Header",
            &WebFailure::HeaderNotFound("response header is not present".into()),
        )
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_set_cookie(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i64,
) -> i32 {
    set_response_cookie(
        ctx,
        handle,
        "Response.SetCookie",
        name,
        val,
        domain,
        path,
        max_age_ms,
        Ok(CookieOptions::default()),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_set_cookie_with_policy(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i64,
    secure: i32,
    http_only: i32,
    same_site: *const c_char,
) -> i32 {
    set_response_cookie(
        ctx,
        handle,
        "Response.SetCookieWithPolicy",
        name,
        val,
        domain,
        path,
        max_age_ms,
        cookie_policy(secure, http_only, same_site),
    )
}

/// The policy a `WithPolicy` export names; a null `same_site` is `Lax`.
fn cookie_policy(
    secure: i32,
    http_only: i32,
    same_site: *const c_char,
) -> Result<CookieOptions, WebFailure> {
    let same_site_str = string_text(same_site).unwrap_or_else(|| "Lax".to_string());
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
    let (Some(name_str), Some(val_str)) = (string_text(name), string_text(val)) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument("invalid cookie name or value".into()),
        );
    };
    let domain_str = string_text(domain).unwrap_or_default();
    let path_str = string_text(path).unwrap_or_default();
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

    let Some(res) =
        with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.set_cookie(&name_str, &val_str, domain_opt, &path_str, max_age, options)
        })
    else {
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
    let Some(name_str) = string_text(name) else {
        return record_failure(
            ctx,
            "Response.ClearCookie",
            &WebFailure::InvalidArgument("invalid cookie name".into()),
        );
    };
    let domain_str = string_text(domain).unwrap_or_default();
    let path_str = string_text(path).unwrap_or_default();
    let domain_opt = (!domain_str.is_empty()).then_some(domain_str.as_str());

    let Some(res) =
        with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.clear_cookie(&name_str, domain_opt, &path_str)
        })
    else {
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
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_write(
    ctx: *const bn_ctx,
    handle: u64,
    body: *const c_char,
) -> i32 {
    let body_str = string_text(body).unwrap_or_default();
    let Some(res) =
        with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.write(&body_str)
        })
    else {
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
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_commit(ctx: *const bn_ctx, handle: u64) -> i32 {
    let Some(res) =
        with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |response| {
            if response.is_committed() {
                return Err(WebFailure::ResponseCommittedOrClosed);
            }
            response.commit()
        })
    else {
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
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_is_committed(ctx: *const bn_ctx, handle: u64) -> i32 {
    // `i32`, not `bool`: the caller reads the full register, and a C `bool`
    // leaves the upper bits undefined on x86-64.
    i32::from(
        with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |r| r.is_committed())
            .unwrap_or(false),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_close(ctx: *const bn_ctx, handle: u64) -> i32 {
    let _ = with_arc::<crate::web::Response, _>(ctx, handle, RESPONSE_ARC_CLASS, |response| {
        response.close();
    });
    BN_WEB_OK
}

// ---- Request C ABI -------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_create(ctx: *const bn_ctx) -> u64 {
    arc_register(
        ctx,
        REQUEST_ARC_CLASS,
        crate::web::Request::default(),
        bn_rt_web_request_destroy,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_method(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |r| c_string(&r.method))
        .unwrap_or_else(|| c_string("GET"))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_target(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |r| c_string(&r.target.path))
        .unwrap_or_else(|| c_string("/"))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_header(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(name_str) = string_text(name) else {
        return record_failure(
            ctx,
            "Request.Header",
            &WebFailure::InvalidArgument("invalid header name".into()),
        );
    };
    let Some(res) = with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |request| {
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
        Ok(val) => write_string(out, &val),
        Err(err) => record_failure(ctx, "Request.Header", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_param(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(name_str) = string_text(name) else {
        return record_failure(
            ctx,
            "Request.Param",
            &WebFailure::InvalidArgument("invalid param name".into()),
        );
    };
    let Some(val) = with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |request| {
        request.param(&name_str).map(str::to_owned)
    }) else {
        return record_failure(
            ctx,
            "Request.Param",
            &WebFailure::Closed("request closed".into()),
        );
    };
    if let Some(val) = val {
        write_string(out, &val)
    } else {
        record_failure(ctx, "Request.Param", &WebFailure::RouteParameterNotFound)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_cookie(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(name_str) = string_text(name) else {
        return record_failure(
            ctx,
            "Request.Cookie",
            &WebFailure::InvalidArgument("invalid cookie name".into()),
        );
    };
    let Some(val) = with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |request| {
        request.cookie(&name_str).map(str::to_owned)
    }) else {
        return record_failure(
            ctx,
            "Request.Cookie",
            &WebFailure::Closed("request closed".into()),
        );
    };
    if let Some(val) = val {
        write_string(out, &val)
    } else {
        record_failure(ctx, "Request.Cookie", &WebFailure::RequestCookieNotFound)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_body(
    ctx: *const bn_ctx,
    handle: u64,
    max_bytes: i64,
    out: *mut *mut c_char,
) -> i32 {
    let Some(res) = with_arc::<crate::web::Request, _>(ctx, handle, REQUEST_ARC_CLASS, |request| {
        request.body(i128::from(max_bytes)).map(str::to_owned)
    }) else {
        return record_failure(
            ctx,
            "Request.Body",
            &WebFailure::Closed("request closed".into()),
        );
    };
    match res {
        Ok(text) => write_string(out, &text),
        Err(err) => record_failure(ctx, "Request.Body", &err),
    }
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
#[path = "web_abi/cookie_policy_tests.rs"]
mod cookie_policy_tests;

#[cfg(test)]
include!("web_abi/tests.rs");
