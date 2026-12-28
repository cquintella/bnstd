// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Error and stop translation for `BNCompress` native exports.

use bn_core_compress::{CODE_INTERNAL_ERROR, CODE_LIMIT_EXCEEDED, CompressError};
use bn_provider_abi::define_member_failure;
use bn_provider_abi::failure::CallCodes;
use bn_provider_abi::host::record_error;

const CODES: CallCodes = CallCodes {
    text_limit: CODE_LIMIT_EXCEEDED,
    internal: CODE_INTERNAL_ERROR,
};

define_member_failure!(
    CompressError,
    CODES,
    |failure, ctx, operation| record_error(
        ctx,
        failure.code,
        operation,
        &failure.message,
        &failure.cause,
    )
);

pub(crate) fn index(value: i32) -> Result<usize, CompressError> {
    usize::try_from(value).map_err(|_| CompressError::invalid_index())
}
