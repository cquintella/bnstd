// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNFfi` on Basic Next ABI 0 (`binding 2`).
//!
//! Depends only on `bn_core_ffi` and `bn_provider_abi`: it reaches the
//! program's strings, handles and regions through the host table alone.

#![allow(
    unreachable_pub,
    clippy::not_unsafe_ptr_arg_deref,
    clippy::must_use_candidate,
    reason = "C ABI exports validate raw pointers and follow ABI-0 conventions"
)]

use bn_provider_abi::abi_types;

mod array_abi;
mod call_abi;
mod record;
mod scalar_abi;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};
pub use array_abi::*;
pub use call_abi::*;
pub use record::*;
pub use scalar_abi::*;

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
include!(concat!(env!("OUT_DIR"), "/signature_checks.rs"));
