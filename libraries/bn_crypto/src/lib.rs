// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNCrypto` on Basic Next ABI 0 (`binding 2`).
//!
//! At run time this crate depends only on `bn_core_crypto`, `bn_provider_abi`
//! and `zeroize`, defining or importing zero `bn_rt_*` symbols. Every handle
//! class of the module is a host ARC handle (`HOST.NativeHandle`).

use bn_provider_abi::abi_types;

mod files;
mod handles;
mod members;
mod outcome;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};
pub use handles::{
    bn_crypto_bytes_destroy, bn_crypto_hasher_destroy, bn_crypto_key_destroy,
    bn_crypto_mac_stream_destroy, bn_crypto_private_key_destroy, bn_crypto_public_key_destroy,
    bn_crypto_secret_destroy, bn_crypto_secret_key_destroy,
};
pub use members::*;

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
include!(concat!(env!("OUT_DIR"), "/signature_checks.rs"));
