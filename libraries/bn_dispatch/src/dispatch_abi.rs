// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI of `BNDispatch.Queue` and `BNDispatch.Ticket` on Basic Next
//! ABI 0 (`binding 2`), using `bn_provider_abi::arc` and `bn_provider_abi::host`.

use std::ffi::{c_char, c_void};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub use bn_provider_abi::abi_types::{
    BN_OK, BnCallbackBytes as BNValueBytes, BnCallbackDropFn, BnCallbackError as BNDispatchError,
    BnCallbackFn as BNDispatchTaskFn, BnCallbackPayload as BNValuePayload,
    BnCallbackValue as BNValue, BnCallbackValueKind as BNValueKind, bn_ctx,
};
use bn_provider_abi::arc::{publish_immutable_arc, with_immutable_arc};
use bn_provider_abi::define_immutable_arc_class;
use bn_provider_abi::host::{
    clear_report, destroy_arc_payload, guarded, is_valid_out_ptr, record_error,
    register_arc_payload, release_host_string, resolve_arc_ref, with_validated_ctx,
    write_handle_out, write_out_slot,
};
use bn_provider_abi::shared_queue::{
    DISPATCH_QUEUE_ARC_CLASS, SharedQueueHeader, SharedQueueVtable,
};

use crate::dispatch_error::DispatchFailure;

pub type BNDispatchHandle = u64;
pub(crate) type BNDispatchStatus = i32;

pub(crate) const BN_DISPATCH_OK: BNDispatchStatus = 0;
pub(crate) const BN_DISPATCH_ERROR: BNDispatchStatus = 1;
pub(crate) const BN_DISPATCH_TIMEOUT: BNDispatchStatus = 2;
pub(crate) const BN_DISPATCH_CANCELLED: BNDispatchStatus = 3;
pub(crate) const BN_DISPATCH_CLOSED: BNDispatchStatus = 4;
pub(crate) const BN_DISPATCH_INVALID_HANDLE: BNDispatchStatus = 5;
pub(crate) const BN_DISPATCH_LIMIT: BNDispatchStatus = 6;

const MAX_TASK_ERROR_MESSAGE_BYTES: usize = 4095;

struct SendValue(BNValue);
#[allow(
    unsafe_code,
    reason = "BNValue is copied into the task before the worker runs; handle payloads are owned for that task"
)]
// SAFETY: `BNValue` is copied into the task before the worker runs; its pointer fields are handles owned for that task.
unsafe impl Send for SendValue {}

struct SendError(BNDispatchError);
#[allow(
    unsafe_code,
    reason = "BNDispatchError message pointers are owned C-strings allocated for this task outcome"
)]
// SAFETY: `BNDispatchError` message pointers are owned C-strings allocated for this task outcome.
unsafe impl Send for SendError {}

struct Outcome {
    result: Mutex<SendValue>,
    error: Mutex<SendError>,
    stopped: std::sync::atomic::AtomicBool,
}

struct Ticket {
    core: bn_core_dispatch::Ticket,
    outcome: Arc<Outcome>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.core.close();
    }
}

struct Queue {
    core: bn_core_dispatch::Queue,
}

