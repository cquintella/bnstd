// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb` isolated ABI-0 provider (`binding 2`): the C ABI of
//! `bn_core_web` over `bn_provider_abi`.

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

mod host_facts;
#[allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI out-parameters are checked non-null before dereference"
)]
pub(crate) mod web_abi;
pub(crate) use bn_core_web::{
    catalog, client_options, http, tls, web, web_error, web_limits, web_state,
};
pub use web_abi::*;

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
