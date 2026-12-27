// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! How a member's failure crosses the boundary: a `BNSqlite` failure is the
//! call's `Error` (or a stop, for a member with a `stop` record); any
//! other failure is `CallFailure`, with the codes below.

use bn_core_sqlite::{SqliteFailure, codes};
use bn_provider_abi::define_member_failure;
use bn_provider_abi::failure::CallCodes;
use bn_provider_abi::host::record_error;

const CODES: CallCodes = CallCodes {
    text_limit: codes::LIMIT_EXCEEDED,
    internal: codes::INTERNAL_ERROR,
};

define_member_failure!(
    SqliteFailure,
    CODES,
    |failure, ctx, operation| record_error(
        ctx,
        failure.code(),
        operation,
        &failure.message(),
        &failure.cause(),
    )
);

/// An `INTEGER` index argument the module computed; a negative one is a
/// broken contract.
pub(crate) fn index(value: i32) -> Done<usize> {
    usize::try_from(value).map_err(|_| Fail::contract())
}
