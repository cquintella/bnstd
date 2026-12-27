// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNString` on Basic Next ABI 0 (`binding 2`).
//!
//! At run time this crate depends only on `bn_core_string`, defining or
//! importing zero `bn_rt_*` or host-owned ABI symbols. Every string allocation
//! and ARC handle registration passes through `bn_host_v1` in the call's
//! [`abi_types::bn_ctx`].

use bn_provider_abi::abi_types;
pub mod catalog;
mod ffi;
use bn_provider_abi::host;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};

pub use ffi::{
    bn_string_native_to_float, bn_string_native_to_int32, bn_string_native_to_int64,
    bn_string_native_to_number_kind, bn_string_string_concat, bn_string_string_contains,
    bn_string_string_destroy, bn_string_string_is_empty, bn_string_string_len,
    bn_string_string_length, bn_string_string_native_char_at, bn_string_string_native_index_of,
    bn_string_string_native_number_float, bn_string_string_native_number_int32,
    bn_string_string_native_number_int64, bn_string_string_native_number_kind,
    bn_string_string_native_tokenizer, bn_string_string_new, bn_string_string_to_lower,
    bn_string_string_to_string, bn_string_string_to_upper, bn_string_string_trim,
    bn_string_to_lower, bn_string_to_upper, bn_string_tokenizer_destroy,
    bn_string_tokenizer_native_has_next, bn_string_tokenizer_native_next, bn_string_tokenizer_new,
    bn_string_tokenizer_reset,
};

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