impl Drop for Queue {
    fn drop(&mut self) {
        drop(self.core.close(0));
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
    name_ptr: *const u8,
    name_len: usize,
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
        let name = if name_len == 0 || name_ptr.is_null() {
            String::new()
        } else {
            // SAFETY: caller guarantees `name_ptr..name_ptr+name_len` is valid for this call.
            let bytes = unsafe { std::slice::from_raw_parts(name_ptr, name_len) };
            String::from_utf8_lossy(bytes).into_owned()
        };
        if queue
            .core
            .submit_with(name, move |_ticket| {
                guard.run_once();
            })
            .is_ok()
        {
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

pub(crate) fn next_handle() -> BNDispatchHandle {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn failed(ctx: &bn_ctx, operation: &str, failure: &DispatchFailure) -> BNDispatchStatus {
    let _recorded = record_error(
        Some(ctx),
        failure.code(),
        operation,
        &failure.message(),
        &failure.cause(),
    );
    match failure {
        DispatchFailure::Timeout { .. } => BN_DISPATCH_TIMEOUT,
        DispatchFailure::Closed(_) => BN_DISPATCH_CLOSED,
        DispatchFailure::Cancelled => BN_DISPATCH_CANCELLED,
        DispatchFailure::Saturated { .. } => BN_DISPATCH_LIMIT,
        _ => BN_DISPATCH_ERROR,
    }
}

#[allow(
    unsafe_code,
    reason = "reads a bounded NUL-terminated C error message written by a task callback"
)]
fn read_task_error_message(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut bytes = Vec::new();
    for offset in 0..MAX_TASK_ERROR_MESSAGE_BYTES {
        // SAFETY: caller provides a NUL-terminated C string; we stop at NUL or MAX_TASK_ERROR_MESSAGE_BYTES.
        let byte_ptr = unsafe { ptr.add(offset) };
        // SAFETY: `byte_ptr` points within the NUL-terminated C string.
        let ch = unsafe { *byte_ptr }.cast_unsigned();
        if ch == 0 {
            break;
        }
        bytes.push(ch);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn resolve_queue(ctx: &bn_ctx, handle: BNDispatchHandle) -> Option<Arc<Queue>> {
    resolve_arc_ref::<QueuePayload>(ctx, handle, DISPATCH_QUEUE_ARC_CLASS)
        .map(|payload| Arc::clone(&payload.queue))
}

fn resolve_ticket(ctx: &bn_ctx, handle: BNDispatchHandle) -> Option<Arc<Ticket>> {
    with_immutable_arc::<TicketHandle, _, _>(ctx, handle, || (), |h| Ok(Arc::clone(&h.0))).ok()
}

#[allow(
    unsafe_code,
    reason = "C ABI: validates caller ctx and handle out-slot"
)]
fn new_queue(
    ctx: *const bn_ctx,
    operation: &str,
    workers: Result<usize, DispatchFailure>,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `out_queue` is validated for non-null and alignment before writing.
        if !unsafe { write_handle_out(out_queue, 0) } {
            return BN_DISPATCH_ERROR;
        }
        let body = |ctx: Option<&bn_ctx>| {
            let Some(ctx) = ctx else {
                return BN_DISPATCH_ERROR;
            };
            clear_report(Some(ctx));
            let workers = match workers {
                Ok(w) => w,
                Err(failure) => return failed(ctx, operation, &failure),
            };
            let queue_id = next_handle();
            let core_queue = match bn_core_dispatch::Queue::new(
                i128::try_from(workers).unwrap_or(1),
                queue_id,
            ) {
                Ok(queue) => queue,
                Err(failure) => return failed(ctx, operation, &failure),
            };
            let payload = QueuePayload {
                header: SharedQueueHeader::new(&QUEUE_VTABLE),
                queue: Arc::new(Queue { core: core_queue }),
            };
            let Some(handle) = register_arc_payload(
                ctx,
                DISPATCH_QUEUE_ARC_CLASS,
                payload,
                bn_dispatch_queue_destroy,
            ) else {
                return BN_DISPATCH_ERROR;
            };
            // SAFETY: `out_queue` was validated above and remains writable.
            let _written = unsafe { write_handle_out(out_queue, handle) };
            BN_DISPATCH_OK
        };
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe { with_validated_ctx(ctx, body) }
    }))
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
    new_queue(ctx, "BNDispatch.Queue.Serial", Ok(1), out_queue)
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

