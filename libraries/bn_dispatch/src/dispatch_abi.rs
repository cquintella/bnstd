// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI of `BNDispatch.Queue` and `BNDispatch.Ticket` on Basic Next
//! ABI 0 (`binding 2`), using `bn_provider_abi::arc` and `bn_provider_abi::host`.

use bn_core_dispatch::catalog::generated::dispatch as txt;
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

pub use bn_provider_abi::abi_types::{
    BN_OK, BnCallbackBytes as BNValueBytes, BnCallbackDropFn, BnCallbackError as BNDispatchError,
    BnCallbackFn as BNDispatchTaskFn, BnCallbackPayload as BNValuePayload,
    BnCallbackValue as BNValue, BnCallbackValueKind as BNValueKind, bn_ctx,
};
use bn_provider_abi::arc::{ImmutableArcClass, publish_immutable_arc, with_immutable_arc};
use bn_provider_abi::define_immutable_arc_class;
use bn_provider_abi::host::{
    StringRelease, clear_report, destroy_arc_payload, guarded, is_valid_out_ptr, record_error,
    record_forwarded_error, register_arc_payload, resolve_arc_ref, with_validated_ctx,
    write_handle_out, write_out_slot,
};
use bn_provider_abi::shared_queue::{
    DISPATCH_QUEUE_ARC_CLASS, SharedQueueHeader, SharedQueueVtable,
};

use bn_core_dispatch::Queue;

use crate::dispatch_error::DispatchFailure;
use crate::task_outcome_abi::{Arguments, Outcome};

pub type BNDispatchHandle = u64;
pub(crate) type BNDispatchStatus = i32;

pub(crate) const BN_DISPATCH_OK: BNDispatchStatus = 0;
pub(crate) const BN_DISPATCH_ERROR: BNDispatchStatus = 1;
pub(crate) const BN_DISPATCH_TIMEOUT: BNDispatchStatus = 2;
pub(crate) const BN_DISPATCH_CANCELLED: BNDispatchStatus = 3;
pub(crate) const BN_DISPATCH_CLOSED: BNDispatchStatus = 4;
pub(crate) const BN_DISPATCH_INVALID_HANDLE: BNDispatchStatus = 5;
pub(crate) const BN_DISPATCH_LIMIT: BNDispatchStatus = 6;

/// The owner of the codes `AWAIT` itself gives (`error.md`, "Canonical domains").
const AWAIT_DOMAIN: &str = "CORE.Task";
const AWAIT_OPERATION: &str = "AWAIT";

struct Ticket {
    core: bn_core_dispatch::Ticket,
    outcome: Arc<Outcome>,
}

impl Ticket {
    /// Releases the result; the task, its status and its `Error` stay.
    fn close(&self) {
        self.core.close();
        self.outcome.close();
    }
}

impl Drop for Ticket {
    /// The last release acts as `ticket.Close()`: the queue owns the task, which
    /// still runs when it is pending (`bndispatch.md`, "Queue and Ticket").
    fn drop(&mut self) {
        self.close();
    }
}

#[repr(C)]
struct QueuePayload {
    header: SharedQueueHeader,
    queue: Arc<Queue>,
}

struct ForeignJobGuard {
    user_data: *mut c_void,
    run: unsafe extern "C" fn(*mut c_void),
    cancel: unsafe extern "C" fn(*mut c_void),
    armed: bool,
}

#[allow(
    unsafe_code,
    reason = "C ABI foreign job callback and user_data are Send across worker threads per SharedQueueVtable contract"
)]
// SAFETY: `SharedQueueHandle::submit` requires `F: Send + 'static` and passes
// static function pointers for `run` and `cancel`.
unsafe impl Send for ForeignJobGuard {}

impl ForeignJobGuard {
    #[allow(
        unsafe_code,
        reason = "C ABI: executes foreign job once and disarms cancel drop guard"
    )]
    fn run_once(mut self) {
        self.armed = false;
        // SAFETY: `user_data` ownership was transferred on `submit`.
        unsafe { (self.run)(self.user_data) };
    }
}

impl Drop for ForeignJobGuard {
    #[allow(
        unsafe_code,
        reason = "C ABI: cancels unrun foreign job when dropped before execution"
    )]
    fn drop(&mut self) {
        if self.armed {
            self.armed = false;
            // SAFETY: `user_data` ownership was transferred on accepted `submit`
            // and `run_once` was never invoked.
            unsafe { (self.cancel)(self.user_data) };
        }
    }
}

