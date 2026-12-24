// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! How a member's failure crosses the boundary: a cryptographic failure is
//! the call's `Error` (or a stop, for a member with a `stop` record); a host
//! that breaks the call's contract stops the program.

use std::ffi::{CStr, c_char};

use bn_core_crypto::CryptoFailure;
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, HOST_STRING_MAX_BYTES, bn_ctx};
use bn_provider_abi::host::{
    DIAG_ALLOCATION_TOO_LARGE, DIAG_LIBRARY_CONTRACT_BROKEN, alloc_host_text, read_host_text,
    record_error, record_stop,
};
use bn_provider_abi::member::{MemberFailure, NamedFailure};

/// Why a member call did not produce its result.
#[derive(Debug)]
pub(crate) enum Fail {
    /// A `BNCrypto` failure, reported as the call's `Error`.
    Crypto(CryptoFailure),
    /// A broken call contract (a dead handle, a string the host did not
    /// pass, a refused allocation), reported as a stop.
    Stop(&'static CStr),
}

impl From<CryptoFailure> for Fail {
    fn from(failure: CryptoFailure) -> Self {
        Self::Crypto(failure)
    }
}

impl Fail {
    /// A broken call contract.
    pub(crate) const fn contract() -> Self {
        Self::Stop(DIAG_LIBRARY_CONTRACT_BROKEN)
    }
}

impl MemberFailure for Fail {
    fn no_context() -> Self {
        Self::contract()
    }

    /// A `CryptoFailure` names its own operation, which prevails.
    fn report(self, ctx: Option<&bn_ctx>, _operation: &str) -> i32 {
        self.report_named(ctx)
    }

    /// The status of a member with a `stop` record: every failure stops, a
    /// `BNCrypto` failure with `LIBRARY_CONTRACT_BROKEN`.
    fn stop(self, ctx: Option<&bn_ctx>) -> i32 {
        match self {
            Self::Crypto(_) => BN_NULL_ARGUMENT,
            Self::Stop(diagnostic) => record_stop(ctx, diagnostic),
        }
    }
}

impl NamedFailure for Fail {
    /// The status of a `T OR Error` member: a failure becomes its `Error`.
    fn report_named(self, ctx: Option<&bn_ctx>) -> i32 {
        match self {
            Self::Crypto(failure) => record_error(
                ctx,
                failure.code(),
                failure.operation(),
                &failure.message(),
                &failure.cause(),
            ),
            Self::Stop(diagnostic) => record_stop(ctx, diagnostic),
        }
    }
}

/// What a member body yields.
pub(crate) type Done<T> = Result<T, Fail>;

/// A `STRING` argument borrowed for the call.
pub(crate) fn text(ctx: &bn_ctx, value: *const c_char) -> Done<&str> {
    read_host_text(ctx, value, HOST_STRING_MAX_BYTES).map_err(|_| Fail::contract())
}

/// A `STRING OR NULL` argument: `None` for `NULL`.
pub(crate) fn optional_text(ctx: &bn_ctx, value: *const c_char) -> Done<Option<&str>> {
    if value.is_null() {
        Ok(None)
    } else {
        text(ctx, value).map(Some)
    }
}

/// `value` as a host-owned `STRING` result.
pub(crate) fn host_text(ctx: &bn_ctx, value: &str) -> Done<*mut c_char> {
    alloc_host_text(ctx, value, HOST_STRING_MAX_BYTES).ok_or(Fail::Stop(DIAG_ALLOCATION_TOO_LARGE))
}

/// A `BOOLEAN` result.
pub(crate) fn boolean(value: bool) -> i32 {
    i32::from(value)
}

/// A length or count as an `INTEGER` result.
pub(crate) fn count(value: usize) -> Done<i64> {
    i64::try_from(value).map_err(|_| Fail::contract())
}
