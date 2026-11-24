// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![allow(unsafe_code)] // C ABI: handles and flags written through caller pointers.

//! C ABI of the `BNDispatch` synchronization classes using core ARC handles.
//! The semantics are [`crate::dispatch_sync`], the implementation the interpreter
//! uses; these functions only convert arguments and handles, and record each
//! failure ([`DispatchFailure`]) for the emitted code (`bn_rt_error_take`).

use std::cell::RefCell;
use std::ffi::{CStr, c_void};
use std::sync::{Arc, Weak};

use bn_abi::bn_ctx;

use crate::dispatch_abi::{
    BN_DISPATCH_ERROR, BN_DISPATCH_INVALID_HANDLE, BN_DISPATCH_OK, BN_DISPATCH_POLICY_DENIED,
    BN_DISPATCH_TIMEOUT, BNDispatchHandle, BNDispatchStatus,
};
use crate::dispatch_error::DispatchFailure;
use crate::dispatch_sync::{Barrier, DispatchGroup, DispatchMutex, DispatchSemaphore};

const GROUP_ARC_CLASS: &CStr = c"BNDispatch.Group";
const BARRIER_ARC_CLASS: &CStr = c"BNDispatch.Barrier";
const SEMAPHORE_ARC_CLASS: &CStr = c"BNDispatch.Semaphore";
const MUTEX_ARC_CLASS: &CStr = c"BNDispatch.Mutex";

thread_local! {
    static HELD_MUTEXES: RefCell<Vec<Weak<DispatchMutex>>> = const { RefCell::new(Vec::new()) };
}

