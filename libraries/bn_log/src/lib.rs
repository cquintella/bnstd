// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNLog` on Basic Next ABI 0 (`binding 2`).
//!
//! At run time this crate depends only on `bn_core_log` (plus `rustix` on Unix
//! for RFC 5424 `HOSTNAME`), defining or importing zero `bn_rt_*` or host-owned
//! ABI symbols. Every `STRING` read, ARC handle lifecycle, console/file write,
//! capability check, and timestamp passes through `bn_host_v1` in the call's
//! [`abi_types::bn_ctx`].

mod abi_types;
mod ffi;
mod host;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};

pub use ffi::{
    bn_log_logger_close, bn_log_logger_destroy, bn_log_logger_flush, bn_log_logger_native_access,
    bn_log_logger_native_set_access_defaults, bn_log_logger_native_set_defaults,
    bn_log_logger_native_write, bn_log_logger_new, bn_log_logger_set_level,
};

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
