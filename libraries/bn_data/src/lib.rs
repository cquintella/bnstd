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

mod counted;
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

use std::ffi::c_char;

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_add_integer_start(
    frame: u64,
    name: *const c_char,
    length: u32,
) -> i32 {
    let Some(name) = bn_rt::c_str(name) else {
        return -1;
    };
    dataframe_abi::add_integer_column_storage(frame, name, length)
        .and_then(|index| {
            i32::try_from(index).map_err(|_| dataframe_abi::BN_DATAFRAME_CONTRACT_ERROR)
        })
        .unwrap_or_else(|status| -i32::try_from(status).unwrap_or(1))
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_set_integer_cell(
    frame: u64,
    column: i32,
    row: u32,
    value: i64,
) -> i32 {
    let Ok(column) = u32::try_from(column) else {
        return dataframe_abi::BN_DATAFRAME_INVALID_ARGUMENT;
    };
    dataframe_abi::set_integer_cell_storage(frame, column, row, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dataframe_column_name_owned(frame: u64, index: u32) -> *mut c_char {
    dataframe_abi::column_name_storage(frame, index)
        .map_or(std::ptr::null_mut(), |name| bn_rt::c_string(&name))
}
