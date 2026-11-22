#![allow(clippy::not_unsafe_ptr_arg_deref)]
#![allow(clippy::single_match_else)]
#![allow(clippy::cast_precision_loss)]
#![allow(clippy::cast_possible_wrap)]
#![allow(clippy::missing_panics_doc)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::must_use_candidate)]
#![allow(unsafe_code)]
// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNData` standard library: C ABI exports and native `DataFrame` runtime.

#![allow(
    unreachable_pub,
    clippy::allow_attributes_without_reason,
    clippy::let_underscore_must_use,
    clippy::string_slice,
    clippy::expect_used,
    clippy::panic,
    reason = "DEC-55: native"
)]

pub mod dataframe_abi;
pub mod dataframe_csv;
pub mod dataframe_na_abi;
pub mod dataframe_ops;

pub use dataframe_abi::*;
pub use dataframe_na_abi::*;
pub use dataframe_ops::*;

/// Thunks generated from the BNData descriptor by the core's shared
/// generator: the calls `bni` makes into the exports above.
pub mod thunks {
    #![allow(
        unsafe_code,
        clippy::missing_docs_in_private_items,
        reason = "generated thunks for the exports of this crate"
    )]
    include!(concat!(env!("OUT_DIR"), "/data_thunks.rs"));
}

/// The module name a program imports.
pub const LIBRARY_NAME: &str = "BNData";

/// The descriptor path a host reports when a thunk does not match.
pub const BINDING_PATH: &str = "modules/bn/BNData.binding";

/// The descriptor the thunks were generated from.
pub const BINDING_TEXT: &str = include_str!("../../../modules/bn/BNData.binding");
