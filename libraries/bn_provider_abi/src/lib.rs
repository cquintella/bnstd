// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Shared ABI-0 boundary for native Basic Next providers.

pub mod arc;
pub mod catalog;
pub mod const_text;
pub mod failure;
pub mod host;
pub mod host_file;
mod host_slots;
pub mod member;
pub mod numeric;
mod report;
pub mod shared_bytes;
pub mod shared_queue;

/// The records, constants and status rules of the library ABI.
pub use bn_abi_layout as abi_types;
