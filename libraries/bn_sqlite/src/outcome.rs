// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! How a member's failure crosses the boundary: a `BNSqlite` failure is the
//! call's `Error` (or a stop, for a member with a `stop` record); a host
//! that breaks the call's contract stops the program.

use bn_core_sqlite::SqliteFailure;
use bn_provider_abi::define_member_failure;
use bn_provider_abi::host::record_error;

define_member_failure!(SqliteFailure, |failure, ctx, operation| record_error(
    ctx,
    failure.code(),
    operation,
    &failure.message(),
    &failure.cause(),
));

/// An `INTEGER` index argument the module computed; a negative one is a
/// broken contract.
pub(crate) fn index(value: i32) -> Done<usize> {
    usize::try_from(value).map_err(|_| Fail::contract())
}
