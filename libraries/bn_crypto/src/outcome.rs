// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! How a member's failure crosses the boundary: a cryptographic failure is
//! the call's `Error` (or a stop, for a member with a `stop` record); any
//! other failure is `CallFailure`, with the codes below.

use std::ffi::c_char;

use bn_core_crypto::{CryptoFailure, codes};
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::define_member_failure;
use bn_provider_abi::failure::CallCodes;
use bn_provider_abi::host::record_error;

const CODES: CallCodes = CallCodes {
    text_limit: codes::INVALID_ARGUMENT,
    internal: codes::INTERNAL_ERROR,
};

// A `CryptoFailure` names its own operation, which prevails.
define_member_failure!(
    CryptoFailure,
    CODES,
    |failure, ctx, operation| record_error(
        ctx,
        failure.code(),
        failure.operation(),
        &failure.message(),
        &failure.cause(),
    )
);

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
