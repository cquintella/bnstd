// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Pure Rust core logic for Basic Next `BNFfi`.

pub mod catalog;
pub mod ffi;
pub mod ffi_loader;
mod load_once;

#[cfg(test)]
mod ffi_tests;