#[allow(
    unsafe_code,
    reason = "C ABI vtable retain for cross-provider BNDispatch.Queue handles"
)]
unsafe extern "C" fn queue_vtable_retain(payload: *const c_void) -> *mut c_void {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let typed = payload.cast::<QueuePayload>();
        if typed.is_null() || !typed.is_aligned() {
            return std::ptr::null_mut();
        }
        // SAFETY: `typed` is the live `QueuePayload` registered in this binary.
        let entry = unsafe { &*typed };
        Arc::into_raw(Arc::clone(&entry.queue))
            .cast_mut()
            .cast::<c_void>()
    }))
    .unwrap_or(std::ptr::null_mut())
}

#[allow(
    unsafe_code,
    reason = "C ABI vtable release for cross-provider BNDispatch.Queue handles"
)]
unsafe extern "C" fn queue_vtable_release(queue_ref: *mut c_void) {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let typed = queue_ref.cast::<Queue>();
        if typed.is_null() || !typed.is_aligned() {
            return;
        }
        // SAFETY: `queue_ref` came from `Arc::into_raw` in `queue_vtable_retain`.
        drop(unsafe { Arc::from_raw(typed) });
    }))
    .unwrap_or_default();
}

#[allow(
    unsafe_code,
    reason = "C ABI vtable submit for cross-provider BNDispatch.Queue handles"
)]
unsafe extern "C" fn queue_vtable_submit(
    queue_ref: *mut c_void,
    // The vtable carries a task name; this queue has no use for one.
    _name: *const u8,
    _name_length: usize,
    user_data: *mut c_void,
    run: unsafe extern "C" fn(*mut c_void),
    cancel: unsafe extern "C" fn(*mut c_void),
) -> i32 {
    let guard = ForeignJobGuard {
        user_data,
        run,
        cancel,
        armed: true,
    };
    std::panic::catch_unwind(AssertUnwindSafe(move || {
        let typed = queue_ref.cast::<Queue>();
        if typed.is_null() || !typed.is_aligned() {
            return -1;
        }
        // SAFETY: `queue_ref` is a live retained `Arc<Queue>` reference.
        let queue = unsafe { &*typed };
        if queue.submit(move || guard.run_once()).is_ok() {
            0
        } else {
            -1
        }
    }))
    .unwrap_or(-1)
}

static QUEUE_VTABLE: SharedQueueVtable = SharedQueueVtable {
    retain: queue_vtable_retain,
    release: queue_vtable_release,
    submit: queue_vtable_submit,
};

/// Destructor the host ARC invokes when the last `BNDispatch.Queue` handle ends.
#[allow(
    unsafe_code,
    unreachable_pub,
    reason = "C ABI exported symbol reached by symbol name"
)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_destroy(payload: *mut c_void) {
    std::panic::catch_unwind(|| {
        destroy_arc_payload::<QueuePayload>(payload);
    })
    .unwrap_or_default();
}

define_immutable_arc_class!(
    TicketHandle(Arc<Ticket>),
    c"BNDispatch.Ticket",
    bn_dispatch_ticket_destroy
);

/// Records `failure` of `operation`, a member of this module.
pub(crate) fn failed(ctx: &bn_ctx, operation: &str, failure: &DispatchFailure) -> BNDispatchStatus {
    let _recorded = record_error(
        Some(ctx),
        failure.code(),
        operation,
        &failure.message(),
        &failure.cause(),
    );
    status_of(failure)
}

/// A failure of `AWAIT` itself: core owns it, not this module.
fn await_failed(ctx: &bn_ctx, failure: &DispatchFailure) -> BNDispatchStatus {
    let _recorded = record_forwarded_error(
        Some(ctx),
        AWAIT_DOMAIN,
        failure.code(),
        AWAIT_OPERATION,
        &failure.message(),
        &failure.cause(),
    );
    status_of(failure)
}

fn status_of(failure: &DispatchFailure) -> BNDispatchStatus {
    match failure {
        DispatchFailure::Timeout { .. } => BN_DISPATCH_TIMEOUT,
        DispatchFailure::Closed(_) => BN_DISPATCH_CLOSED,
        DispatchFailure::Cancelled => BN_DISPATCH_CANCELLED,
        DispatchFailure::Saturated { .. } => BN_DISPATCH_LIMIT,
        DispatchFailure::NoObject => BN_DISPATCH_INVALID_HANDLE,
        _ => BN_DISPATCH_ERROR,
    }
}