/// `Queue.Async(work)`: submits a task callback to `queue` and returns a `Ticket` handle.
#[allow(
    unsafe_code,
    clippy::too_many_lines,
    reason = "C ABI export: submits a task callback with full pointer validation"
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
    guarded(AssertUnwindSafe(|| {
        let guard = ContextDropGuard {
            context,
            drop_fn: drop_context,
        };
        // SAFETY: `out_ticket` is validated for non-null and alignment before writing.
        if !unsafe { write_handle_out(out_ticket, 0) } {
            return BN_DISPATCH_ERROR;
        }
        let Some(task) = task else {
            return BN_DISPATCH_ERROR;
        };
        if argument_count > 0 && (arguments.is_null() || !arguments.is_aligned()) {
            return BN_DISPATCH_ERROR;
        }
        let body = |ctx: Option<&bn_ctx>| {
            let Some(ctx) = ctx else {
                return BN_DISPATCH_ERROR;
            };
            clear_report(Some(ctx));
            let Some(queue_ref) = resolve_queue(ctx, queue) else {
                return BN_DISPATCH_INVALID_HANDLE;
            };
            if queue_ref.core.is_closed() {
                return failed(
                    ctx,
                    "BNDispatch.Queue.Async",
                    &DispatchFailure::Closed("queue"),
                );
            }
            let args: Vec<SendValue> = if argument_count == 0 {
                Vec::new()
            } else {
                // SAFETY: `arguments` is non-null, aligned, and holds `argument_count` values for this call.
                unsafe { std::slice::from_raw_parts(arguments, argument_count as usize) }
                    .iter()
                    .copied()
                    .map(SendValue)
                    .collect()
            };
            let ticket_handle = next_handle();
            let outcome = Arc::new(Outcome {
                result: Mutex::new(SendValue(BNValue::null())),
                error: Mutex::new(SendError(BNDispatchError::empty())),
                stopped: std::sync::atomic::AtomicBool::new(false),
            });
            let task_outcome = Arc::clone(&outcome);
            let submit_res =
                queue_ref
                    .core
                    .submit_with(format!("task_{ticket_handle}"), move |core_ticket| {
                        let context_guard = guard;
                        if core_ticket.status() == bn_core_dispatch::CANCELLED {
                            task_outcome
                                .error
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .0
                                .code = BN_DISPATCH_CANCELLED.cast_unsigned();
                            return;
                        }
                        let mut result = BNValue::null();
                        let mut error = BNDispatchError::empty();
                        let status = task(
                            context_guard.context,
                            args.as_ptr().cast::<BNValue>(),
                            u32::try_from(args.len()).unwrap_or(u32::MAX),
                            &raw mut result,
                            &raw mut error,
                        );
                        crate::dispatch_sync_abi::unlock_held_mutexes_for_current_thread();
                        if core_ticket.status() != bn_core_dispatch::CANCELLED {
                            if status == bn_core_dispatch::codes::STOPPED.cast_unsigned() {
                                task_outcome.stopped.store(true, Ordering::Release);
                            }
                            *task_outcome
                                .result
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                                SendValue(result);
                            let mut err = task_outcome
                                .error
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            err.0 = error;
                            if status != 0 && err.0.code == 0 {
                                err.0.code = status;
                            }
                        }
                    });
            let core_ticket = match submit_res {
                Ok(t) => t,
                Err(failure) => return failed(ctx, "BNDispatch.Queue.Async", &failure),
            };
            let ticket_storage = TicketHandle(Arc::new(Ticket {
                core: core_ticket,
                outcome,
            }));
            let Some(handle) = publish_immutable_arc(ctx, ticket_storage) else {
                return BN_DISPATCH_ERROR;
            };
            // SAFETY: `out_ticket` was validated above and remains writable.
            let _written = unsafe { write_handle_out(out_ticket, handle) };
            BN_DISPATCH_OK
        };
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe { with_validated_ctx(ctx, body) }
    }))
}

