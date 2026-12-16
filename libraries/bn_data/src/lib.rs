// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNData` on Basic Next ABI 0 (`binding 2`).
//!
//! At run time this crate depends only on `bn_core_data`, `bn_core_math` and
//! `bn_provider_abi`, defining or importing zero `bn_rt_*` symbols. A
//! `DataFrame` is a host ARC handle (`HOST.NativeHandle`).

use bn_provider_abi::abi_types;

mod csv;
mod frame;
mod members;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};
pub use frame::bn_data_data_frame_destroy;
pub use members::*;

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
include!(concat!(env!("OUT_DIR"), "/signature_checks.rs"));