/// Runs `body` for one call of `operation` with a validated context and a
/// clear report.
#[allow(unsafe_code, reason = "C ABI: validates the caller's ctx")]
fn with_call(
    ctx: *const bn_ctx,
    body: impl FnOnce(&bn_ctx) -> BNDispatchStatus,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        let body = |ctx: Option<&bn_ctx>| {
            let Some(ctx) = ctx else {
                return BN_DISPATCH_ERROR;
            };
            clear_report(Some(ctx));
            body(ctx)
        };
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe { with_validated_ctx(ctx, body) }
    }))
}

/// Runs `body` on the object `resolve` finds. A handle that names none is a
/// failure with its reason, never an answer about a task.
fn with_object<T>(
    ctx: *const bn_ctx,
    operation: &str,
    resolve: impl FnOnce(&bn_ctx) -> Option<Arc<T>>,
    body: impl FnOnce(&bn_ctx, &Arc<T>) -> BNDispatchStatus,
) -> BNDispatchStatus {
    with_call(ctx, |ctx| match resolve(ctx) {
        Some(object) => body(ctx, &object),
        None => failed(ctx, operation, &DispatchFailure::NoObject),
    })
}

/// [`with_object`] for the classes whose payload is one shared object.
pub(crate) fn with_handle<H: ImmutableArcClass, T>(
    ctx: *const bn_ctx,
    operation: &str,
    handle: BNDispatchHandle,
    object: impl FnOnce(&H) -> &Arc<T>,
    body: impl FnOnce(&bn_ctx, &Arc<T>) -> BNDispatchStatus,
) -> BNDispatchStatus {
    let resolve = |ctx: &bn_ctx| {
        with_immutable_arc::<H, _, _>(ctx, handle, || (), |held| Ok(Arc::clone(object(held)))).ok()
    };
    with_object(ctx, operation, resolve, body)
}

fn with_ticket(
    ctx: *const bn_ctx,
    operation: &str,
    ticket: BNDispatchHandle,
    body: impl FnOnce(&bn_ctx, &Arc<Ticket>) -> BNDispatchStatus,
) -> BNDispatchStatus {
    with_handle::<TicketHandle, _>(ctx, operation, ticket, |held| &held.0, body)
}

fn with_queue(
    ctx: *const bn_ctx,
    operation: &str,
    queue: BNDispatchHandle,
    body: impl FnOnce(&bn_ctx, &Arc<Queue>) -> BNDispatchStatus,
) -> BNDispatchStatus {
    let resolve = |ctx: &bn_ctx| {
        resolve_arc_ref::<QueuePayload>(ctx, queue, DISPATCH_QUEUE_ARC_CLASS)
            .map(|payload| Arc::clone(&payload.queue))
    };
    with_object(ctx, operation, resolve, body)
}

/// Makes an object and gives its handle through `out`.
#[allow(unsafe_code, reason = "C ABI: validates the handle out-slot")]
pub(crate) fn create(
    ctx: *const bn_ctx,
    operation: &str,
    out: *mut BNDispatchHandle,
    register: impl FnOnce(&bn_ctx) -> Result<Option<BNDispatchHandle>, DispatchFailure>,
) -> BNDispatchStatus {
    // SAFETY: `out` is validated for non-null and alignment before writing.
    if !unsafe { write_handle_out(out, 0) } {
        return BN_DISPATCH_ERROR;
    }
    with_call(ctx, |ctx| match register(ctx) {
        Ok(Some(handle)) => {
            // SAFETY: `out` was validated above and remains writable.
            let _written = unsafe { write_handle_out(out, handle) };
            BN_DISPATCH_OK
        }
        Ok(None) => failed(
            ctx,
            operation,
            &DispatchFailure::Unavailable(txt::MSG_THE_HOST_CANNOT_HOLD_ANOTHER_OBJECT),
        ),
        Err(failure) => failed(ctx, operation, &failure),
    })
}

fn new_queue(
    ctx: *const bn_ctx,
    operation: &str,
    workers: Result<usize, DispatchFailure>,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(ctx, operation, out_queue, |ctx| {
        let workers = i128::try_from(workers?).unwrap_or(i128::MAX);
        let payload = QueuePayload {
            header: SharedQueueHeader::new(&QUEUE_VTABLE),
            queue: Arc::new(Queue::new(workers)?),
        };
        Ok(register_arc_payload(
            ctx,
            DISPATCH_QUEUE_ARC_CLASS,
            payload,
            bn_dispatch_queue_destroy,
        ))
    })
}

