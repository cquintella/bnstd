// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! How a member's failure crosses the boundary: a cryptographic failure is
//! the call's `Error` (or a stop, for a member with a `stop` record); a host
//! that breaks the call's contract stops the program.

use std::ffi::c_char;

use bn_core_crypto::CryptoFailure;
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::define_member_failure;
use bn_provider_abi::host::record_error;
use bn_provider_abi::member::{MemberFailure as _, NamedFailure};

// A `CryptoFailure` names its own operation, which prevails.
define_member_failure!(CryptoFailure, |failure, ctx, _operation| record_error(
    ctx,
    failure.code(),
    failure.operation(),
    &failure.message(),
    &failure.cause(),
));

impl NamedFailure for Fail {
    fn report_named(self, ctx: Option<&bn_ctx>) -> i32 {
        self.report(ctx, "")
    }
}

/// A `STRING OR NULL` argument: `None` for `NULL`.
pub(crate) fn optional_text(ctx: &bn_ctx, value: *const c_char) -> Done<Option<&str>> {
    if value.is_null() {
        Ok(None)
    } else {
        text(ctx, value).map(Some)
    }
}

/// A `BOOLEAN` result.
pub(crate) fn boolean(value: bool) -> i32 {
    i32::from(value)
}
