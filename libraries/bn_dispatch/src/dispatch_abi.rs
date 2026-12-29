// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI of `BNDispatch.Queue` and `BNDispatch.Ticket` on Basic Next
//! ABI 0 (`binding 2`), whose members enter through the shared forms of
//! `bn_provider_abi::member`.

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
use bn_provider_abi::host::{
    DIAG_LIBRARY_CONTRACT_BROKEN, StringRelease, destroy_arc_payload, is_valid_out_ptr,
    record_error, record_forwarded_error, record_stop, register_arc_payload, resolve_arc_ref,
};
use bn_provider_abi::member::MemberFailure;
use bn_provider_abi::shared_queue::{
    DISPATCH_QUEUE_ARC_CLASS, SharedQueueHeader, SharedQueueVtable,
};
use bn_provider_abi::{
    define_immutable_arc_class, member, stop_member, void_member, void_stop_member,
};

use bn_core_dispatch::Queue;

use crate::dispatch_error::DispatchFailure;
use crate::task_outcome_abi::{Arguments, Outcome, WorkerError};

pub type BNDispatchHandle = u64;
type BNDispatchStatus = i32;

const BN_DISPATCH_ERROR: BNDispatchStatus = 1;
const BN_DISPATCH_TIMEOUT: BNDispatchStatus = 2;
const BN_DISPATCH_CANCELLED: BNDispatchStatus = 3;
const BN_DISPATCH_CLOSED: BNDispatchStatus = 4;
const BN_DISPATCH_INVALID_HANDLE: BNDispatchStatus = 5;
const BN_DISPATCH_LIMIT: BNDispatchStatus = 6;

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

/// What the body of a member yields.
pub(crate) type Done<T> = Result<T, Fail>;

/// How a member of this module fails.
pub(crate) enum Fail {
    /// A failure of the member itself.
    Member(DispatchFailure),
    /// A failure of `AWAIT`: core owns it, not this module.
    Await(DispatchFailure),
    /// The `Error` the worker returned, handed over whole.
    Worker(WorkerError),
}

impl From<DispatchFailure> for Fail {
    fn from(failure: DispatchFailure) -> Self {
        Self::Member(failure)
    }
}

impl MemberFailure for Fail {
    fn no_context() -> Self {
        Self::Member(DispatchFailure::NoObject)
    }

    fn report(self, ctx: Option<&bn_ctx>, operation: &str) -> i32 {
        match self {
            Self::Member(failure) => {
                let (message, cause) = (failure.message(), failure.cause());
                let _recorded = record_error(ctx, failure.code(), operation, &message, &cause);
                status_of(&failure)
            }
            Self::Await(failure) => {
                let _recorded = record_forwarded_error(
                    ctx,
                    AWAIT_DOMAIN,
                    failure.code(),
                    AWAIT_OPERATION,
                    &failure.message(),
                    &failure.cause(),
                );
                status_of(&failure)
            }
            Self::Worker(error) => {
                let _recorded = record_forwarded_error(
                    ctx,
                    &error.domain,
                    error.code,
                    &error.operation,
                    &error.message,
                    &error.cause,
                );
                BN_DISPATCH_ERROR
            }
        }
    }