/// `Queue.Concurrent(workers)`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_concurrent(
    ctx: *const bn_ctx,
    workers: i32,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    new_queue(
        ctx,
        "BNDispatch.Queue.Concurrent",
        crate::dispatch_sync::worker_count(i128::from(workers)),
        out_queue,
    )
}

/// `Queue.Serial()`: one worker.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_serial(
    ctx: *const bn_ctx,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    new_queue(ctx, txt::OP_QUEUE_SERIAL, Ok(1), out_queue)
}

/// `Queue.Auto()`: one worker per available processor.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_auto(
    ctx: *const bn_ctx,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    new_queue(
        ctx,
        "BNDispatch.Queue.Auto",
        crate::dispatch_sync::auto_worker_count(),
        out_queue,
    )
}

struct ContextDropGuard {
    context: *mut c_void,
    drop_fn: BnCallbackDropFn,
}

#[allow(
    unsafe_code,
    reason = "context and drop_fn are transferred to the worker closure so it owns them until drop"
)]
// SAFETY: `context` and `drop_fn` are transferred to the worker closure so it owns them until drop.
unsafe impl Send for ContextDropGuard {}

impl Drop for ContextDropGuard {
    fn drop(&mut self) {
        if let Some(drop_fn) = self.drop_fn {
            drop_fn(self.context);
        }
    }
}

/// `queue.Async(Fn, args…)`: submits a task and gives its ticket.
#[allow(
    unsafe_code,
    reason = "C ABI export: reads the validated argument array"
)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_async(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
    task: Option<BNDispatchTaskFn>,
    context: *mut c_void,
    drop_context: BnCallbackDropFn,
    arguments: *const BNValue,
    argument_count: u32,
    out_ticket: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    const OPERATION: &str = "BNDispatch.Queue.Async";
    let guard = ContextDropGuard {
        context,
        drop_fn: drop_context,
    };
    let Some(task) = task else {
        return BN_DISPATCH_ERROR;
    };
    if argument_count > 0 && (arguments.is_null() || !arguments.is_aligned()) {
        return BN_DISPATCH_ERROR;
    }
    with_queue(ctx, OPERATION, queue, |ctx, queue| {
        let given: &[BNValue] = if argument_count == 0 {
            &[]
        } else {
            // SAFETY: `arguments` is non-null, aligned, and holds `argument_count` values for this call.
            unsafe { std::slice::from_raw_parts(arguments, argument_count as usize) }
        };
        create(ctx, OPERATION, out_ticket, |ctx| {
            let arguments = Arguments::copy_of(ctx, given).ok_or(DispatchFailure::Unavailable(
                txt::MSG_A_STRING_ARGUMENT_CANNOT_BE_COPIED,
            ))?;
            let strings = StringRelease::of(ctx);
            let outcome = Arc::new(Outcome::default());
            let task_outcome = Arc::clone(&outcome);
            let core = queue.submit(move || {
                let guard = guard;
                // Taken whole: the strings end after the task.
                let arguments = arguments;
                let values = arguments.as_slice();
                let mut result = BNValue::null();
                let mut error = BNDispatchError::empty();
                let status = task(
                    guard.context,
                    values.as_ptr(),
                    u32::try_from(values.len()).unwrap_or(u32::MAX),
                    &raw mut result,
                    &raw mut error,
                );
                task_outcome.store(status, &result, &error, strings);
            })?;
            Ok(publish_immutable_arc(
                ctx,
                TicketHandle(Arc::new(Ticket { core, outcome })),
            ))
        })
    })
}

/// `AWAIT ticket(timeoutMs)`: writes the worker's result through `out_result`,
/// or records the failure on `ctx`. A null `out_result` discards the result.
/// `out_error` is the slot of the host's `AWAIT` shape; the failure travels in
/// the report, so it stays as the caller left it.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_await(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    timeout_ms: i64,
    out_result: *mut BNValue,
    _out_error: *mut BNDispatchError,
) -> BNDispatchStatus {
    with_ticket(ctx, AWAIT_OPERATION, ticket, |ctx, ticket| {
        let awaited = ticket.core.wait(i128::from(timeout_ms)).and_then(|()| {
            if is_valid_out_ptr(out_result) {
                ticket.outcome.value_for(ctx).map(Some)
            } else {
                ticket.outcome.completion().map(|()| None)
            }
        });
        match awaited {
            Ok(Some(value)) => {
                // SAFETY: `out_result` was checked non-null and aligned.
                unsafe { *out_result = value };
                BN_DISPATCH_OK
            }
            Ok(None) => BN_DISPATCH_OK,
            Err(failure) => await_failed(ctx, &failure),
        }
    })
}

