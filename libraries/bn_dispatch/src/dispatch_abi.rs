//! Stable C representation shared by compiled `BNDispatch` code and `bn_rt`.
#![allow(unsafe_code)]
#![allow(clippy::too_many_lines)]

use crate::dispatch_error::DispatchFailure;
use bn_abi::bn_ctx;
pub use bn_abi::callback::{
    BnCallbackBytes as BNValueBytes, BnCallbackDropFn, BnCallbackError as BNDispatchError,
    BnCallbackFn as BNDispatchTaskFn, BnCallbackPayload as BNValuePayload,
    BnCallbackValue as BNValue, BnCallbackValueKind as BNValueKind,
};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub type BNDispatchHandle = u64;
pub(crate) type BNDispatchStatus = i32;

pub(crate) const BN_DISPATCH_OK: BNDispatchStatus = 0;
pub(crate) const BN_DISPATCH_ERROR: BNDispatchStatus = 1;
pub(crate) const BN_DISPATCH_TIMEOUT: BNDispatchStatus = 2;
pub(crate) const BN_DISPATCH_CANCELLED: BNDispatchStatus = 3;
pub(crate) const BN_DISPATCH_CLOSED: BNDispatchStatus = 4;
pub(crate) const BN_DISPATCH_INVALID_HANDLE: BNDispatchStatus = 5;
pub(crate) const BN_DISPATCH_LIMIT: BNDispatchStatus = 6;
pub(crate) const BN_DISPATCH_POLICY_DENIED: BNDispatchStatus = 7;

struct SendValue(BNValue);
// SAFETY: `BNValue` is copied into the task before the worker runs; its pointer fields are handles owned for that task.
unsafe impl Send for SendValue {}

struct SendError(BNDispatchError);
// SAFETY: `BNDispatchError` message pointers are owned C-strings allocated for this task outcome.
unsafe impl Send for SendError {}

/// What a task left for `AWAIT`. Created before the task is submitted and
/// shared with it, so a task that finishes before `submit_with` returns
/// still records its result.
struct Outcome {
    result: Mutex<SendValue>,
    error: Mutex<SendError>,
}

struct Ticket {
    core: bn_core_dispatch::Ticket,
    outcome: Arc<Outcome>,
}

struct Queue {
    core: bn_core_dispatch::Queue,
    tickets: Mutex<Vec<BNDispatchHandle>>,
}

struct Registry {
    next: AtomicU64,
    queues: Mutex<HashMap<BNDispatchHandle, Arc<Queue>>>,
    tickets: Mutex<HashMap<BNDispatchHandle, Arc<Ticket>>>,
    closed_tickets: Mutex<std::collections::HashSet<BNDispatchHandle>>,
}

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| Registry {
        next: AtomicU64::new(1),
        queues: Mutex::new(HashMap::new()),
        tickets: Mutex::new(HashMap::new()),
        closed_tickets: Mutex::new(std::collections::HashSet::new()),
    })
}

pub(crate) fn next_handle() -> BNDispatchHandle {
    registry().next.fetch_add(1, Ordering::Relaxed)
}

/// Records `failure` of `operation` on `ctx`'s report and returns its
/// status (bndispatch.md "Errors").
fn failed(ctx: *const bn_ctx, operation: &str, failure: &DispatchFailure) -> BNDispatchStatus {
    let _ = bn_abi::report_failure(
        ctx,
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

/// `Queue.Serial()` and `Queue.Concurrent(workers)`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_queue_create(
    ctx: *const bn_ctx,
    workers: i64,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    match crate::dispatch_sync::worker_count(i128::from(workers)) {
        Ok(workers) => new_queue(ctx, workers, out_queue),
        Err(failure) => failed(ctx, "BNDispatch.Queue.Concurrent", &failure),
    }
}

/// `Queue.Serial()`: one worker.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_queue_create_serial(
    ctx: *const bn_ctx,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    new_queue(ctx, 1, out_queue)
}

/// `Queue.Auto()`: one worker per available processor.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_queue_create_auto(
    ctx: *const bn_ctx,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    match crate::dispatch_sync::auto_worker_count() {
        Ok(workers) => new_queue(ctx, workers, out_queue),
        Err(failure) => failed(ctx, "BNDispatch.Queue.Auto", &failure),
    }
}