    fn stop(self, ctx: Option<&bn_ctx>) -> i32 {
        record_stop(ctx, DIAG_LIBRARY_CONTRACT_BROKEN)
    }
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

/// The shared object of `handle`. A handle that names none is a failure with
/// its reason, never an answer about a task.
pub(crate) fn object<H: ImmutableArcClass, T>(
    ctx: &bn_ctx,
    handle: BNDispatchHandle,
    held: impl FnOnce(&H) -> &Arc<T>,
) -> Result<Arc<T>, DispatchFailure> {
    with_immutable_arc::<H, _, _>(
        ctx,
        handle,
        || DispatchFailure::NoObject,
        |payload| Ok(Arc::clone(held(payload))),
    )
}

fn ticket(ctx: &bn_ctx, handle: BNDispatchHandle) -> Result<Arc<Ticket>, DispatchFailure> {
    object(ctx, handle, |held: &TicketHandle| &held.0)
}

fn queue(ctx: &bn_ctx, handle: BNDispatchHandle) -> Result<Arc<Queue>, DispatchFailure> {
    resolve_arc_ref::<QueuePayload>(ctx, handle, DISPATCH_QUEUE_ARC_CLASS)
        .map(|payload| Arc::clone(&payload.queue))
        .ok_or(DispatchFailure::NoObject)
}

/// The handle the host gave, or the failure of a host that holds no more.
fn registered(handle: Option<BNDispatchHandle>) -> Done<BNDispatchHandle> {
    let full = DispatchFailure::Unavailable(txt::MSG_THE_HOST_CANNOT_HOLD_ANOTHER_OBJECT);
    Ok(handle.ok_or(full)?)
}

/// Registers `payload` with the host and gives its handle.
pub(crate) fn publish<H: ImmutableArcClass>(ctx: &bn_ctx, payload: H) -> Done<BNDispatchHandle> {
    registered(publish_immutable_arc(ctx, payload))
}

fn new_queue(ctx: &bn_ctx, workers: usize) -> Done<BNDispatchHandle> {
    let workers = i128::try_from(workers).unwrap_or(i128::MAX);
    let payload = QueuePayload {
        header: SharedQueueHeader::new(&QUEUE_VTABLE),
        queue: Arc::new(Queue::new(workers)?),
    };
    registered(register_arc_payload(
        ctx,
        DISPATCH_QUEUE_ARC_CLASS,
        payload,
        bn_dispatch_queue_destroy,
    ))
}

member!(
    bn_dispatch_queue_concurrent(workers: i32) -> u64,
    "BNDispatch.Queue.Concurrent",
    |ctx| new_queue(ctx, crate::dispatch_sync::worker_count(i128::from(workers))?)
);

// `Queue.Serial()`: one worker.
member!(bn_dispatch_queue_serial() -> u64, txt::OP_QUEUE_SERIAL, |ctx| new_queue(ctx, 1));

// `Queue.Auto()`: one worker per available processor.
member!(bn_dispatch_queue_auto() -> u64, "BNDispatch.Queue.Auto", |ctx| {
    new_queue(ctx, crate::dispatch_sync::auto_worker_count()?)
});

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

/// The argument array of an `Async` call.
#[derive(Clone, Copy)]
struct Given {
    values: *const BNValue,
    count: u32,
}

/// Submits `task` with its own copy of the arguments and gives its ticket.
#[allow(unsafe_code, reason = "C ABI: reads the validated argument array")]
fn submit(
    ctx: &bn_ctx,
    queue: &Queue,
    task: BNDispatchTaskFn,
    guard: ContextDropGuard,
    given: Given,
) -> Done<BNDispatchHandle> {
    let given: &[BNValue] = if given.count == 0 {
        &[]
    } else {
        // SAFETY: the caller checked that `values` is non-null and aligned; it
        // holds `count` values for this call.
        unsafe { std::slice::from_raw_parts(given.values, given.count as usize) }
    };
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
    publish(ctx, TicketHandle(Arc::new(Ticket { core, outcome })))
}

// `queue.Async(Fn, args…)`: submits a task and gives its ticket.
member!(
    bn_dispatch_queue_async(
        handle: u64,
        task: Option<BNDispatchTaskFn>,
        context: *mut c_void,
        drop_context: BnCallbackDropFn,
        arguments: *const BNValue,
        argument_count: u32
    ) -> u64,
    "BNDispatch.Queue.Async",
    |ctx| {
        let guard = ContextDropGuard {
            context,
            drop_fn: drop_context,
        };
        let unusable = argument_count > 0 && (arguments.is_null() || !arguments.is_aligned());
        let task = task
            .filter(|_| !unusable)
            .ok_or(DispatchFailure::NoObject)?;
        let given = Given {
            values: arguments,
            count: argument_count,
        };
        submit(ctx, &*queue(ctx, handle)?, task, guard, given)
    }
);

// `AWAIT(ticket, timeoutMs)`: writes the worker's result through `out_result`,
// or records the failure on `ctx`. A null `out_result` discards the result.
// `out_error` is the slot of the host's `AWAIT` shape; the failure travels in
// the report, so it stays as the caller left it.
void_member!(
    bn_dispatch_ticket_await(
        handle: u64,
        timeout_ms: i64,
        out_result: *mut BNValue,
        _out_error: *mut BNDispatchError
    ),
    AWAIT_OPERATION,
    |ctx| {
        let ticket = ticket(ctx, handle).map_err(Fail::Member)?;
        ticket.core.wait(i128::from(timeout_ms)).map_err(Fail::Await)?;
        if !is_valid_out_ptr(out_result) {
            return ticket.outcome.completion().map_err(Fail::Await);
        }
        let value = ticket.outcome.value_for(ctx).map_err(Fail::Await)?;
        // SAFETY: `out_result` was checked non-null and aligned; the host
        // makes it writable for this call.
        unsafe { *out_result = value };
        Ok(())
    }
);

// `ticket.Wait(timeoutMs)`: the completion of the task, without its result.
void_member!(
    bn_dispatch_ticket_wait(handle: u64, timeout_ms: i32),
    "BNDispatch.Ticket.Wait",
    |ctx| {
        let ticket = ticket(ctx, handle)?;
        ticket.core.wait(i128::from(timeout_ms))?;
        Ok(ticket.outcome.completion()?)
    }
);

void_stop_member!(bn_dispatch_ticket_close(handle: u64), |ctx| {
    ticket(ctx, handle)?.close();
    Ok(())
});

member!(bn_dispatch_ticket_cancel(handle: u64) -> i32, "BNDispatch.Ticket.Cancel", |ctx| {
    Ok(ticket(ctx, handle)?.core.cancel()?.into())
});

stop_member!(bn_dispatch_ticket_status(handle: u64) -> i64, |ctx| {
    let ticket = ticket(ctx, handle)?;
    let status = match ticket.core.status() {
        bn_core_dispatch::COMPLETED if ticket.outcome.has_failed() => bn_core_dispatch::FAILED,
        status => status,
    };
    Ok(status.into())
});

stop_member!(bn_dispatch_ticket_is_done(handle: u64) -> i32, |ctx| {
    Ok(ticket(ctx, handle)?.core.is_done().into())
});

// `ticket.Error()`: the `Error` the worker returned, whole, or `NA`.
void_member!(bn_dispatch_ticket_error(handle: u64), "BNDispatch.Ticket.Error", |ctx| {
    let error = ticket(ctx, handle)?.outcome.worker_error();
    error.map_or(Ok(()), |error| Err(Fail::Worker(error)))
});

// `queue.Close(timeoutMs)`: cancels pending tickets, then waits for running ones.
void_member!(
    bn_dispatch_queue_close(handle: u64, timeout_ms: i32),
    "BNDispatch.Queue.Close",
    |ctx| Ok(queue(ctx, handle)?.close(i128::from(timeout_ms))?)
);

// `queue.Join(timeoutMs)`: waits until every ticket is done.
void_member!(
    bn_dispatch_queue_join(handle: u64, timeout_ms: i32),
    "BNDispatch.Queue.Join",
    |ctx| Ok(queue(ctx, handle)?.join(i128::from(timeout_ms))?)
);
