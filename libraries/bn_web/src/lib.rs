// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb` isolated ABI-0 provider (`binding 2`): HTTP/1.1 and HTTP/2
//! transport (`hyper`), TLS (`rustls`), routing, sessions, and cookies over
//! the `HOST.Net` core (`bn_core_net`) and `bn_provider_abi`.

#![allow(
    clippy::missing_errors_doc,
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "DEC-55 tier 3"
)]

mod bounded_load;
pub mod catalog;
pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/module_constants.rs"));
}
mod host_facts;
pub mod http;
#[cfg(test)]
mod test_support;
pub mod tls;
pub mod tls_roots;
pub mod web;
#[allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI out-parameters are checked non-null before dereference"
)]
pub(crate) mod web_abi;
pub mod web_error;
pub mod web_limits;
pub mod web_state;
pub use web::*;
pub use web_abi::*;
pub use web_error::{SizeLimit, WebFailure};
pub use web_limits::{WebLimits, web_limits};

/// The library name in `IMPORT BNWeb`.
pub const LIBRARY_NAME: &str = "BNWeb";
/// Path of the binding descriptor relative to `modules/bn`.
pub const BINDING_PATH: &str = "BNWeb.binding";
/// Embedded binding descriptor text.
pub const BINDING_TEXT: &str = include_str!("../../../modules/bn/BNWeb.binding");

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));

#[allow(dead_code, reason = "compile-time ABI signature assertions")]
mod signature_checks {
    include!(concat!(env!("OUT_DIR"), "/signature_checks.rs"));
}
