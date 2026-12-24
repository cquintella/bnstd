// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNDispatch` on Basic Next ABI 0 (`binding 2`).
//!
//! Depends only on `bn_core_dispatch`, `bn_limits`, and `bn_provider_abi`:
//! zero `bn_rt` runtime dependency and zero wildcard runtime re-export.

#![allow(
    unreachable_pub,
    clippy::allow_attributes_without_reason,
    clippy::not_unsafe_ptr_arg_deref,
    clippy::missing_panics_doc,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    reason = "C ABI exports validate raw pointers and follow ABI-0 conventions"
)]

use bn_provider_abi::abi_types;

pub mod dispatch_abi;
pub mod dispatch_error;
pub mod dispatch_sync;
pub mod dispatch_sync_abi;
mod task_outcome_abi;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};
pub use dispatch_abi::*;
pub use dispatch_sync_abi::*;

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
include!(concat!(env!("OUT_DIR"), "/signature_checks.rs"));
