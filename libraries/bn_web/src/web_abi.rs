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
//! Every member enters through the shared forms of `bn_provider_abi::member`,
//! and every host interaction (strings, ARC handles, error reports,
//! capabilities, and policy-checked files) crosses through `bn_provider_abi`
//! and the host table `bn_host_v1`; this crate carries zero `bn_rt_*` imports.

mod access;
mod callback;
mod client_bodies;
mod client_files;
pub(crate) mod client_options;
mod client_transfer;
mod client_values;
mod handles;
mod host_table;
mod outcome;
mod request;
mod response;
mod server;
mod server_dispatch;
mod server_live;
mod state_values;
mod static_opener;
mod static_reader;
#[cfg(test)]
mod tests;

pub use access::*;
pub use client_bodies::*;
pub use client_files::*;
pub use client_options::*;
pub use client_transfer::*;
pub use client_values::*;
pub use handles::*;
pub use request::*;
pub use response::*;
pub use server::*;
pub use server_dispatch::*;
pub use state_values::*;

/// A `BOOLEAN` crosses the C ABI as `i32`: this value is false, any other is
/// true.
pub(crate) const BN_FALSE: i32 = 0;