fn destroy_arc_payload<T>(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Arc::new(value)))`.
        drop(unsafe { Box::from_raw(payload.cast::<Arc<T>>()) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_group_destroy(payload: *mut c_void) {
    destroy_arc_payload::<DispatchGroup>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_barrier_destroy(payload: *mut c_void) {
    destroy_arc_payload::<Barrier>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_semaphore_destroy(payload: *mut c_void) {
    destroy_arc_payload::<DispatchSemaphore>(payload);
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_mutex_destroy(payload: *mut c_void) {
    destroy_arc_payload::<DispatchMutex>(payload);
}

/// Records `failure` of `operation` and returns its status.
fn failed(ctx: *const bn_ctx, operation: &str, failure: &DispatchFailure) -> BNDispatchStatus {
    let _ = bn_abi::report_failure(
        ctx,
        failure.code(),
        operation,
        &failure.message(),
        &failure.cause(),
    );
    if matches!(failure, DispatchFailure::Timeout { .. }) {
        BN_DISPATCH_TIMEOUT
    } else {
        BN_DISPATCH_ERROR
    }
}

/// The status of a VOID member.
fn status(
    ctx: *const bn_ctx,
    operation: &str,
    outcome: Result<(), DispatchFailure>,
) -> BNDispatchStatus {
    outcome.map_or_else(
        |failure| failed(ctx, operation, &failure),
        |()| BN_DISPATCH_OK,
    )
}

/// Registers `made` in the core ARC (or records why it failed) and writes its handle to `out`.
fn create<T>(
    ctx: *const bn_ctx,
    class: &CStr,
    destructor: extern "C" fn(*mut c_void),
    operation: &str,
    made: Result<T, DispatchFailure>,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    if !crate::policy::allows(crate::policy::POLICY_DISPATCH) {
        return BN_DISPATCH_POLICY_DENIED;
    }
    if ctx.is_null() || out.is_null() {
        return BN_DISPATCH_ERROR;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return BN_DISPATCH_ERROR;
    }
    let value = match made {
        Ok(value) => value,
        Err(failure) => return failed(ctx, operation, &failure),
    };
    let payload = Box::into_raw(Box::new(Arc::new(value))).cast::<c_void>();
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_register = unsafe { (*host).arc_register };
    let handle = arc_register(host_context, class.as_ptr(), payload, Some(destructor));
    if handle == 0 {
        destroy_arc_payload::<T>(payload);
        return BN_DISPATCH_ERROR;
    }
    // SAFETY: `out` is non-null and points at the caller's handle slot.
    unsafe { *out = handle };
    BN_DISPATCH_OK
}

/// Runs `operation` on a cloned `Arc<T>` behind `handle` so blocking waits
/// never depend on an ARC borrow.
fn with<T>(
    ctx: *const bn_ctx,
    class: &CStr,
    handle: BNDispatchHandle,
    operation: impl FnOnce(&Arc<T>) -> BNDispatchStatus,
) -> BNDispatchStatus {
    if !crate::policy::allows(crate::policy::POLICY_DISPATCH) {
        return BN_DISPATCH_POLICY_DENIED;
    }
    if ctx.is_null() || handle == 0 {
        return BN_DISPATCH_INVALID_HANDLE;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return BN_DISPATCH_INVALID_HANDLE;
    }
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_resolve = unsafe { (*host).arc_resolve };
    let ptr = arc_resolve(host_context, handle, class.as_ptr());
    if ptr.is_null() {
        return BN_DISPATCH_INVALID_HANDLE;
    }
    // SAFETY: `ptr` was registered for `Arc<T>` under `class`.
    let object = Arc::clone(unsafe { &*ptr.cast::<Arc<T>>() });
    operation(&object)
}

/// `Group.New()`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_group_create(
    ctx: *const bn_ctx,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(
        ctx,
        GROUP_ARC_CLASS,
        bn_rt_dispatch_group_destroy,
        "BNDispatch.Group.New",
        Ok(DispatchGroup::new()),
        out,
    )
}

/// `group.Enter()`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_group_enter(ctx: *const bn_ctx, group: BNDispatchHandle) {
    let _ = with::<DispatchGroup>(ctx, GROUP_ARC_CLASS, group, |group| {
        group.enter();
        BN_DISPATCH_OK
    });
}

/// `group.Leave()`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_group_leave(
    ctx: *const bn_ctx,
    group: BNDispatchHandle,
) -> BNDispatchStatus {
    with::<DispatchGroup>(ctx, GROUP_ARC_CLASS, group, |group| {
        status(ctx, "BNDispatch.Group.Leave", group.leave())
    })
}

/// `group.Wait(timeoutMs)`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_group_wait(
    ctx: *const bn_ctx,
    group: BNDispatchHandle,
    timeout_ms: i64,
) -> BNDispatchStatus {
    with::<DispatchGroup>(ctx, GROUP_ARC_CLASS, group, |group| {
        status(
            ctx,
            "BNDispatch.Group.Wait",
            group.wait(i128::from(timeout_ms)),
        )
    })
}

/// `Barrier.New(parties)`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_barrier_create(
    ctx: *const bn_ctx,
    parties: i64,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(
        ctx,
        BARRIER_ARC_CLASS,
        bn_rt_dispatch_barrier_destroy,
        "BNDispatch.Barrier.New",
        Barrier::new(i128::from(parties)),
        out,
    )
}

/// `barrier.Wait(timeoutMs)`: `out_last` receives 1 for the last caller to
/// arrive, 0 for the others.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_barrier_wait(
    ctx: *const bn_ctx,
    barrier: BNDispatchHandle,
    timeout_ms: i64,
    out_last: *mut i32,
) -> BNDispatchStatus {
    if out_last.is_null() {
        return BN_DISPATCH_ERROR;
    }
    with::<Barrier>(ctx, BARRIER_ARC_CLASS, barrier, |barrier| {
        match barrier.wait(i128::from(timeout_ms)) {
            Ok(last) => {
                // SAFETY: `out_last` is non-null and points at the caller's flag.
                unsafe { *out_last = i32::from(last) };
                BN_DISPATCH_OK
            }
            Err(failure) => failed(ctx, "BNDispatch.Barrier.Wait", &failure),
        }
    })
}

/// `Semaphore.New(permits)`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_semaphore_create(
    ctx: *const bn_ctx,
    permits: i64,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(
        ctx,
        SEMAPHORE_ARC_CLASS,
        bn_rt_dispatch_semaphore_destroy,
        "BNDispatch.Semaphore.New",
        DispatchSemaphore::new(i128::from(permits)),
        out,
    )
}

/// `semaphore.Acquire(timeoutMs)`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_semaphore_acquire(
    ctx: *const bn_ctx,
    semaphore: BNDispatchHandle,
    timeout_ms: i64,
) -> BNDispatchStatus {
    with::<DispatchSemaphore>(ctx, SEMAPHORE_ARC_CLASS, semaphore, |semaphore| {
        status(
            ctx,
            "BNDispatch.Semaphore.Acquire",
            semaphore.acquire(i128::from(timeout_ms)),
        )
    })
}

/// `semaphore.Release()`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_semaphore_release(
    ctx: *const bn_ctx,
    semaphore: BNDispatchHandle,
) -> BNDispatchStatus {
    with::<DispatchSemaphore>(ctx, SEMAPHORE_ARC_CLASS, semaphore, |semaphore| {
        status(ctx, "BNDispatch.Semaphore.Release", semaphore.release())
    })
}

/// `Mutex.New()`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_mutex_create(
    ctx: *const bn_ctx,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(
        ctx,
        MUTEX_ARC_CLASS,
        bn_rt_dispatch_mutex_destroy,
        "BNDispatch.Mutex.New",
        Ok(DispatchMutex::new()),
        out,
    )
}

/// `mutex.Lock(timeoutMs)`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_mutex_lock(
    ctx: *const bn_ctx,
    mutex: BNDispatchHandle,
    timeout_ms: i64,
) -> BNDispatchStatus {
    with::<DispatchMutex>(ctx, MUTEX_ARC_CLASS, mutex, |mutex| {
        let outcome = mutex.lock(i128::from(timeout_ms));
        if outcome.is_ok() {
            HELD_MUTEXES.with(|held| {
                let mut list = held.borrow_mut();
                list.retain(|weak| weak.strong_count() > 0);
                list.push(Arc::downgrade(mutex));
            });
        }
        status(ctx, "BNDispatch.Mutex.Lock", outcome)
    })
}

/// `mutex.Unlock()`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_dispatch_mutex_unlock(
    ctx: *const bn_ctx,
    mutex: BNDispatchHandle,
) -> BNDispatchStatus {
    with::<DispatchMutex>(ctx, MUTEX_ARC_CLASS, mutex, |mutex| {
        let outcome = mutex.unlock();
        if outcome.is_ok() {
            HELD_MUTEXES.with(|held| {
                let mut list = held.borrow_mut();
                list.retain(|weak| {
                    weak.upgrade()
                        .is_some_and(|candidate| !Arc::ptr_eq(&candidate, mutex))
                });
            });
        }
        status(ctx, "BNDispatch.Mutex.Unlock", outcome)
    })
}

/// Unlocks any mutex currently held by the calling thread (e.g. when an ASYNC task ends).
pub fn unlock_held_mutexes_for_current_thread() {
    let thread_id = std::thread::current().id();
    let held: Vec<Weak<DispatchMutex>> =
        HELD_MUTEXES.with(|held| held.borrow_mut().drain(..).collect());
    for weak in held {
        if let Some(mutex) = weak.upgrade() {
            mutex.unlock_if_held_by(thread_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_handle(ctx: *const bn_ctx, handle: BNDispatchHandle) {
        // SAFETY: `ctx` is valid in tests.
        let host = unsafe { (*ctx).host };
        // SAFETY: `ctx` is valid.
        let host_context = unsafe { (*ctx).host_context };
        // SAFETY: `host` is valid.
        let arc_release = unsafe { (*host).arc_release };
        arc_release(host_context, handle);
    }

    /// The ABI follows `dispatch_sync` and records the failure it reports.
    #[test]
    fn synchronization_handles_follow_the_core_and_record_failures() {
        let ctx = crate::bn_abi_program_context();
        let mut semaphore = 0;
        assert_eq!(
            bn_rt_dispatch_semaphore_create(ctx, 0, &raw mut semaphore),
            BN_DISPATCH_ERROR
        );
        assert_eq!(
            bn_rt_dispatch_semaphore_create(ctx, 1, &raw mut semaphore),
            BN_DISPATCH_OK
        );
        assert_eq!(
            bn_rt_dispatch_semaphore_release(ctx, semaphore),
            BN_DISPATCH_ERROR
        );
        crate::bn_abi_adopt_report(ctx);
        let record = crate::error_abi::bn_rt_error_take(1, std::ptr::null());
        assert_eq!(
            crate::error_abi::bn_rt_error_code(record),
            i64::from(bn_core_dispatch::codes::INVALID_STATE)
        );
        assert_eq!(
            bn_rt_dispatch_semaphore_acquire(ctx, semaphore, 1),
            BN_DISPATCH_OK
        );
        assert_eq!(
            bn_rt_dispatch_semaphore_acquire(ctx, semaphore, 1),
            BN_DISPATCH_TIMEOUT
        );
        assert_eq!(
            bn_rt_dispatch_semaphore_release(ctx, semaphore),
            BN_DISPATCH_OK
        );
        release_handle(ctx, semaphore);

        let mut group = 0;
        assert_eq!(
            bn_rt_dispatch_group_create(ctx, &raw mut group),
            BN_DISPATCH_OK
        );
        assert_eq!(bn_rt_dispatch_group_leave(ctx, group), BN_DISPATCH_ERROR);
        bn_rt_dispatch_group_enter(ctx, group);
        assert_eq!(bn_rt_dispatch_group_leave(ctx, group), BN_DISPATCH_OK);
        assert_eq!(bn_rt_dispatch_group_wait(ctx, group, 1), BN_DISPATCH_OK);
        release_handle(ctx, group);

        let mut barrier = 0;
        let mut last = -1;
        assert_eq!(
            bn_rt_dispatch_barrier_create(ctx, 1, &raw mut barrier),
            BN_DISPATCH_OK
        );
        assert_eq!(
            bn_rt_dispatch_barrier_wait(ctx, barrier, 10, &raw mut last),
            BN_DISPATCH_OK
        );
        assert_eq!(last, 1);
        release_handle(ctx, barrier);

        let mut mutex = 0;
        assert_eq!(
            bn_rt_dispatch_mutex_create(ctx, &raw mut mutex),
            BN_DISPATCH_OK
        );
        assert_eq!(bn_rt_dispatch_mutex_unlock(ctx, mutex), BN_DISPATCH_ERROR);
        assert_eq!(bn_rt_dispatch_mutex_lock(ctx, mutex, 1), BN_DISPATCH_OK);
        assert_eq!(bn_rt_dispatch_mutex_unlock(ctx, mutex), BN_DISPATCH_OK);
        release_handle(ctx, mutex);
    }
}
