// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI provider for `BNSqlite` on Basic Next ABI 0 (`binding 2`).
//!
//! At run time this crate depends only on `bn_core_sqlite` and
//! `bn_provider_abi`, defining or importing zero `bn_rt_*` symbols.
//! `Connection`, `Statement` and the module-private `Rows` are host ARC
//! handles (`HOST.NativeHandle`); the file policy is the host's, asked
//! through `path_authorize`, and the `DataFrame` of a query is built by
//! `BNSqlite.bn` through the public `BNData` API.

use bn_provider_abi::abi_types;

mod handles;
mod members;
mod outcome;
mod table_store;

pub use abi_types::{bn_ctx, bn_host_v1, bn_library_info, bn_report};
pub use handles::{
    bn_sqlite_connection_destroy, bn_sqlite_rows_destroy, bn_sqlite_search_destroy,
    bn_sqlite_statement_destroy, bn_sqlite_table_write_destroy,
};
pub use members::*;
pub use table_store::*;

include!(concat!(env!("OUT_DIR"), "/library_info.rs"));
include!(concat!(env!("OUT_DIR"), "/signature_checks.rs"));