/// `AWAIT ticket(timeoutMs)`: writes the worker's result through `out_result`,
/// or records the failure on `ctx`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_await(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    timeout_ms: i64,
    out_result: *mut BNValue,
    out_error: *mut BNDispatchError,
) -> BNDispatchStatus {
    const OPERATION: &str = "BNDispatch.Ticket.Wait";
    guarded(AssertUnwindSafe(|| {
        let body = |ctx: Option<&bn_ctx>| {
            let Some(ctx) = ctx else {
                return BN_DISPATCH_ERROR;
            };
            clear_report(Some(ctx));
            let Some(ticket_ref) = resolve_ticket(ctx, ticket) else {
                return BN_DISPATCH_INVALID_HANDLE;
            };
            if let Err(failure) = ticket_ref.core.wait(i128::from(timeout_ms)) {
                if matches!(failure, DispatchFailure::Cancelled) && is_valid_out_ptr(out_error) {
                    // SAFETY: `out_error` was checked non-null and aligned.
                    unsafe { (*out_error).code = BN_DISPATCH_CANCELLED.cast_unsigned() };
                }
                return failed(ctx, OPERATION, &failure);
            }
            let result = ticket_ref
                .outcome
                .result
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
            let writes_error_out = is_valid_out_ptr(out_error);
            let stopped = ticket_ref.outcome.stopped.load(Ordering::Acquire);
            let (error, message, to_release) = {
                let mut guard = ticket_ref
                    .outcome
                    .error
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let error = guard.0;
                let message = if error.code != 0 || stopped {
                    read_task_error_message(error.message)
                } else {
                    String::new()
                };
                let to_release = if (error.code != 0 || stopped)
                    && !writes_error_out
                    && !guard.0.message.is_null()
                {
                    let ptr = guard.0.message;
                    guard.0.message = std::ptr::null_mut();
                    ptr
                } else {
                    std::ptr::null_mut()
                };
                (error, message, to_release)
            };
            if is_valid_out_ptr(out_result) {
                // SAFETY: `out_result` was checked non-null and aligned.
                unsafe { *out_result = result };
            }
            if writes_error_out {
                // SAFETY: `out_error` was checked non-null and aligned.
                unsafe { *out_error = error };
            }
            if !to_release.is_null() {
                release_host_string(ctx, to_release);
            }
            if error.code == BN_DISPATCH_CANCELLED.cast_unsigned()
                || error.code == BN_DISPATCH_CLOSED.cast_unsigned()
            {
                return failed(ctx, OPERATION, &DispatchFailure::Cancelled);
            }
            if ticket_ref.outcome.stopped.load(Ordering::Acquire) {
                return failed(ctx, OPERATION, &DispatchFailure::Stopped { message });
            }
            if error.code != 0 {
                return failed(
                    ctx,
                    OPERATION,
                    &DispatchFailure::TaskFailed {
                        code: i64::from(error.code),
                        message,
                    },
                );
            }
            BN_DISPATCH_OK
        };
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe { with_validated_ctx(ctx, body) }
    }))
}

/// `ticket.Wait(timeoutMs)`: completion-only compatibility wrapper.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_wait(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    bn_dispatch_ticket_await(
        ctx,
        ticket,
        i64::from(timeout_ms),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    )
}

/// `ticket.Close()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_close(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe {
            with_validated_ctx(ctx, |ctx| {
                let Some(ctx) = ctx else {
                    return BN_DISPATCH_OK;
                };
                clear_report(Some(ctx));
                if let Some(ticket_ref) = resolve_ticket(ctx, ticket) {
                    ticket_ref.core.close();
                    let msg = {
                        let mut guard = ticket_ref
                            .outcome
                            .error
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let ptr = guard.0.message;
                        guard.0.message = std::ptr::null_mut();
                        ptr
                    };
                    if !msg.is_null() {
                        release_host_string(ctx, msg);
                    }
                }
                BN_DISPATCH_OK
            })
        }
    }))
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
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `out_cancelled` is validated for non-null and alignment before writing.
        if unsafe { write_out_slot(out_cancelled, 0) } != BN_OK {
            return BN_DISPATCH_ERROR;
        }
        let body = |ctx: Option<&bn_ctx>| {
            let Some(ctx) = ctx else {
                return BN_DISPATCH_ERROR;
            };
            clear_report(Some(ctx));
            let Some(ticket_ref) = resolve_ticket(ctx, ticket) else {
                return BN_DISPATCH_INVALID_HANDLE;
            };
            match ticket_ref.core.cancel() {
                Ok(cancelled) => {
                    if cancelled {
                        let mut err = ticket_ref
                            .outcome
                            .error
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        err.0.code = BN_DISPATCH_CANCELLED.cast_unsigned();
                    }
                    // SAFETY: `out_cancelled` was validated above and remains writable.
                    unsafe { write_out_slot(out_cancelled, i32::from(cancelled)) }
                }
                Err(failure) => failed(ctx, OPERATION, &failure),
            }
        };
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe { with_validated_ctx(ctx, body) }
    }))
}

/// `ticket.Id()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_id(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    out_id: *mut i64,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe {
            with_validated_ctx(ctx, |ctx| {
                if let Some(ctx) = ctx {
                    clear_report(Some(ctx));
                }
            });
        }
        // SAFETY: `out_id` is validated for non-null and alignment before writing.
        unsafe { write_out_slot(out_id, ticket.cast_signed()) }
    }))
}

