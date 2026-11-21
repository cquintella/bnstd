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

//! Basic Next `BNDispatch` standard library native runtime implementation.

#![allow(
    unreachable_pub,
    clippy::allow_attributes_without_reason,
    clippy::let_underscore_must_use,
    clippy::string_slice,
    clippy::expect_used,
    clippy::panic,
    reason = "DEC-55: native"
)]

pub use bn_rt::*;

pub mod counted;
pub use counted::{Counted, Release};

pub mod dispatch_abi;
pub mod dispatch_error;
pub mod dispatch_sync;
pub mod dispatch_sync_abi;

pub use dispatch_abi::*;
pub use dispatch_sync_abi::*;

/// The library name in `IMPORT BNDispatch`.
pub const LIBRARY_NAME: &str = "BNDispatch";
/// Path of the binding descriptor relative to `modules/bn`.
pub const BINDING_PATH: &str = "BNDispatch.binding";
/// Embedded binding descriptor text.
pub const BINDING_TEXT: &str = include_str!("../../../modules/bn/BNDispatch.binding");

/// Generated thunks for `BNDispatch` plus the `AWAIT` entry point.
pub mod thunks {
    include!(concat!(env!("OUT_DIR"), "/dispatch_thunks.rs"));

    /// Looks up a thunk by symbol, including `bn_rt_dispatch_await`.
    #[must_use]
    pub fn library_thunk(symbol: &str) -> Option<&'static ::bn_abi::thunk::Entry> {
        if symbol == "bn_rt_dispatch_await" {
            return Some(&crate::dispatch_abi::AWAIT_THUNK);
        }
        generated_library_thunk(symbol)
    }
}
