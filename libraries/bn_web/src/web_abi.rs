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
//! Handles are thread/task isolated through `bn_core_copy`. Error reports
//! are recorded for `bn_rt_error_take` via `bn_rt_error_set_report`.
//!
//! # Safety contract
//!
//! The exports are called from emitted code, never from Rust. Each takes as
//! a precondition of its C ABI that a string argument is a STRING payload or
//! null (checked by `string_text`, never guessed), and that a non-null
//! out-parameter points at a writable slot of its type, which `bnc` reserves
//! at function entry and initialises before the call. A failed call leaves
//! the slot as the caller set it.

use std::collections::HashMap;
use std::ffi::{c_char, c_void};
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
    fn bn_abi_program_context() -> *const c_void;
    fn bn_rt_log_client_access(
        ctx: *const c_void,
        handle: u64,
        method: *const c_char,
        url: *const c_char,
        status: i64,
        bytes: i64,
        duration_ms: i64,
        headers: *const c_char,
    ) -> i32;
}

// ---- Native String Marshalling -------------------------------------------

// One STRING layout for the whole runtime: `bn_rt::string` owns the header,
// the reader's checks and the allocator; this module does not copy them.

pub(crate) use bn_rt::string::c_string_from_bytes;

/// A STRING payload as owned text. Null, any other pointer and invalid UTF-8
/// are `None`: the reader never guesses a C string.
pub(crate) fn string_text(ptr: *const c_char) -> Option<String> {
    bn_rt::string::string_text(ptr)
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
                // `bni` releases `LibraryHandle` parameters when the callback function returns,
                // so retain one reference for the callback's own parameter scope.
                {
                    let wrapper = table();
                    let mut guard = wrapper.lock_table();
                    let _ = guard.requests.retain(req_handle);
                    let _ = guard.responses.retain(resp_handle);
                }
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

#[derive(Default)]
#[allow(dead_code)]
pub(crate) struct WebTable {
    pub(crate) servers: crate::counted::Counted<ServerEntry>,
    pub(crate) server_options: crate::counted::Counted<crate::web::ServerOptions>,
    pub(crate) tls_configs: crate::counted::Counted<Arc<rustls::ServerConfig>>,
    pub(crate) cookie_jars: crate::counted::Counted<crate::web_state::CookieJar>,
    pub(crate) session_stores: crate::counted::Counted<crate::web_state::SessionStore>,
    pub(crate) scrapers: crate::counted::Counted<crate::web_state::Scraper>,
    pub(crate) acls: crate::counted::Counted<crate::web_state::Acl>,
    pub(crate) egress_policies: crate::counted::Counted<crate::web::EgressPolicy>,
    pub(crate) responses: crate::counted::Counted<crate::web::Response>,
    pub(crate) requests: crate::counted::Counted<crate::web::Request>,
    pub(crate) values: HashMap<u64, Vec<String>>,
    pub(crate) request_sessions: HashMap<u64, crate::web::sessions::RequestSession>,
    /// Logger handle for each client; `0` means the client does not log.
    pub(crate) clients: crate::counted::Counted<u64>,
    pub(crate) client_replies: crate::counted::Counted<crate::web::ClientReply>,
    pub(crate) headers: crate::counted::Counted<crate::web::Headers>,
    pub(crate) queries: crate::counted::Counted<crate::web::Query>,
    pub(crate) fields: crate::counted::Counted<crate::web::Fields>,
    pub(crate) forms: crate::counted::Counted<crate::web::Form>,
    pub(crate) next_id: u64,
}

macro_rules! counted_abi {
    ($table:ident, $retain_fn:ident, $release_fn:ident) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $retain_fn(_ctx: *const bn_ctx, handle: u64) -> i32 {
            if handle == 0 {
                return BN_WEB_OK;
            }
            let wrapper = table();
            let mut guard = wrapper.lock_table();
            if guard.$table.retain(handle) {
                BN_WEB_OK
            } else {
                BN_WEB_FAILED
            }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $release_fn(_ctx: *const bn_ctx, handle: u64) -> i32 {
            if handle == 0 {
                return BN_WEB_OK;
            }
            let wrapper = table();
            let mut guard = wrapper.lock_table();
            match guard.$table.release(handle) {
                crate::counted::Release::Unknown => BN_WEB_FAILED,
                _ => BN_WEB_OK,
            }
        }
    };
}

/// Every counted handle class: its table and the retain and release hooks
/// the descriptor names in its `handle` record. One list gives the C ABI
/// exports `bnc` calls and [`COUNTED_HOOKS`], which `bni` looks up by the
/// same symbols, so both backends count through the same functions.
macro_rules! counted_abis {
    ($(($table:ident, $retain_fn:ident, $release_fn:ident)),+ $(,)?) => {
        $(counted_abi!($table, $retain_fn, $release_fn);)+

        /// The counted-handle hooks by descriptor symbol.
        pub(crate) const COUNTED_HOOKS: &[(&str, extern "C" fn(*const bn_ctx, u64) -> i32)] = &[
            $(
                (stringify!($retain_fn), $retain_fn),
                (stringify!($release_fn), $release_fn),
            )+
        ];
    };
}

counted_abis!(
    (servers, bn_rt_web_server_retain, bn_rt_web_server_release),
    (
        server_options,
        bn_rt_web_server_options_retain,
        bn_rt_web_server_options_release
    ),
    (
        tls_configs,
        bn_rt_web_tls_config_retain,
        bn_rt_web_tls_config_release
    ),
    (
        cookie_jars,
        bn_rt_web_cookie_jar_retain,
        bn_rt_web_cookie_jar_release
    ),
    (
        session_stores,
        bn_rt_web_session_store_retain,
        bn_rt_web_session_store_release
    ),
    (
        scrapers,
        bn_rt_web_scraper_retain,
        bn_rt_web_scraper_release
    ),
    (acls, bn_rt_web_acl_retain, bn_rt_web_acl_release),
    (
        egress_policies,
        bn_rt_web_egress_policy_retain,
        bn_rt_web_egress_policy_release
    ),
    (
        responses,
        bn_rt_web_response_retain,
        bn_rt_web_response_release
    ),
    (
        requests,
        bn_rt_web_request_retain,
        bn_rt_web_request_release
    ),
    (clients, bn_rt_web_client_retain, bn_rt_web_client_release),
    (
        client_replies,
        bn_rt_web_client_reply_retain,
        bn_rt_web_client_reply_release
    ),
    (headers, bn_rt_web_headers_retain, bn_rt_web_headers_release),
    (queries, bn_rt_web_query_retain, bn_rt_web_query_release),
    (fields, bn_rt_web_fields_retain, bn_rt_web_fields_release),
    (forms, bn_rt_web_form_retain, bn_rt_web_form_release),
);

/// Runs the counted-handle hook named `symbol` in a descriptor `handle`
/// record on `handle`: the same function `bnc` calls. `None` = no such hook;
/// `Some(false)` = the table does not hold `handle`.
#[must_use]
pub fn counted_handle_hook(symbol: &str, handle: u64) -> Option<bool> {
    COUNTED_HOOKS
        .iter()
        .find(|(name, _)| *name == symbol)
        .map(|(_, hook)| hook(std::ptr::null(), handle) == BN_WEB_OK)
}

pub(crate) struct WebTableWrapper(pub(crate) Mutex<WebTable>);

impl Default for WebTableWrapper {
    fn default() -> Self {
        Self(Mutex::new(WebTable {
            next_id: 1,
            ..Default::default()
        }))
    }
}

impl WebTableWrapper {
    pub(crate) fn lock_table(&self) -> std::sync::MutexGuard<'_, WebTable> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) fn table() -> Arc<WebTableWrapper> {
    bn_core_copy::table::<WebTableWrapper>()
}

pub(crate) fn alloc_handle() -> u64 {
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    guard.next_id = guard.next_id.wrapping_add(1).max(1);
    guard.next_id
}

// ---- Response C ABI ------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_create(_ctx: *const bn_ctx) -> u64 {
    let handle = alloc_handle();
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    guard
        .responses
        .insert(handle, crate::web::Response::default());
    handle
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
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(response) = guard.responses.get_mut(&handle) else {
        return record_failure(
            ctx,
            "Response.SetStatus",
            &WebFailure::Closed("response handle closed".into()),
        );
    };
    if response.is_committed() {
        return record_failure(
            ctx,
            "Response.SetStatus",
            &WebFailure::ResponseCommittedOrClosed,
        );
    }
    match response.set_status(u16_status) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Response.SetStatus", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_status(_ctx: *const bn_ctx, handle: u64) -> i64 {
    let wrapper = table();
    let guard = wrapper.lock_table();
    guard
        .responses
        .get(&handle)
        .map_or(200, |r| r.status.into())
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
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(response) = guard.responses.get_mut(&handle) else {
        return record_failure(
            ctx,
            "Response.SetHeader",
            &WebFailure::Closed("response handle closed".into()),
        );
    };
    if response.is_committed() {
        return record_failure(
            ctx,
            "Response.SetHeader",
            &WebFailure::ResponseCommittedOrClosed,
        );
    }
    match response.set_header(&name_str, &val_str) {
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
    let wrapper = table();
    let guard = wrapper.lock_table();
    let Some(response) = guard.responses.get(&handle) else {
        return record_failure(
            ctx,
            "Response.Header",
            &WebFailure::Closed("response closed".into()),
        );
    };
    if let Some(val) = response.header(&name_str) {
        write_string(out, val)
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

    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(response) = guard.responses.get_mut(&handle) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::Closed("response closed".into()),
        );
    };
    if response.is_committed() {
        return record_failure(ctx, operation, &WebFailure::ResponseCommittedOrClosed);
    }
    match response.set_cookie(&name_str, &val_str, domain_opt, &path_str, max_age, options) {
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

    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(response) = guard.responses.get_mut(&handle) else {
        return record_failure(
            ctx,
            "Response.ClearCookie",
            &WebFailure::Closed("response closed".into()),
        );
    };
    if response.is_committed() {
        return record_failure(
            ctx,
            "Response.ClearCookie",
            &WebFailure::ResponseCommittedOrClosed,
        );
    }
    match response.clear_cookie(&name_str, domain_opt, &path_str) {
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
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(response) = guard.responses.get_mut(&handle) else {
        return record_failure(
            ctx,
            "Response.Write",
            &WebFailure::Closed("response closed".into()),
        );
    };
    if response.is_committed() {
        return record_failure(
            ctx,
            "Response.Write",
            &WebFailure::ResponseCommittedOrClosed,
        );
    }
    match response.write(&body_str) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Response.Write", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_commit(ctx: *const bn_ctx, handle: u64) -> i32 {
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(response) = guard.responses.get_mut(&handle) else {
        return record_failure(
            ctx,
            "Response.Commit",
            &WebFailure::Closed("response closed".into()),
        );
    };
    if response.is_committed() {
        return record_failure(
            ctx,
            "Response.Commit",
            &WebFailure::ResponseCommittedOrClosed,
        );
    }
    match response.commit() {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "Response.Commit", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_is_committed(_ctx: *const bn_ctx, handle: u64) -> i32 {
    let wrapper = table();
    let guard = wrapper.lock_table();
    // `i32`, not `bool`: the caller reads the full register, and a C `bool`
    // leaves the upper bits undefined on x86-64.
    i32::from(
        guard
            .responses
            .get(&handle)
            .is_some_and(super::web::Response::is_committed),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_response_close(_ctx: *const bn_ctx, handle: u64) -> i32 {
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    if let Some(response) = guard.responses.values.get_mut(&handle) {
        let () = response.close();
    }
    BN_WEB_OK
}

// ---- Request C ABI -------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_create(_ctx: *const bn_ctx) -> u64 {
    let handle = alloc_handle();
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    guard
        .requests
        .insert(handle, crate::web::Request::default());
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_method(_ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    let wrapper = table();
    let guard = wrapper.lock_table();
    guard
        .requests
        .get(&handle)
        .map_or_else(|| c_string("GET"), |r| c_string(&r.method))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_request_target(_ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    let wrapper = table();
    let guard = wrapper.lock_table();
    guard
        .requests
        .get(&handle)
        .map_or_else(|| c_string("/"), |r| c_string(&r.target.path))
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
    let wrapper = table();
    let guard = wrapper.lock_table();
    let Some(request) = guard.requests.get(&handle) else {
        return record_failure(
            ctx,
            "Request.Header",
            &WebFailure::Closed("request closed".into()),
        );
    };
    match request.header(&name_str) {
        Ok(vals) => write_string(out, vals.get(0).unwrap_or("")),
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
    let wrapper = table();
    let guard = wrapper.lock_table();
    let Some(request) = guard.requests.get(&handle) else {
        return record_failure(
            ctx,
            "Request.Param",
            &WebFailure::Closed("request closed".into()),
        );
    };
    if let Some(val) = request.param(&name_str) {
        write_string(out, val)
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
    let wrapper = table();
    let guard = wrapper.lock_table();
    let Some(request) = guard.requests.get(&handle) else {
        return record_failure(
            ctx,
            "Request.Cookie",
            &WebFailure::Closed("request closed".into()),
        );
    };
    if let Some(val) = request.cookie(&name_str) {
        write_string(out, val)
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
    let wrapper = table();
    let guard = wrapper.lock_table();
    let Some(request) = guard.requests.get(&handle) else {
        return record_failure(
            ctx,
            "Request.Body",
            &WebFailure::Closed("request closed".into()),
        );
    };
    match request.body(i128::from(max_bytes)) {
        Ok(text) => write_string(out, text),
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

pub use client_bodies::*;
pub use client_transfer::*;
pub use client_values::*;

#[cfg(test)]
#[path = "web_abi/cookie_policy_tests.rs"]
mod cookie_policy_tests;

#[cfg(test)]
include!("web_abi/tests.rs");
