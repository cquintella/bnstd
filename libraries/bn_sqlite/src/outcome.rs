// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! How a member's failure crosses the boundary: a `BNSqlite` failure is the
//! call's `Error` (or a stop, for a member with a `stop` record); a host
//! that breaks the call's contract stops the program.

use std::ffi::{CStr, c_char};

use bn_core_sqlite::SqliteFailure;
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, HOST_STRING_MAX_BYTES, bn_ctx};
use bn_provider_abi::host::{
    DIAG_ALLOCATION_TOO_LARGE, DIAG_LIBRARY_CONTRACT_BROKEN, alloc_host_text, read_host_text,
    record_error, record_stop,
};

/// Why a member call did not produce its result.
#[derive(Debug)]
pub(crate) enum Fail {
    /// A `BNSqlite` failure, reported as the call's `Error`.
    Sqlite(SqliteFailure),
    /// A broken call contract (a dead handle, a string the host did not
    /// pass, an index the module never asks for), reported as a stop.
    Stop(&'static CStr),
}

impl From<SqliteFailure> for Fail {
    fn from(failure: SqliteFailure) -> Self {
        Self::Sqlite(failure)
    }
}

impl Fail {
    /// A broken call contract.
    pub(crate) const fn contract() -> Self {
        Self::Stop(DIAG_LIBRARY_CONTRACT_BROKEN)
    }

    /// The status of a `T OR Error` member of `operation`: a failure
    /// becomes its `Error`.
    pub(crate) fn report(self, ctx: Option<&bn_ctx>, operation: &str) -> i32 {
        match self {
            Self::Sqlite(failure) => record_error(
                ctx,
                failure.code(),
                operation,
                &failure.message(),
                &failure.cause(),
            ),
            Self::Stop(diagnostic) => record_stop(ctx, diagnostic),
        }
    }

    /// The status of a member with a `stop` record: every failure stops, a
    /// `BNSqlite` failure with `LIBRARY_CONTRACT_BROKEN`.
    pub(crate) fn stop(self, ctx: Option<&bn_ctx>) -> i32 {
        match self {
            Self::Sqlite(_) => BN_NULL_ARGUMENT,
            Self::Stop(diagnostic) => record_stop(ctx, diagnostic),
        }
    }
}

/// What a member body yields.
pub(crate) type Done<T> = Result<T, Fail>;

/// The validated context of a call.
pub(crate) fn context(ctx: Option<&bn_ctx>) -> Done<&bn_ctx> {
    ctx.ok_or_else(Fail::contract)
}

/// A `STRING` argument borrowed for the call.
pub(crate) fn text(ctx: &bn_ctx, value: *const c_char) -> Done<&str> {
    read_host_text(ctx, value, HOST_STRING_MAX_BYTES).map_err(|_| Fail::contract())
}

/// `value` as a host-owned `STRING` result.
pub(crate) fn host_text(ctx: &bn_ctx, value: &str) -> Done<*mut c_char> {
    alloc_host_text(ctx, value, HOST_STRING_MAX_BYTES).ok_or(Fail::Stop(DIAG_ALLOCATION_TOO_LARGE))
}

/// A count as an `INTEGER` result.
pub(crate) fn count(value: usize) -> Done<i64> {
    i64::try_from(value).map_err(|_| Fail::contract())
}

/// An `INTEGER` index argument the module computed; a negative one is a
/// broken contract.
pub(crate) fn index(value: i32) -> Done<usize> {
    usize::try_from(value).map_err(|_| Fail::contract())
}
