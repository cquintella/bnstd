// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNSqlite` handle classes as host ARC payloads
//! (`HOST.NativeHandle`), each behind a `Mutex`. A `Statement` shares its
//! `Connection`'s state, so closing the connection closes the statement.

use bn_core_sqlite::catalog::generated::sqlite as txt;
use std::sync::Arc;

use bn_core_sqlite::{ConnectionState, PreparedStatement, QueryRows};
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::arc::{ArcClass, publish_arc, with_arc};
use bn_provider_abi::define_arc_class;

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

/// Registers `value` with the host ARC and returns its handle.
pub(crate) fn publish<T: ArcClass>(ctx: &bn_ctx, value: T) -> Done<u64> {
    publish_arc(ctx, value).ok_or_else(Fail::contract)
}

/// Runs `operation` on the payload of `handle`. A dead handle, one of
/// another class, or a payload whose earlier call panicked mid-change is a
/// broken contract.
pub(crate) fn with<T: ArcClass, R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut T) -> Done<R>,
) -> Done<R> {
    with_arc(ctx, handle, Fail::contract, operation)
}

/// The shared state of the `Connection` handle.
pub(crate) fn connection(ctx: &bn_ctx, handle: u64) -> Done<Arc<ConnectionState>> {
    with(ctx, handle, |value: &mut ConnectionValue| {
        Ok(Arc::clone(&value.0))
    })
}
