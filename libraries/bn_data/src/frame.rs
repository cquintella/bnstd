// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A `BNData.DataFrame` as a host ARC handle (`HOST.NativeHandle`), and the
//! report of a `DataFailure` as the call's `Error`.

use std::ffi::c_char;
use std::sync::{Mutex, MutexGuard};

use bn_core_data::{DATAFRAME_ARC_CLASS, DataFailure, DataFrameResource, StoredValue};
use bn_provider_abi::abi_types::{HOST_STRING_MAX_BYTES, bn_ctx};
use bn_provider_abi::host::{
    Outcome, alloc_host_text, destroy_arc_payload, read_host_text, record_error,
    register_arc_payload, resolve_arc_ref,
};

/// A frame's cells.
pub(crate) type Frame = DataFrameResource<StoredValue>;

/// The payload the host ARC holds for one `DataFrame`.
type Payload = Mutex<Frame>;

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

/// Destructor the host ARC calls when a `DataFrame`'s last reference goes.
#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_data_data_frame_destroy(payload: *mut std::ffi::c_void) {
    std::panic::catch_unwind(|| destroy_arc_payload::<Payload>(payload)).unwrap_or_default();
}

/// Registers `frame` with the host ARC and returns its handle.
pub(crate) fn publish(ctx: &bn_ctx, frame: Frame) -> Result<u64, DataFailure> {
    register_arc_payload(
        ctx,
        DATAFRAME_ARC_CLASS,
        Mutex::new(frame),
        bn_data_data_frame_destroy,
    )
    .ok_or(DataFailure::InvalidHandle)
}

fn payload(ctx: &bn_ctx, handle: u64) -> Result<&Payload, DataFailure> {
    resolve_arc_ref::<Payload>(ctx, handle, DATAFRAME_ARC_CLASS).ok_or(DataFailure::InvalidHandle)
}

/// A frame whose earlier call panicked mid-change is not trusted again.
fn lock(payload: &Payload) -> Result<MutexGuard<'_, Frame>, DataFailure> {
    payload.lock().map_err(|_| DataFailure::InvalidHandle)
}

/// Runs `operation` on the frame `handle`.
pub(crate) fn with_frame<T>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&Frame) -> Result<T, DataFailure>,
) -> Result<T, DataFailure> {
    let guard = lock(payload(ctx, handle)?)?;
    operation(&guard)
}

/// Runs `operation` on the frame `handle`, which it may change.
pub(crate) fn with_frame_mut<T>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut Frame) -> Result<T, DataFailure>,
) -> Result<T, DataFailure> {
    let mut guard = lock(payload(ctx, handle)?)?;
    operation(&mut guard)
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
    let left_payload = payload(ctx, left)?;
    let right_payload = payload(ctx, right)?;
    if std::ptr::eq(left_payload, right_payload) {
        let both = lock(left_payload)?;
        return operation(&both, &both);
    }
    if std::ptr::from_ref(left_payload) < std::ptr::from_ref(right_payload) {
        let left_guard = lock(left_payload)?;
        let right_guard = lock(right_payload)?;
        operation(&left_guard, &right_guard)
    } else {
        let right_guard = lock(right_payload)?;
        let left_guard = lock(left_payload)?;
        operation(&left_guard, &right_guard)
    }
}
