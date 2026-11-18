// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb` — an external library module served through the provider seam.
//! Its classes are ordinary objects in the core heap; this provider keeps
//! their state in side tables keyed by object handle and drops an entry when
//! the core destroys the object. Requests are served on transport threads by
//! an isolated executor over a clone of the module (`execute_callback`).

#![allow(clippy::too_many_lines, clippy::too_many_arguments)] // Moved verbatim from the core; one arm per BNWeb member.
#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "DEC-55 tier 3"
)]

pub use bn_web::web;
use bn_web::web::drain_server;
use bn_web::{http, tls, web_state};

/// Where the HTTPS client looks for `bn-cacert.pem` and `bn-ca.pem` (bnweb.md,
/// "HTTPS client trust roots"): `bni` names the entry file's directory.
pub use bn_web::tls_roots::{ProgramDirectory, set_program_directory};

mod access_log;
mod client;
mod client_transfer;
mod request_response;
mod server;
mod sessions;
mod state;

use client_transfer::{arg_err, recv_err};

use std::collections::HashMap;

use bn_diag::Diagnostic;
use bn_interp::Module;
use bn_source::Span;
use bn_value::{Value, shared_string};

use bn_host_net::net_values::{address_value, net_endpoint, slots};
use bn_interp::provider::{CoreContext, Provider};
use bn_interp::{
    HostEnv, boolean_pub as boolean, integer_from_count_pub as integer_from_count,
    integer_pub as integer, require_arity_pub as require_arity, run_isolated,
    runtime_error_pub as runtime_error, type_mismatch,
};
use bn_runtime::Handle;
use bn_types::IntegerType;
use bn_web::WebFailure;

pub const NAME: &str = "BNWeb";

/// The `Error` of a failed member `name` (`BNWeb.Client.Request`),
/// with the report the native ABI records for the same failure.
fn failed(name: &str, failure: &WebFailure) -> Value {
    let mut parts = name.rsplit('.');
    let method = parts.next().unwrap_or_default();
    let class = parts.next().unwrap_or_default();
    let op_name = if class.is_empty() || class == "BNWeb" {
        format!("BNWeb.{method}")
    } else {
        format!("BNWeb.{class}.{method}")
    };
    Value::error_report(failure.code(), &op_name, failure.message(), failure.cause())
}

#[derive(Default)]
pub struct WebProvider {
    servers: HashMap<Handle, std::sync::Arc<std::sync::Mutex<crate::web::ServerState>>>,
    loggers: HashMap<Handle, u64>,
    tls_configs: HashMap<Handle, std::sync::Arc<rustls::ServerConfig>>,
    server_options: HashMap<Handle, crate::web::ServerOptions>,
    egress_policies: HashMap<Handle, crate::web::EgressPolicy>,
    cookie_jars: HashMap<Handle, crate::web_state::CookieJar>,
    session_stores: HashMap<Handle, crate::web_state::SessionStore>,
    acls: HashMap<Handle, crate::web_state::Acl>,
    scrapers: HashMap<Handle, crate::web_state::Scraper>,
    handlers: HashMap<Handle, HashMap<String, String>>,
    filters: HashMap<Handle, Vec<String>>,
    responses: HashMap<Handle, crate::web::Response>,
    requests: HashMap<Handle, crate::web::Request>,
    values: HashMap<Handle, Vec<String>>,
    /// `BNWeb.Session` objects: the request session each one reaches.
    request_sessions: HashMap<Handle, crate::web::sessions::RequestSession>,
    /// Logger id kept by each `BNWeb.Client`. Absent means the client does not log.
    clients: HashMap<Handle, u64>,
    client_replies: HashMap<Handle, crate::web::ClientReply>,
    headers: HashMap<Handle, crate::web::Headers>,
    queries: HashMap<Handle, crate::web::Query>,
    fields: HashMap<Handle, crate::web::Fields>,
    forms: HashMap<Handle, crate::web::Form>,
}

impl std::fmt::Debug for WebProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebProvider")
            .field("servers_count", &self.servers.len())
            .field("responses_count", &self.responses.len())
            .field("requests_count", &self.requests.len())
            .finish_non_exhaustive()
    }
}

impl WebProvider {}

impl Provider for WebProvider {
    fn call(
        &mut self,
        core: &mut dyn CoreContext,
        member: &str,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        self.call_slice(core, None, member, &arguments, span)
    }

    fn call_slice(
        &mut self,
        core: &mut dyn CoreContext,
        _member_id: Option<u16>,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        // Idempotent; the core does not know TLS exists.
        crate::tls::install_ring_provider().map_err(|message| {
            runtime_error(bn_diag::DiagId::TLS_PROVIDER_UNAVAILABLE, message, span)
        })?;
        let name = format!("BNWeb.{member}");
        self.web_call(core, &name, arguments, span)
    }