fn new_queue(
    ctx: *const bn_ctx,
    workers: usize,
    out_queue: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    if !crate::policy::allows(crate::policy::POLICY_DISPATCH) {
        return BN_DISPATCH_POLICY_DENIED;
    }
    if out_queue.is_null() {
        return BN_DISPATCH_ERROR;
    }
    let handle = next_handle();
    let core_queue =
        match bn_core_dispatch::Queue::new(i128::try_from(workers).unwrap_or(1), handle) {
            Ok(queue) => queue,
            Err(failure) => return failed(ctx, "BNDispatch.Queue.Create", &failure),
        };
    registry()
        .queues
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(
            handle,
            Arc::new(Queue {
                core: core_queue,
                tickets: Mutex::new(Vec::new()),
            }),
        );
    #[allow(unsafe_code)]
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        *out_queue = handle;
    }
    BN_DISPATCH_OK
}

struct ContextDropGuard {
    context: *mut c_void,
    drop_fn: BnCallbackDropFn,
}

// SAFETY: `context` and `drop_fn` are transferred to the worker closure so it owns them until drop.
unsafe impl Send for ContextDropGuard {}

impl Drop for ContextDropGuard {
    fn drop(&mut self) {
        if let Some(drop_fn) = self.drop_fn {
            drop_fn(self.context);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_submit(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
    task: Option<BNDispatchTaskFn>,
    context: *mut c_void,
    drop_context: BnCallbackDropFn,
    arguments: *const BNValue,
    argument_count: u32,
    out_ticket: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    if !crate::policy::allows(crate::policy::POLICY_DISPATCH) {
        if let Some(drop_fn) = drop_context {
            drop_fn(context);
        }
        return BN_DISPATCH_POLICY_DENIED;
    }
    if out_ticket.is_null() || task.is_none() || (argument_count > 0 && arguments.is_null()) {
        if let Some(drop_fn) = drop_context {
            drop_fn(context);
        }
        return BN_DISPATCH_ERROR;
    }
    let queue_ref = registry()
        .queues
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&queue)
        .cloned();
    let Some(queue_ref) = queue_ref else {
        if let Some(drop_fn) = drop_context {
            drop_fn(context);
        }
        return BN_DISPATCH_INVALID_HANDLE;
    };
    if queue_ref.core.is_closed() {
        if let Some(drop_fn) = drop_context {
            drop_fn(context);
        }
        return failed(
            ctx,
            "BNDispatch.Queue.Async",
            &DispatchFailure::Closed("queue"),
        );
    }
    let args: Vec<SendValue> = if argument_count == 0 {
        Vec::new()
    } else {
        #[allow(unsafe_code)]
        // SAFETY: the pointer and the length describe a buffer the caller allocated and keeps alive for this call.
        unsafe {
            std::slice::from_raw_parts(arguments, argument_count as usize)
                .iter()
                .copied()
                .map(SendValue)
                .collect()
        }
    };
    let ticket_handle = next_handle();
    let Some(task) = task else {
        if let Some(drop_fn) = drop_context {
            drop_fn(context);
        }
        return BN_DISPATCH_ERROR;
    };
    let guard = ContextDropGuard {
        context,
        drop_fn: drop_context,
    };
    let outcome = Arc::new(Outcome {
        result: Mutex::new(SendValue(BNValue::null())),
        error: Mutex::new(SendError(BNDispatchError::empty())),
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
                // The task runs on a fresh module copy: its objects and
                // handle tables end when it returns (0.6.md, "Isolation and
                // conformance").
                let status = bn_core_copy::run(|| {
                    crate::arc_abi::run_in_fresh_core(|| {
                        task(
                            context_guard.context,
                            args.as_ptr().cast::<BNValue>(),
                            u32::try_from(args.len()).unwrap_or(u32::MAX),
                            &raw mut result,
                            &raw mut error,
                        )
                    })
                });
                crate::dispatch_sync_abi::unlock_held_mutexes_for_current_thread();
                if core_ticket.status() != bn_core_dispatch::CANCELLED {
                    *task_outcome
                        .result
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = SendValue(result);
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
    let ticket_storage = Arc::new(Ticket {
        core: core_ticket,
        outcome,
    });
    registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(ticket_handle, ticket_storage);
    queue_ref
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(ticket_handle);

    #[allow(unsafe_code)]
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe {
        *out_ticket = ticket_handle;
    }
    BN_DISPATCH_OK
}

/// `AWAIT ticket(timeoutMs)`: the worker's result through `out_result`, or
/// the recorded failure (bndispatch.md "Errors").
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_await(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    timeout_ms: i64,
    out_result: *mut BNValue,
    out_error: *mut BNDispatchError,
) -> BNDispatchStatus {
    const OPERATION: &str = "BNDispatch.Ticket.Wait";
    if !crate::policy::allows(crate::policy::POLICY_DISPATCH) {
        return BN_DISPATCH_POLICY_DENIED;
    }
    let ticket_ref = registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&ticket)
        .cloned();
    let Some(ticket_ref) = ticket_ref else {
        let closed = registry()
            .closed_tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&ticket);
        return if closed {
            failed(ctx, OPERATION, &DispatchFailure::Closed("ticket"))
        } else {
            BN_DISPATCH_INVALID_HANDLE
        };
    };
    if let Err(failure) = ticket_ref.core.wait(i128::from(timeout_ms)) {
        if matches!(failure, DispatchFailure::Cancelled) {
            #[allow(unsafe_code)]
            // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
            unsafe {
                if !out_error.is_null() {
                    (*out_error).code = BN_DISPATCH_CANCELLED.cast_unsigned();
                }
            }
        }
        return failed(ctx, OPERATION, &failure);
    }
    let result = ticket_ref
        .outcome
        .result
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .0;
    let error = ticket_ref
        .outcome
        .error
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .0;
    if !out_result.is_null() {
        // SAFETY: `out_result` is non-null (just checked) and the caller's writable slot.
        #[allow(unsafe_code)]
        unsafe {
            *out_result = result;
        }
    }
    if !out_error.is_null() {
        // SAFETY: `out_error` is non-null (just checked) and the caller's writable slot.
        #[allow(unsafe_code)]
        unsafe {
            *out_error = error;
        }
    }
    if error.code == BN_DISPATCH_CANCELLED.cast_unsigned()
        || error.code == BN_DISPATCH_CLOSED.cast_unsigned()
    {
        return failed(ctx, OPERATION, &DispatchFailure::Cancelled);
    }
    if error.code != 0 {
        let (code, message) =
            crate::error_abi::code_and_message(error.message, i64::from(error.code));
        return failed(
            ctx,
            OPERATION,
            &DispatchFailure::TaskFailed { code, message },
        );
    }
    BN_DISPATCH_OK
}

/// `ticket.Wait(timeoutMs)`: completion-only compatibility wrapper.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_wait(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    timeout_ms: i64,
) -> BNDispatchStatus {
    let mut result = BNValue::null();
    let mut error = BNDispatchError::empty();
    bn_rt_dispatch_await(ctx, ticket, timeout_ms, &raw mut result, &raw mut error)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_cancel(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> BNDispatchStatus {
    if !crate::policy::allows(crate::policy::POLICY_DISPATCH) {
        return BN_DISPATCH_POLICY_DENIED;
    }
    let ticket_ref = registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&ticket)
        .cloned();
    let Some(ticket_ref) = ticket_ref else {
        return BN_DISPATCH_INVALID_HANDLE;
    };
    if ticket_ref.core.is_done() {
        return BN_DISPATCH_CLOSED;
    }
    match ticket_ref.core.cancel() {
        Ok(true) => {
            let mut err = ticket_ref
                .outcome
                .error
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            err.0.code = BN_DISPATCH_CANCELLED.cast_unsigned();
            BN_DISPATCH_OK
        }
        Ok(false) => {
            // Already running or completed
            BN_DISPATCH_CLOSED
        }
        Err(failure) => failed(ctx, "BNDispatch.Ticket.Cancel", &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_retain(
    _ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> BNDispatchStatus {
    if ticket == 0 {
        return BN_DISPATCH_OK;
    }
    let tickets = registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if tickets.contains_key(&ticket) {
        BN_DISPATCH_OK
    } else {
        BN_DISPATCH_INVALID_HANDLE
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_release(
    _ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> BNDispatchStatus {
    let removed = registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&ticket);
    if let Some(t) = removed {
        t.core.close();
        registry()
            .closed_tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(ticket);
        BN_DISPATCH_OK
    } else if registry()
        .closed_tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(&ticket)
    {
        BN_DISPATCH_OK
    } else {
        BN_DISPATCH_INVALID_HANDLE
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_close(ctx: *const bn_ctx, ticket: BNDispatchHandle) {
    let _ = bn_rt_dispatch_ticket_release(ctx, ticket);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_cancel(
    ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
    out_cancelled: *mut i32,
) -> BNDispatchStatus {
    const OPERATION: &str = "BNDispatch.Ticket.Cancel";
    if !crate::policy::allows(crate::policy::POLICY_DISPATCH) {
        return BN_DISPATCH_POLICY_DENIED;
    }
    let ticket_ref = registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&ticket)
        .cloned();
    let Some(ticket_ref) = ticket_ref else {
        let closed = registry()
            .closed_tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&ticket);
        return if closed {
            failed(ctx, OPERATION, &DispatchFailure::Closed("ticket"))
        } else {
            BN_DISPATCH_INVALID_HANDLE
        };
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
            #[allow(unsafe_code)]
            // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
            unsafe {
                if !out_cancelled.is_null() {
                    *out_cancelled = i32::from(cancelled);
                }
            }
            BN_DISPATCH_OK
        }
        Err(failure) => failed(ctx, OPERATION, &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_id(_ctx: *const bn_ctx, ticket: BNDispatchHandle) -> i64 {
    ticket.cast_signed()
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_status(
    _ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> i32 {
    let ticket_ref = registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&ticket)
        .cloned();
    let Some(ticket_ref) = ticket_ref else {
        return if registry()
            .closed_tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&ticket)
        {
            bn_core_dispatch::COMPLETED
        } else {
            bn_core_dispatch::PENDING
        };
    };
    let status = ticket_ref.core.status();
    if status == bn_core_dispatch::COMPLETED {
        let err = ticket_ref
            .outcome
            .error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if err.0.code != 0 {
            return bn_core_dispatch::FAILED;
        }
    }
    status
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_is_done(
    _ctx: *const bn_ctx,
    ticket: BNDispatchHandle,
) -> i32 {
    let ticket_ref = registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&ticket)
        .cloned();
    let Some(ticket_ref) = ticket_ref else {
        return i32::from(
            registry()
                .closed_tickets
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(&ticket),
        );
    };
    i32::from(ticket_ref.core.is_done())
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_ticket_error(ctx: *const bn_ctx, ticket: BNDispatchHandle) -> i32 {
    let ticket_ref = registry()
        .tickets
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&ticket)
        .cloned();
    let Some(ticket_ref) = ticket_ref else {
        return 0;
    };
    if ticket_ref.core.status() == bn_core_dispatch::CANCELLED {
        let _ = failed(ctx, "BNDispatch.Ticket.Error", &DispatchFailure::Cancelled);
        return 1;
    }
    let error = ticket_ref
        .outcome
        .error
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .0;
    if error.code != 0 {
        let (code, message) =
            crate::error_abi::code_and_message(error.message, i64::from(error.code));
        let failure = DispatchFailure::TaskFailed { code, message };
        let _ = failed(ctx, "BNDispatch.Ticket.Error", &failure);
        return 1;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_queue_retain(
    _ctx: *const bn_ctx,
    queue: BNDispatchHandle,
) -> BNDispatchStatus {
    if queue == 0 {
        return BN_DISPATCH_OK;
    }
    let queues = registry()
        .queues
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if queues.contains_key(&queue) {
        BN_DISPATCH_OK
    } else {
        BN_DISPATCH_INVALID_HANDLE
    }
}

/// `queue.Close(timeoutMs)`: cancels pending tickets, then waits for the
/// running ones.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_queue_close(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
    timeout_ms: i64,
) -> BNDispatchStatus {
    let queue_ref = registry()
        .queues
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&queue)
        .cloned();
    let Some(queue_ref) = queue_ref else {
        return BN_DISPATCH_INVALID_HANDLE;
    };
    match queue_ref.core.close(i128::from(timeout_ms)) {
        Ok(()) => BN_DISPATCH_OK,
        Err(failure) => failed(ctx, "BNDispatch.Queue.Close", &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_queue_release(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
) -> BNDispatchStatus {
    let _ = bn_rt_dispatch_queue_close(ctx, queue, 0);
    let _ = registry()
        .queues
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&queue);
    BN_DISPATCH_OK
}

/// `queue.Join(timeoutMs)`: waits until every ticket is done.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_queue_join(
    ctx: *const bn_ctx,
    queue: BNDispatchHandle,
    timeout_ms: i64,
) -> BNDispatchStatus {
    let queue_ref = registry()
        .queues
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&queue)
        .cloned();
    let Some(queue_ref) = queue_ref else {
        return BN_DISPATCH_INVALID_HANDLE;
    };
    match queue_ref.core.join(i128::from(timeout_ms)) {
        Ok(()) => BN_DISPATCH_OK,
        Err(failure) => failed(ctx, "BNDispatch.Queue.Join", &failure),
    }
}

fn call_await_thunk(
    ctx: &bn_ctx,
    args: &[bn_abi::thunk::Argument],
) -> Result<bn_abi::thunk::Value, bn_abi::thunk::Failure> {
    let (
        Some(bn_abi::thunk::Argument::Handle(ticket)),
        Some(bn_abi::thunk::Argument::Int64(timeout)),
    ) = (args.first().copied(), args.get(1).copied())
    else {
        return bn_abi::thunk::glue::rejected();
    };
    let mut result = BNValue::null();
    let mut error = BNDispatchError::empty();
    let status = bn_rt_dispatch_await(
        std::ptr::from_ref(ctx),
        ticket,
        timeout,
        &raw mut result,
        &raw mut error,
    );
    if status != 0 {
        return Err(bn_abi::thunk::Failure { status });
    }
    let (bits, ptr) = match result.kind {
        // SAFETY: `result.kind` selects the active `boolean` union field.
        BNValueKind::Boolean => (
            u64::from(unsafe { result.payload.boolean }),
            std::ptr::null_mut(),
        ),
        // SAFETY: `result.kind` selects the active `integer` union field.
        BNValueKind::Integer => (
            unsafe { result.payload.integer }.cast_unsigned(),
            std::ptr::null_mut(),
        ),
        // SAFETY: `result.kind` selects the active `floating` union field.
        BNValueKind::Float => (
            unsafe { result.payload.floating }.to_bits(),
            std::ptr::null_mut(),
        ),
        // SAFETY: `result.kind` selects the active `handle` union field.
        BNValueKind::Handle => (unsafe { result.payload.handle }, std::ptr::null_mut()),
        BNValueKind::String => {
            // SAFETY: `result.kind` selects the active `bytes` union field.
            let bytes = unsafe { result.payload.bytes };
            (
                u64::from(bytes.length),
                bytes.data.cast_mut().cast::<c_void>(),
            )
        }
        _ => (0, std::ptr::null_mut()),
    };
    Ok(bn_abi::thunk::Value::CallbackResult {
        kind: result.kind,
        bits,
        ptr,
    })
}

static AWAIT_PARAMS: &[bn_abi::thunk::Word] =
    &[bn_abi::thunk::Word::Handle, bn_abi::thunk::Word::Int64];

pub(crate) static AWAIT_THUNK: bn_abi::thunk::Entry = bn_abi::thunk::Entry::new(
    "bn_rt_dispatch_await",
    true,
    AWAIT_PARAMS,
    bn_abi::thunk::ResultShape::CallbackValue,
    call_await_thunk,
);

/// Returns the underlying `bn_core_dispatch::Queue` for `queue_id`, if live.
#[must_use]
pub fn core_queue(queue_id: u64) -> Option<bn_core_dispatch::Queue> {
    registry()
        .queues
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&queue_id)
        .map(|queue| queue.core.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_char;
    use std::time::Duration;

    extern "C" fn completed_task(
        _context: *mut c_void,
        _arguments: *const BNValue,
        _argument_count: u32,
        result: *mut BNValue,
        _error: *mut BNDispatchError,
    ) -> u32 {
        // The test callback writes only a scalar ABI value.
        #[allow(unsafe_code)]
        // SAFETY: the runtime passes a writable `BNValue` slot for the task result.
        unsafe {
            *result = BNValue {
                kind: BNValueKind::Integer,
                flags: 0,
                payload: BNValuePayload { integer: 42 },
            };
        }
        BN_DISPATCH_OK.cast_unsigned()
    }

    extern "C" fn slow_task(
        _context: *mut c_void,
        _arguments: *const BNValue,
        _argument_count: u32,
        result: *mut BNValue,
        _error: *mut BNDispatchError,
    ) -> u32 {
        std::thread::sleep(Duration::from_millis(20));
        #[allow(unsafe_code)]
        // SAFETY: the runtime passes a writable `BNValue` slot for the task result.
        unsafe {
            *result = BNValue {
                kind: BNValueKind::Integer,
                flags: 0,
                payload: BNValuePayload { integer: 7 },
            };
        }
        BN_DISPATCH_OK.cast_unsigned()
    }

    #[test]
    fn status_values_are_stable() {
        assert_eq!(BN_DISPATCH_OK, 0);
        assert_eq!(BN_DISPATCH_TIMEOUT, 2);
        assert_eq!(BN_DISPATCH_LIMIT, 6);
    }

    #[test]
    fn null_value_has_a_deterministic_payload() {
        let value = BNValue::null();
        assert_eq!(value.kind, BNValueKind::Null);
        assert_eq!(value.flags, 0);
    }

    #[test]
    fn queue_submit_and_await_return_a_scalar_result() {
        let ctx = crate::bn_abi_program_context();
        let mut queue = 0;
        assert_eq!(
            bn_rt_dispatch_queue_create(ctx, 1, &raw mut queue),
            BN_DISPATCH_OK
        );
        let mut ticket = 0;
        assert_eq!(
            bn_rt_dispatch_submit(
                ctx,
                queue,
                Some(completed_task),
                std::ptr::null_mut(),
                None,
                std::ptr::null(),
                0,
                &raw mut ticket
            ),
            BN_DISPATCH_OK
        );
        let mut result = BNValue::null();
        let mut error = BNDispatchError::empty();
        assert_eq!(
            bn_rt_dispatch_await(ctx, ticket, 1_000, &raw mut result, &raw mut error),
            BN_DISPATCH_OK
        );
        assert_eq!(result.kind, BNValueKind::Integer);
        #[allow(unsafe_code)]
        // SAFETY: this match arm is the active field of the C union, and the kind was range-checked before the read.
        unsafe {
            assert_eq!(result.payload.integer, 42);
        }
        assert_eq!(bn_rt_dispatch_ticket_release(ctx, ticket), BN_DISPATCH_OK);
        assert_eq!(
            bn_rt_dispatch_queue_close(ctx, queue, 1_000),
            BN_DISPATCH_OK
        );
    }

    #[test]
    fn await_timeout_does_not_destroy_the_ticket() {
        let ctx = crate::bn_abi_program_context();
        let mut queue = 0;
        assert_eq!(
            bn_rt_dispatch_queue_create(ctx, 1, &raw mut queue),
            BN_DISPATCH_OK
        );
        let mut ticket = 0;
        assert_eq!(
            bn_rt_dispatch_submit(
                ctx,
                queue,
                Some(slow_task),
                std::ptr::null_mut(),
                None,
                std::ptr::null(),
                0,
                &raw mut ticket
            ),
            BN_DISPATCH_OK
        );
        let mut result = BNValue::null();
        let mut error = BNDispatchError::empty();
        assert_eq!(
            bn_rt_dispatch_await(ctx, ticket, 1, &raw mut result, &raw mut error),
            BN_DISPATCH_TIMEOUT
        );
        assert_eq!(
            bn_rt_dispatch_await(ctx, ticket, 1_000, &raw mut result, &raw mut error),
            BN_DISPATCH_OK
        );
        assert_eq!(bn_rt_dispatch_ticket_release(ctx, ticket), BN_DISPATCH_OK);
        assert_eq!(
            bn_rt_dispatch_queue_close(ctx, queue, 1_000),
            BN_DISPATCH_OK
        );
    }

    #[test]
    fn cancellation_before_start_is_reported_and_ticket_close_is_idempotent() {
        let ctx = crate::bn_abi_program_context();
        let mut queue = 0;
        assert_eq!(
            bn_rt_dispatch_queue_create(ctx, 1, &raw mut queue),
            BN_DISPATCH_OK
        );
        let mut first = 0;
        assert_eq!(
            bn_rt_dispatch_submit(
                ctx,
                queue,
                Some(slow_task),
                std::ptr::null_mut(),
                None,
                std::ptr::null(),
                0,
                &raw mut first
            ),
            BN_DISPATCH_OK
        );
        let mut second = 0;
        assert_eq!(
            bn_rt_dispatch_submit(
                ctx,
                queue,
                Some(completed_task),
                std::ptr::null_mut(),
                None,
                std::ptr::null(),
                0,
                &raw mut second
            ),
            BN_DISPATCH_OK
        );
        assert_eq!(bn_rt_dispatch_cancel(ctx, second), BN_DISPATCH_OK);
        let mut result = BNValue::null();
        let mut error = BNDispatchError::empty();
        assert_eq!(
            bn_rt_dispatch_await(ctx, second, 1_000, &raw mut result, &raw mut error),
            BN_DISPATCH_CANCELLED
        );
        assert_eq!(error.code, BN_DISPATCH_CANCELLED.cast_unsigned());
        crate::bn_abi_adopt_report(ctx);
        // The emitted code reads the recorded `Error` (bndispatch.md "Errors").
        let record = crate::error_abi::bn_rt_error_take(1, std::ptr::null());
        assert_eq!(
            crate::error_abi::bn_rt_error_code(record),
            i64::from(bn_core_dispatch::codes::CANCELLED)
        );
        assert_eq!(bn_rt_dispatch_ticket_release(ctx, second), BN_DISPATCH_OK);
        assert_eq!(bn_rt_dispatch_ticket_release(ctx, second), BN_DISPATCH_OK);
        assert_eq!(
            bn_rt_dispatch_queue_close(ctx, queue, 1_000),
            BN_DISPATCH_OK
        );
        assert_eq!(bn_rt_dispatch_ticket_release(ctx, first), BN_DISPATCH_OK);
    }

    #[test]
    fn c_abi_value_layout_keeps_discriminant_flags_and_payload_stable() {
        use std::mem::{align_of, offset_of, size_of};

        assert_eq!(size_of::<BNValueKind>(), size_of::<u32>());
        assert_eq!(offset_of!(BNValue, kind), 0);
        assert_eq!(offset_of!(BNValue, flags), size_of::<BNValueKind>());
        assert_eq!(
            offset_of!(BNValue, payload),
            size_of::<BNValueKind>() + size_of::<u32>()
        );
        assert_eq!(
            size_of::<BNValue>(),
            offset_of!(BNValue, payload) + size_of::<BNValuePayload>()
        );
        assert_eq!(align_of::<BNValue>(), align_of::<BNValuePayload>());
    }

    #[test]
    fn c_abi_error_layout_places_owned_message_after_code() {
        use std::mem::{align_of, offset_of, size_of};

        assert_eq!(offset_of!(BNDispatchError, code), 0);
        assert!(offset_of!(BNDispatchError, message) >= size_of::<u32>());
        assert_eq!(
            offset_of!(BNDispatchError, message) % align_of::<*mut c_char>(),
            0
        );
        assert_eq!(
            offset_of!(BNDispatchError, message_length),
            offset_of!(BNDispatchError, message) + size_of::<*mut c_char>()
        );
    }
}
