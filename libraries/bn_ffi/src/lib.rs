// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Native C ABI exports and static library archive for `BNFfi`.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI exports take raw pointers from the caller and check them"
)]
#![allow(
    clippy::missing_panics_doc,
    reason = "C ABI exports document their status codes, not Rust panics"
)]
#![allow(
    clippy::missing_errors_doc,
    reason = "C ABI exports report errors through the call context"
)]

use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

pub mod ffi_abi;
pub use ffi_abi::*;

/// The library name in `IMPORT BNFfi`.
pub const LIBRARY_NAME: &str = "BNFfi";
/// Path of the binding descriptor relative to `modules/bn`.
pub const BINDING_PATH: &str = "BNFfi.binding";
/// Embedded binding descriptor text.
pub const BINDING_TEXT: &str = include_str!("../../../modules/bn/BNFfi.binding");

static SEARCH_PATHS: OnceLock<RwLock<Vec<PathBuf>>> = OnceLock::new();

/// Sets the dynamic library search paths used by `BNFfi.Call` in `bni`.
pub fn set_search_paths(paths: Vec<PathBuf>) {
    let lock = SEARCH_PATHS.get_or_init(|| RwLock::new(Vec::new()));
    if let Ok(mut guard) = lock.write() {
        *guard = paths;
    }
}

pub(crate) fn search_paths() -> Vec<PathBuf> {
    SEARCH_PATHS
        .get()
        .and_then(|lock| lock.read().ok().map(|guard| guard.clone()))
        .unwrap_or_default()
}

/// Generated thunks for `BNFfi`.
#[allow(
    unsafe_code,
    reason = "generated thunks dereference marshalled pointers"
)]
pub mod thunks {
    include!(concat!(env!("OUT_DIR"), "/ffi_thunks.rs"));
}
