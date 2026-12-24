// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! How a `BNWeb` member's failure crosses the boundary: the call's `Error`,
//! or a stop for a member whose result has no `OR Error`.

use std::ffi::c_char;

use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::host::{alloc_host_string, read_host_string, record_error};
use bn_provider_abi::member::MemberFailure;

use crate::catalog::generated::web as txt;
use crate::web_error::WebFailure;

/// The status of a call whose report carries its `Error`. The report names
/// the code: a status equal to a code could be read as a stop.
const FAILED: i32 = 1;

/// Why a member call did not produce its result.
#[derive(Debug)]
pub(crate) struct Fail(WebFailure);

impl From<WebFailure> for Fail {
    fn from(failure: WebFailure) -> Self {
        Self(failure)
    }
}

impl MemberFailure for Fail {
    fn no_context() -> Self {
        Self(WebFailure::Unavailable(
            txt::MSG_MISSING_HOST_CONTEXT.into(),
        ))
    }

    fn report(self, ctx: Option<&bn_ctx>, operation: &str) -> i32 {
        let _ = record_error(
            ctx,
            self.0.code(),
            &format!("BNWeb.{operation}"),
            &self.0.message(),
            &self.0.cause(),
        );
        FAILED
    }

    /// The host stops with `LIBRARY_CONTRACT_BROKEN`.
    fn stop(self, _ctx: Option<&bn_ctx>) -> i32 {
        FAILED
    }
}

/// What a member body yields.
pub(crate) type Done<T> = Result<T, Fail>;

/// The failure of a value whose handle is not live; `key` names its text.
pub(crate) fn not_live(key: &str) -> WebFailure {
    WebFailure::Closed(crate::catalog::text(key).into())
}

/// An `INVALID_ARGUMENT` whose text is `key`.
pub(crate) fn invalid(key: &str) -> WebFailure {
    WebFailure::InvalidArgument(crate::catalog::text(key).into())
}

/// A `STRING` argument borrowed for the call: null, any other pointer,
/// invalid UTF-8 and a text past the host bound are refused.
pub(crate) fn text(ctx: &bn_ctx, value: *const c_char) -> Result<&str, WebFailure> {
    read_host_string(ctx, value).ok_or_else(|| invalid("invalid.argument"))
}

/// `value` as a host-owned `STRING` result.
pub(crate) fn host_text(ctx: &bn_ctx, value: &str) -> Done<*mut c_char> {
    alloc_host_string(ctx, value).ok_or_else(|| {
        WebFailure::Unavailable(txt::MSG_HOST_STRING_ALLOCATION_FAILED.into()).into()
    })
}

/// A count as an `INTEGER` result; one past its range is its maximum.
pub(crate) fn integer(value: impl TryInto<i32>) -> i64 {
    value.try_into().unwrap_or(i32::MAX).into()
}

/// The text `get` finds at an `INTEGER` index argument of `count` values.
pub(crate) fn indexed<'a>(
    index: i32,
    count: usize,
    get: impl FnOnce(usize) -> Option<&'a str>,
) -> Result<String, WebFailure> {
    let found = usize::try_from(index).ok().and_then(get);
    found.map(str::to_owned).ok_or(WebFailure::IndexOutOfRange {
        index: i128::from(index),
        count,
    })
}
