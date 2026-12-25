// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNCompress` on Basic Next ABI 0 (`binding 2`).
//!
//! At run time this crate depends only on `bn_core_compress` and
//! `bn_provider_abi`, defining or importing zero `bn_rt_*` symbols and never
//! calling `std::fs`. `Bytes` is an immutable, lock-free host ARC handle;
//! `RawZip` is a mutable host ARC handle wrapped by `BNCompress.ZipArchive`
//! whose `DESTRUCTOR()` closes and flushes it with a live `bn_ctx`.

use bn_provider_abi::abi_types;

mod handles;
mod members;
mod outcome;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};
pub use handles::{bn_compress_bytes_destroy, bn_compress_raw_zip_destroy};
pub use members::*;

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
include!(concat!(env!("OUT_DIR"), "/signature_checks.rs"));
