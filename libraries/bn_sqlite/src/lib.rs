#![allow(clippy::not_unsafe_ptr_arg_deref)] // C ABI exports validate nullable out-pointers.
#![allow(clippy::single_match_else)]
#![allow(clippy::cast_precision_loss)]
#![allow(clippy::missing_panics_doc)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::must_use_candidate)]
// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Basic Next `BNSqlite` standard library native runtime implementation.

#![allow(
    unreachable_pub,
    clippy::allow_attributes_without_reason,
    clippy::let_underscore_must_use,
    clippy::string_slice,
    clippy::expect_used,
    clippy::panic,
    reason = "DEC-55: native"
)]

// Tests link `BNData`, which defines the frame constructor this library calls.
#[cfg(test)]
extern crate bn_data;

pub use bn_rt::*;

pub mod sqlite_abi;
pub mod sqlite_error;
pub use sqlite_abi::*;

/// Thunks generated from the BNSqlite descriptor by the core's shared
/// generator: the calls `bni` makes into the exports above.
pub mod thunks {
    #![allow(unsafe_code, reason = "generated thunks for the exports of this crate")]
    include!(concat!(env!("OUT_DIR"), "/sqlite_thunks.rs"));
}

/// The module name a program imports.
pub const LIBRARY_NAME: &str = "BNSqlite";

/// The descriptor path a host reports when a thunk does not match.
pub const BINDING_PATH: &str = "modules/bn/BNSqlite.binding";

/// The descriptor the thunks were generated from.
pub const BINDING_TEXT: &str = include_str!("../../../modules/bn/BNSqlite.binding");
