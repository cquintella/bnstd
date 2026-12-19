// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNSqlite` handle classes as host ARC payloads
//! (`HOST.NativeHandle`), each behind a `Mutex`. A `Statement` shares its
//! `Connection`'s state, so closing the connection closes the statement.

use std::ffi::{CStr, c_void};
use std::sync::{Arc, Mutex};

use bn_core_sqlite::{ConnectionState, PreparedStatement, QueryRows};
use bn_provider_abi::abi_types::{BnLibraryDestructor, bn_ctx};
use bn_provider_abi::host::{destroy_arc_payload, register_arc_payload, resolve_arc_ref};

use crate::outcome::{Done, Fail};

/// One handle class: its ARC class name and the destructor the host calls.
pub(crate) trait Class: Sized + Send + 'static {
    const NAME: &'static CStr;
    const DESTROY: BnLibraryDestructor;
}

/// Declares the destructor export of a class and binds the class to it.
macro_rules! class {
    ($payload:ty, $wrapper:ident, $name:literal, $destroy:ident) => {
        /// The payload of one handle class.
        pub(crate) struct $wrapper(pub(crate) $payload);

        impl Class for $wrapper {
            const NAME: &'static CStr = $name;
            const DESTROY: BnLibraryDestructor = $destroy;
        }

        /// Destructor the host ARC calls when the last reference goes.
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $destroy(payload: *mut c_void) {
            std::panic::catch_unwind(|| destroy_arc_payload::<Mutex<$wrapper>>(payload))
                .unwrap_or_default();
        }
    };
}

class!(
    Arc<ConnectionState>,
    ConnectionValue,
    c"BNSqlite.Connection",
    bn_sqlite_connection_destroy
);
class!(
    PreparedStatement,
    StatementValue,
    c"BNSqlite.Statement",
    bn_sqlite_statement_destroy
);
class!(
    QueryRows,
    RowsValue,
    c"BNSqlite.Rows",
    bn_sqlite_rows_destroy
);

/// Registers `value` with the host ARC and returns its handle.
pub(crate) fn publish<T: Class>(ctx: &bn_ctx, value: T) -> Done<u64> {
    register_arc_payload(ctx, T::NAME, Mutex::new(value), T::DESTROY).ok_or_else(Fail::contract)
}

/// Runs `operation` on the payload of `handle`. A dead handle, one of
/// another class, or a payload whose earlier call panicked mid-change is a
/// broken contract.
pub(crate) fn with<T: Class, R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut T) -> Done<R>,
) -> Done<R> {
    let payload = resolve_arc_ref::<Mutex<T>>(ctx, handle, T::NAME).ok_or_else(Fail::contract)?;
    let mut guard = payload.lock().map_err(|_| Fail::contract())?;
    operation(&mut guard)
}

/// The shared state of the `Connection` handle.
pub(crate) fn connection(ctx: &bn_ctx, handle: u64) -> Done<Arc<ConnectionState>> {
    with(ctx, handle, |value: &mut ConnectionValue| {
        Ok(Arc::clone(&value.0))
    })
}
