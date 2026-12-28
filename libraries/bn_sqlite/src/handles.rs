// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNSqlite` handle classes as host ARC payloads
//! (`HOST.NativeHandle`), each behind a `Mutex`. A `Statement` shares its
//! `Connection`'s state, so closing the connection closes the statement.

use bn_core_sqlite::catalog::generated::sqlite as txt;
use std::sync::Arc;

use bn_core_sqlite::{ConnectionState, PreparedStatement, QueryRows, Search, WritePlan};
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::{define_arc_class, define_handle_access};

use crate::outcome::{Done, Fail};

define_arc_class!(
    pub(crate) ConnectionValue(Arc<ConnectionState>),
    bn_provider_abi::c_text!(txt::CLASS_CONNECTION),
    bn_sqlite_connection_destroy
);
define_arc_class!(
    pub(crate) StatementValue(PreparedStatement),
    bn_provider_abi::c_text!(txt::CLASS_STATEMENT),
    bn_sqlite_statement_destroy
);
define_arc_class!(
    pub(crate) RowsValue(QueryRows),
    bn_provider_abi::c_text!(txt::CLASS_ROWS),
    bn_sqlite_rows_destroy
);

define_arc_class!(
    pub(crate) TableWriteValue(WritePlan),
    bn_provider_abi::c_text!(txt::CLASS_TABLE_WRITE),
    bn_sqlite_table_write_destroy
);

define_arc_class!(
    pub(crate) SearchValue(Search),
    bn_provider_abi::c_text!(txt::CLASS_SEARCH),
    bn_sqlite_search_destroy
);

define_handle_access!();

/// The shared state of the `Connection` handle.
pub(crate) fn connection(ctx: &bn_ctx, handle: u64) -> Done<Arc<ConnectionState>> {
    with(ctx, handle, |value: &mut ConnectionValue| {
        Ok(Arc::clone(&value.0))
    })
}