/// `ticket.Wait(timeoutMs)`: the completion of the task, without its result.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_wait(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    const OPERATION: &str = "BNDispatch.Ticket.Wait";
    with_ticket(ctx, OPERATION, ticket, |ctx, ticket| {
        let waited = ticket.core.wait(i128::from(timeout_ms));
        status(
            ctx,
            OPERATION,
            waited.and_then(|()| ticket.outcome.completion()),
        )
    })
}

/// `ticket.Close()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_close(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> BNDispatchStatus {
    with_ticket(ctx, txt::OP_TICKET_CLOSE, ticket, |_ctx, ticket| {
        ticket.close();
        BN_DISPATCH_OK
    })
}

/// `ticket.Cancel()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_cancel(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    out_cancelled: *mut i32,
) -> BNDispatchStatus {
    const OPERATION: &str = "BNDispatch.Ticket.Cancel";
    // SAFETY: `out_cancelled` is validated for non-null and alignment before writing.
    if unsafe { write_out_slot(out_cancelled, 0) } != BN_OK {
        return BN_DISPATCH_ERROR;
    }
    with_ticket(ctx, OPERATION, ticket, |ctx, ticket| {
        match ticket.core.cancel() {
            Ok(cancelled) => {
                // SAFETY: `out_cancelled` was validated above and remains writable.
                unsafe { write_out_slot(out_cancelled, i32::from(cancelled)) }
            }
            Err(failure) => failed(ctx, OPERATION, &failure),
        }
    })
}

/// `ticket.Status()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_status(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    out_status: *mut i64,
) -> BNDispatchStatus {
    // SAFETY: `out_status` is validated for non-null and alignment before writing.
    if unsafe { write_out_slot(out_status, 0) } != BN_OK {
        return BN_DISPATCH_ERROR;
    }
    with_ticket(ctx, txt::OP_TICKET_STATUS, ticket, |_ctx, ticket| {
        let status = match ticket.core.status() {
            bn_core_dispatch::COMPLETED if ticket.outcome.has_failed() => bn_core_dispatch::FAILED,
            status => status,
        };
        // SAFETY: `out_status` was validated above and remains writable.
        unsafe { write_out_slot(out_status, i64::from(status)) }
    })
}

/// `ticket.IsDone()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_is_done(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    out_done: *mut i32,
) -> BNDispatchStatus {
    // SAFETY: `out_done` is validated for non-null and alignment before writing.
    if unsafe { write_out_slot(out_done, 0) } != BN_OK {
        return BN_DISPATCH_ERROR;
    }
    with_ticket(ctx, txt::OP_TICKET_IS_DONE, ticket, |_ctx, ticket| {
        // SAFETY: `out_done` was validated above and remains writable.
        unsafe { write_out_slot(out_done, i32::from(ticket.core.is_done())) }
    })
}

/// `ticket.Error()`: the `Error` the worker returned, whole, or `NA`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_error(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> BNDispatchStatus {
    with_ticket(ctx, "BNDispatch.Ticket.Error", ticket, |ctx, ticket| {
        let Some(error) = ticket.outcome.worker_error() else {
            return BN_DISPATCH_OK;
        };
        let _recorded = record_forwarded_error(
            Some(ctx),
            &error.domain,
            error.code,
            &error.operation,
            &error.message,
            &error.cause,
        );
        BN_DISPATCH_ERROR
    })
}

/// `queue.Close(timeoutMs)`: cancels pending tickets, then waits for running ones.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_close(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    const OPERATION: &str = "BNDispatch.Queue.Close";
    with_queue(ctx, OPERATION, queue, |ctx, queue| {
        status(ctx, OPERATION, queue.close(i128::from(timeout_ms)))
    })
}

/// `queue.Join(timeoutMs)`: waits until every ticket is done.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_join(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    const OPERATION: &str = "BNDispatch.Queue.Join";
    with_queue(ctx, OPERATION, queue, |ctx, queue| {
        status(ctx, OPERATION, queue.join(i128::from(timeout_ms)))
    })
}

/// The status of a member whose success has no value.
pub(crate) fn status(
    ctx: &bn_ctx,
    operation: &str,
    outcome: Result<(), DispatchFailure>,
) -> BNDispatchStatus {
    match outcome {
        Ok(()) => BN_DISPATCH_OK,
        Err(failure) => failed(ctx, operation, &failure),
    }
}
