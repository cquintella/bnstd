// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The logic of `BNWeb`, without the library ABI: HTTP/1.1 and HTTP/2
//! transport (`hyper`), TLS (`rustls`), routing, sessions and cookies over the
//! network core (`bn_core_net`). The `bn_web` provider publishes it.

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
pub mod budget;
pub mod catalog;
pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/module_constants.rs"));
}
pub mod client_options;
pub mod http;
#[cfg(test)]
mod test_support;
pub mod tls;
pub mod tls_roots;
pub mod web;
pub mod web_error;
pub mod web_limits;
pub mod web_state;
pub use web_error::{SizeLimit, WebFailure};
pub use web_limits::{WebLimits, web_limits};

/// Asks `reserve` before each socket this library opens, and tells `release`
/// when it closes.
pub fn set_socket_quota(reserve: fn() -> bool, release: fn()) {
    bn_core_net::set_quota_hooks(reserve, release);
}