/// `ticket.Status()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_status(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    out_status: *mut i64,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `out_status` is validated for non-null and alignment before writing.
        if unsafe { write_out_slot(out_status, i64::from(bn_core_dispatch::PENDING)) } != BN_OK {
            return BN_DISPATCH_ERROR;
        }
        let body = |ctx: Option<&bn_ctx>| {
            let Some(ctx) = ctx else {
                return BN_DISPATCH_OK;
            };
            clear_report(Some(ctx));
            let Some(ticket_ref) = resolve_ticket(ctx, ticket) else {
                return BN_DISPATCH_OK;
            };
            let mut status = ticket_ref.core.status();
            if status == bn_core_dispatch::COMPLETED {
                let err = ticket_ref
                    .outcome
                    .error
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if err.0.code != 0 {
                    status = bn_core_dispatch::FAILED;
                }
            }
            // SAFETY: `out_status` was validated above and remains writable.
            unsafe { write_out_slot(out_status, i64::from(status)) }
        };
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe { with_validated_ctx(ctx, body) }
    }))
}

/// `ticket.IsDone()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_is_done(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    out_done: *mut i32,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `out_done` is validated for non-null and alignment before writing.
        if unsafe { write_out_slot(out_done, 0) } != BN_OK {
            return BN_DISPATCH_ERROR;
        }
        let body = |ctx: Option<&bn_ctx>| {
            let Some(ctx) = ctx else {
                return BN_DISPATCH_OK;
            };
            clear_report(Some(ctx));
            let done = resolve_ticket(ctx, ticket).is_some_and(|t| t.core.is_done());
            // SAFETY: `out_done` was validated above and remains writable.
            unsafe { write_out_slot(out_done, i32::from(done)) }
        };
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe { with_validated_ctx(ctx, body) }
    }))
}

/// `ticket.Error()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_ticket_error(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe {
            with_validated_ctx(ctx, |ctx| {
                let Some(ctx) = ctx else {
                    return BN_DISPATCH_OK;
                };
                clear_report(Some(ctx));
                let Some(ticket_ref) = resolve_ticket(ctx, ticket) else {
                    return BN_DISPATCH_OK;
                };
                if ticket_ref.core.status() == bn_core_dispatch::CANCELLED {
                    let _ = failed(ctx, "BNDispatch.Ticket.Error", &DispatchFailure::Cancelled);
                    return BN_DISPATCH_ERROR;
                }
                let stopped = ticket_ref.outcome.stopped.load(Ordering::Acquire);
                let (error_code, message) = {
                    let guard = ticket_ref
                        .outcome
                        .error
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let msg = if stopped || guard.0.code != 0 {
                        read_task_error_message(guard.0.message)
                    } else {
                        String::new()
                    };
                    (guard.0.code, msg)
                };
                if stopped {
                    let _ = failed(
                        ctx,
                        "BNDispatch.Ticket.Error",
                        &DispatchFailure::Stopped { message },
                    );
                    return BN_DISPATCH_ERROR;
                }
                if error_code != 0 {
                    let failure = DispatchFailure::TaskFailed {
                        code: i64::from(error_code),
                        message,
                    };
                    let _ = failed(ctx, "BNDispatch.Ticket.Error", &failure);
                    return BN_DISPATCH_ERROR;
                }
                BN_DISPATCH_OK
            })
        }
    }))
}

/// `queue.Close(timeoutMs)`: cancels pending tickets, then waits for running ones.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_close(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe {
            with_validated_ctx(ctx, |ctx| {
                let Some(ctx) = ctx else {
                    return BN_DISPATCH_ERROR;
                };
                clear_report(Some(ctx));
                let Some(queue_ref) = resolve_queue(ctx, queue) else {
                    return BN_DISPATCH_INVALID_HANDLE;
                };
                match queue_ref.core.close(i128::from(timeout_ms)) {
                    Ok(()) => BN_DISPATCH_OK,
                    Err(failure) => failed(ctx, "BNDispatch.Queue.Close", &failure),
                }
            })
        }
    }))
}

/// `queue.Join(timeoutMs)`: waits until every ticket is done.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_queue_join(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe {
            with_validated_ctx(ctx, |ctx| {
                let Some(ctx) = ctx else {
                    return BN_DISPATCH_ERROR;
                };
                clear_report(Some(ctx));
                let Some(queue_ref) = resolve_queue(ctx, queue) else {
                    return BN_DISPATCH_INVALID_HANDLE;
                };
                match queue_ref.core.join(i128::from(timeout_ms)) {
                    Ok(()) => BN_DISPATCH_OK,
                    Err(failure) => failed(ctx, "BNDispatch.Queue.Join", &failure),
                }
            })
        }
    }))
}