    /// A `BNWeb` library handle is counted in the table of `bn_web`, through
    /// the hook its descriptor names: the function `bnc` calls.
    fn handle_hook(
        &mut self,
        _hook: bn_interp::provider::HandleHook,
        symbol: &str,
        id: u64,
    ) -> Option<bool> {
        bn_web::counted_handle_hook(symbol, id)
    }

    fn object_destroyed(&mut self, handle: Handle) {
        self.servers.remove(&handle);
        self.loggers.remove(&handle);
        self.tls_configs.remove(&handle);
        self.server_options.remove(&handle);
        self.egress_policies.remove(&handle);
        self.cookie_jars.remove(&handle);
        self.session_stores.remove(&handle);
        self.acls.remove(&handle);
        self.scrapers.remove(&handle);
        self.handlers.remove(&handle);
        self.filters.remove(&handle);
        self.responses.remove(&handle);
        self.requests.remove(&handle);
        self.clients.remove(&handle);
        self.client_replies.remove(&handle);
        self.headers.remove(&handle);
        self.queries.remove(&handle);
        self.fields.remove(&handle);
        self.forms.remove(&handle);
        self.values.remove(&handle);
        self.request_sessions.remove(&handle);
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

/// A provider-backed class's constructor / field initialiser.
fn is_lifecycle_stub(name: &str) -> bool {
    let name = name.strip_prefix("BNWeb.").unwrap_or(name);
    let member = name.rsplit('.').next().unwrap_or(name);
    member == "CONSTRUCTOR" || member == "INIT" || member.ends_with("$init")
}

/// Runs one `BNWeb` handler or filter for a request.
///
/// A network request must not borrow the executor that registered the
/// server: that executor may be running user code, and its heap is not
/// thread-safe. The callback receives copies of the request/response state
/// and returns the response projection to the transport layer.
///
/// # Errors
///
/// Returns the failure message the transport layer reports.
pub fn execute_callback(
    module: &Module,
    host: &HostEnv,
    function_name: &str,
    request: crate::web::Request,
    response: crate::web::Response,
) -> Result<crate::web::Response, String> {
    crate::tls::install_ring_provider().map_err(std::borrow::ToOwned::to_owned)?;
    // Only a host without the provider (`--no-filesystem`, a notebook
    // kernel) fails before Start; a policy that denies every path still
    // binds the capability and each operation returns an Error.
    if !host.provides_filesystem()
        && let Some(span) = module.filesystem_import
    {
        return Err(runtime_error(
            bn_diag::DiagId::HOST_CAPABILITY_UNAVAILABLE,
            "HOST.FileSystem is not provided by this host",
            span,
        )
        .message
        .to_string());
    }
    run_isolated(module, host, |core| {
        let span = bn_interp::default_span();
        let request_value = core
            .allocate_object("BNWeb.Request", span)
            .map_err(|error| error.message.to_string())?;
        let response_value = core
            .allocate_object("BNWeb.Response", span)
            .map_err(|error| error.message.to_string())?;
        let request_handle = match &request_value {
            Value::Object { handle, .. } => *handle,
            _ => return Err("BNWeb callback object allocation failed".into()),
        };
        let response_handle = match &response_value {
            Value::Object { handle, .. } => *handle,
            _ => return Err("BNWeb callback object allocation failed".into()),
        };
        with_web_provider(core, |web| {
            web.requests.insert(request_handle, request);
            web.responses.insert(response_handle, response);
        })?;
        let result = core
            .call_function(function_name, vec![request_value, response_value], span)
            .map_err(|error| error.message.to_string())?;
        if let Value::Error { message, .. } = result {
            return Err(message.to_string());
        }
        with_web_provider(core, |web| web.responses.remove(&response_handle))?
            .ok_or_else(|| "BNWeb callback did not retain its response".into())
    })
}

/// Edits this library's state in `core`'s registry (take, edit, put back).
fn with_web_provider<R>(
    core: &mut dyn CoreContext,
    edit: impl FnOnce(&mut WebProvider) -> R,
) -> Result<R, String> {
    let mut provider = core
        .library_take(NAME)
        .ok_or_else(|| "BNWeb provider unavailable".to_string())?;
    let result = provider
        .as_any_mut()
        .and_then(|any| any.downcast_mut::<WebProvider>())
        .map(edit);
    core.library_insert(NAME, provider);
    result.ok_or_else(|| "BNWeb provider unavailable".to_string())
}

use access_log::{InterpLogSink, logger_id};

fn bn_server_handler(
    module: Module,
    host: HostEnv,
    handlers: HashMap<String, String>,
    filters: Vec<String>,
    state: std::sync::Arc<std::sync::Mutex<crate::web::ServerState>>,
) -> crate::http::Handler {
    std::sync::Arc::new(move |request, response| {
        let pattern = state
            .lock()
            .ok()
            .and_then(|server| server.matched_route_pattern(&request.method, &request.target.path))
            .ok_or(WebFailure::RequestDispatchFailed)?;
        let key = format!("{}\n{pattern}", request.method);
        let handler = handlers
            .get(&key)
            .ok_or(WebFailure::RequestDispatchFailed)?;
        let mut current = crate::web::Response::new();
        current.secure = request.secure;
        for filter in &filters {
            current = execute_callback(&module, &host, filter, request.clone(), current)
                .map_err(|_| WebFailure::RequestDispatchFailed)?;
        }
        current = execute_callback(&module, &host, handler, request.clone(), current)
            .map_err(|_| WebFailure::RequestDispatchFailed)?;
        *response = current;
        Ok(())
    })
}

impl WebProvider {
    /// Runs a BN function in the calling executor while this library stays
    /// reachable: the handler will call `Request.*`/`Response.*` on the same
    /// tables, so the state is parked in the core's registry for the duration
    /// (this provider was taken out of it to be called).
    fn call_reentrant(
        &mut self,
        core: &mut dyn CoreContext,
        function: &str,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        core.library_insert(NAME, Box::new(std::mem::take(self)));
        let result = core.call_function(function, arguments, span);
        let mut parked = core.library_take(NAME).ok_or_else(|| {
            runtime_error(
                bn_diag::DiagId::LIBRARY_PROVIDER_UNAVAILABLE,
                "BNWeb state was lost during a handler",
                span,
            )
        })?;
        if let Some(web) = parked
            .as_any_mut()
            .and_then(|any| any.downcast_mut::<WebProvider>())
        {
            *self = std::mem::take(web);
        }
        result
    }

    fn web_call(
        &mut self,
        core: &mut dyn CoreContext,
        name: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        let method = name.rsplit('.').next().unwrap_or_default();
        if name.contains(".SessionStore.")
            || name.contains(".Scraper.")
            || name.contains(".ACL.")
            || name.contains(".CookieJar.")
            || name.contains(".TLSConfig.")
            || name.contains(".ServerOptions.")
            || name.contains(".EgressPolicy.")
            || name.contains(".HeaderValues.")
            || name.contains(".QueryValues.")
        {
            return self.web_state_call(core, name, arguments, span);
        }
        if name.contains(".Session.") {
            return self.web_session_call(name, arguments, span);
        }
        if name.contains(".Request.") {
            return self.web_request_call(core, name, arguments, span);
        }
        if name.contains(".Response.") {
            return self.web_response_call(core, name, arguments, span);
        }
        if name.contains(".ClientReply.") {
            return self.web_client_reply_call(core, name, arguments, span);
        }
        if name.contains(".Headers.") {
            return self.web_headers_call(core, name, arguments, span);
        }
        if name.contains(".Query.") {
            return self.web_query_call(core, name, arguments, span);
        }
        if name.contains(".Fields.") {
            return self.web_fields_call(core, name, arguments, span);
        }
        if name.contains(".Form.") {
            return self.web_form_call(core, name, arguments, span);
        }
        if name.contains(".Client.") {
            return self.web_client_call(core, name, method, arguments, span);
        }
        if name.contains(".Server.") {
            return self.web_server_call(core, name, method, arguments, span);
        }
        if is_lifecycle_stub(name) {
            Ok(Value::Null)
        } else {
            Ok(failed(name, &WebFailure::ProviderUnavailable("BNWeb")))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn module_constants_match_the_runtime_codes() {
        use bn_web::codes as web;
        let module = include_str!("../../../modules/bn/BNWeb.bn");
        let codes = [
            ("INVALID_ARGUMENT", web::INVALID_ARGUMENT),
            ("NOT_FOUND", web::NOT_FOUND),
            ("OUT_OF_RANGE", web::OUT_OF_RANGE),
            ("LIMIT", web::LIMIT),
            ("CLOSED", web::CLOSED),
            ("TIMEOUT", web::TIMEOUT),
            ("EGRESS_DENIED", web::EGRESS_DENIED),
            ("HTTP_FAILED", web::HTTP_FAILED),
            ("UNAVAILABLE", web::UNAVAILABLE),
            ("HTTP_STATUS", web::HTTP_STATUS),
            ("ALREADY_EXISTS", web::ALREADY_EXISTS),
            ("UNSUPPORTED_ENCODING", web::UNSUPPORTED_ENCODING),
        ];
        for (name, value) in codes {
            let line = format!("EXPORT CONST {name} AS INTEGER = {value}");
            assert!(module.contains(&line), "BNWeb.bn lacks `{line}`");
        }
    }
}
