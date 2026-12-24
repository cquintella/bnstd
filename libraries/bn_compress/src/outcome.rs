// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Error and stop translation for `BNCompress` native exports.

use std::ffi::{CStr, c_char};

use bn_core_compress::CompressError;
use bn_provider_abi::abi_types::{BN_NULL_ARGUMENT, HOST_STRING_MAX_BYTES, bn_ctx};
use bn_provider_abi::host::{
    DIAG_ALLOCATION_TOO_LARGE, DIAG_LIBRARY_CONTRACT_BROKEN, alloc_host_text, read_host_text,
    record_error, record_stop,
};
use bn_provider_abi::member::MemberFailure;

/// Why a member call did not produce its result.
#[derive(Debug)]
pub(crate) enum Fail {
    /// A `BNCompress` domain error, reported as the call's `Error`.
    Compress(CompressError),
    /// A broken call contract, reported as a stop.
    Stop(&'static CStr),
}

impl From<CompressError> for Fail {
    fn from(failure: CompressError) -> Self {
        Self::Compress(failure)
    }
}

impl Fail {
    pub(crate) const fn contract() -> Self {
        Self::Stop(DIAG_LIBRARY_CONTRACT_BROKEN)
    }
}

impl MemberFailure for Fail {
    fn no_context() -> Self {
        Self::contract()
    }

    fn report(self, ctx: Option<&bn_ctx>, operation: &str) -> i32 {
        match self {
            Self::Compress(failure) => record_error(
                ctx,
                failure.code,
                operation,
                &failure.message,
                &failure.cause,
            ),
            Self::Stop(diagnostic) => record_stop(ctx, diagnostic),
        }
    }

    fn stop(self, ctx: Option<&bn_ctx>) -> i32 {
        match self {
            Self::Compress(_) => BN_NULL_ARGUMENT,
            Self::Stop(diagnostic) => record_stop(ctx, diagnostic),
        }
    }
}

pub(crate) type Done<T> = Result<T, Fail>;

pub(crate) fn text(ctx: &bn_ctx, value: *const c_char) -> Done<&str> {
    read_host_text(ctx, value, HOST_STRING_MAX_BYTES).map_err(|_| Fail::contract())
}

pub(crate) fn host_text(ctx: &bn_ctx, value: &str) -> Done<*mut c_char> {
    alloc_host_text(ctx, value, HOST_STRING_MAX_BYTES).ok_or(Fail::Stop(DIAG_ALLOCATION_TOO_LARGE))
}

pub(crate) fn count(value: usize) -> Done<i64> {
    i64::try_from(value).map_err(|_| Fail::contract())
}

pub(crate) fn index(value: i32) -> Result<usize, CompressError> {
    usize::try_from(value).map_err(|_| CompressError::invalid_index())
}
