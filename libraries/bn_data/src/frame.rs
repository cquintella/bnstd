// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A `BNData.DataFrame` as a host ARC handle (`HOST.NativeHandle`), and the
//! report of a `DataFailure` as the call's `Error`.

use bn_core_data::catalog::generated::data as txt;
use std::ffi::c_char;

use bn_core_data::{DataFailure, DataFrameResource, StoredValue};
use bn_provider_abi::abi_types::{HOST_STRING_MAX_BYTES, bn_ctx};
use bn_provider_abi::arc::{publish_arc, with_arc, with_two_arcs};
use bn_provider_abi::define_arc_class;
use bn_provider_abi::host::{Outcome, alloc_host_text, read_host_text, record_error};

/// A frame's cells.
pub(crate) type Frame = DataFrameResource<StoredValue>;

define_arc_class!(
    pub(crate) FrameValue(Frame),
    bn_provider_abi::c_text!(txt::CLASS_DATA_FRAME),
    bn_data_data_frame_destroy
);

/// A `BNData` member's operation name, as its `Error.Operation` reports it.
pub(crate) type Operation = &'static str;

/// Host string transfer bound (`HOST_STRING_MAX_BYTES`).
const TEXT_BOUND: usize = HOST_STRING_MAX_BYTES;

/// Reports `failure` as the `Error` of `operation` and returns its status.
pub(crate) fn failed(ctx: Option<&bn_ctx>, operation: Operation, failure: &DataFailure) -> i32 {
    record_error(
        ctx,
        failure.code(),
        operation,
        &failure.message(),
        &failure.cause(),
    )
}

/// The `Outcome` of a `DataFailure` result for `operation`.
pub(crate) fn report<T>(
    ctx: Option<&bn_ctx>,
    operation: Operation,
    result: Result<T, DataFailure>,
) -> Outcome<T> {
    result.map_err(|failure| failed(ctx, operation, &failure))
}

/// The validated context of a call: a call without one cannot reach the
/// host, which is a broken contract reported as an invalid handle.
pub(crate) fn context(ctx: Option<&bn_ctx>) -> Result<&bn_ctx, DataFailure> {
    ctx.ok_or(DataFailure::InvalidHandle)
}

/// A `STRING` argument borrowed for the call.
pub(crate) fn text(ctx: &bn_ctx, value: *const c_char) -> Result<&str, DataFailure> {
    read_host_text(ctx, value, TEXT_BOUND).map_err(|_| DataFailure::InvalidHandle)
}

/// `value` as a host-owned `STRING` result.
pub(crate) fn host_text(ctx: &bn_ctx, value: &str) -> Result<*mut c_char, DataFailure> {
    if value.len() > TEXT_BOUND {
        return Err(DataFailure::AllocationTooLarge {
            column: String::new(),
            statistic: "STRING".into(),
        });
    }
    alloc_host_text(ctx, value, TEXT_BOUND).ok_or_else(|| {
        DataFailure::InvalidArgument(bn_core_data::catalog::text("msg.host_string_failed").into())
    })
}

/// Registers `frame` with the host ARC and returns its handle.
pub(crate) fn publish(ctx: &bn_ctx, frame: Frame) -> Result<u64, DataFailure> {
    publish_arc(ctx, FrameValue(frame)).ok_or(DataFailure::InvalidHandle)
}

/// Runs `operation` on the frame `handle`.
pub(crate) fn with_frame<T>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&Frame) -> Result<T, DataFailure>,
) -> Result<T, DataFailure> {
    with_arc(
        ctx,
        handle,
        || DataFailure::InvalidHandle,
        |value: &mut FrameValue| operation(&value.0),
    )
}

/// Runs `operation` on the frame `handle`, which it may change.
pub(crate) fn with_frame_mut<T>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut Frame) -> Result<T, DataFailure>,
) -> Result<T, DataFailure> {
    with_arc(
        ctx,
        handle,
        || DataFailure::InvalidHandle,
        |value: &mut FrameValue| operation(&mut value.0),
    )
}

/// Runs `operation` on two frames, which may be the same one. Two distinct
/// frames are locked in address order, so two calls on the same pair from
/// different tasks never wait on each other in a cycle.
pub(crate) fn with_two_frames<T>(
    ctx: &bn_ctx,
    left: u64,
    right: u64,
    operation: impl FnOnce(&Frame, &Frame) -> Result<T, DataFailure>,
) -> Result<T, DataFailure> {
    with_two_arcs(
        ctx,
        left,
        right,
        || DataFailure::InvalidHandle,
        |left_val: &FrameValue, right_val: &FrameValue| operation(&left_val.0, &right_val.0),
    )
}
