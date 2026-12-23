// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI of the `BNDispatch` synchronization classes (`Group`,
//! `Barrier`, `Semaphore`, `Mutex`) using `bn_provider_abi::arc` for
//! panic-safe, alignment-checked host ARC lifecycle.

use std::cell::RefCell;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Weak};

use bn_provider_abi::abi_types::{BN_OK, bn_ctx};
use bn_provider_abi::arc::{ImmutableArcClass, publish_immutable_arc, with_immutable_arc};
use bn_provider_abi::define_immutable_arc_class;
use bn_provider_abi::host::{
    clear_report, guarded, host_allows, record_error, with_validated_ctx, write_handle_out,
    write_out_slot,
};

use crate::dispatch_abi::{
    BN_DISPATCH_ERROR, BN_DISPATCH_INVALID_HANDLE, BN_DISPATCH_OK, BN_DISPATCH_POLICY_DENIED,
    BN_DISPATCH_TIMEOUT, BNDispatchHandle, BNDispatchStatus, DISPATCH_CAPABILITY,
};
use crate::dispatch_error::DispatchFailure;
use crate::dispatch_sync::{Barrier, DispatchGroup, DispatchMutex, DispatchSemaphore};

define_immutable_arc_class!(
    GroupHandle(Arc<DispatchGroup>),
    c"BNDispatch.Group",
    bn_dispatch_group_destroy
);
define_immutable_arc_class!(
    BarrierHandle(Arc<Barrier>),
    c"BNDispatch.Barrier",
    bn_dispatch_barrier_destroy
);
define_immutable_arc_class!(
    SemaphoreHandle(Arc<DispatchSemaphore>),
    c"BNDispatch.Semaphore",
    bn_dispatch_semaphore_destroy
);
define_immutable_arc_class!(
    MutexHandle(Arc<DispatchMutex>),
    c"BNDispatch.Mutex",
    bn_dispatch_mutex_destroy
);

thread_local! {
    static HELD_MUTEXES: RefCell<Vec<Weak<DispatchMutex>>> = const { RefCell::new(Vec::new()) };
}

fn failed(ctx: &bn_ctx, operation: &str, failure: &DispatchFailure) -> BNDispatchStatus {
    let _recorded = record_error(
        Some(ctx),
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

fn status(ctx: &bn_ctx, operation: &str, outcome: Result<(), DispatchFailure>) -> BNDispatchStatus {
    outcome.map_or_else(
        |failure| failed(ctx, operation, &failure),
        |()| BN_DISPATCH_OK,
    )
}

#[allow(
    unsafe_code,
    reason = "C ABI: validates caller ctx and handle out-slot"
)]
fn create<H: ImmutableArcClass>(
    ctx: *const bn_ctx,
    operation: &str,
    made: impl FnOnce() -> Result<H, DispatchFailure>,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `out` is validated for non-null and alignment before writing.
        if !unsafe { write_handle_out(out, 0) } {
            return BN_DISPATCH_ERROR;
        }
        let body = |ctx: Option<&bn_ctx>| {
            let Some(ctx) = ctx else {
                return BN_DISPATCH_ERROR;
            };
            clear_report(Some(ctx));
            if !host_allows(ctx, DISPATCH_CAPABILITY) {
                return BN_DISPATCH_POLICY_DENIED;
            }
            let value = match made() {
                Ok(value) => value,
                Err(failure) => return failed(ctx, operation, &failure),
            };
            let Some(handle) = publish_immutable_arc(ctx, value) else {
                return BN_DISPATCH_ERROR;
            };
            // SAFETY: `out` was validated above and remains writable.
            let _written = unsafe { write_handle_out(out, handle) };
            BN_DISPATCH_OK
        };
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe { with_validated_ctx(ctx, body) }
    }))
}

#[allow(
    unsafe_code,
    reason = "C ABI: validates caller ctx before resolving ARC handle"
)]
fn with_handle<H: ImmutableArcClass, T>(
    ctx: *const bn_ctx,
    handle: BNDispatchHandle,
    extract: impl FnOnce(&H) -> Arc<T>,
    operation: impl FnOnce(&bn_ctx, &Arc<T>) -> BNDispatchStatus,
) -> BNDispatchStatus {
    guarded(AssertUnwindSafe(|| {
        // SAFETY: `ctx` is validated for alignment, version, and readable size.
        unsafe {
            with_validated_ctx(ctx, |ctx| {
                let Some(ctx) = ctx else {
                    return BN_DISPATCH_INVALID_HANDLE;
                };
                clear_report(Some(ctx));
                if !host_allows(ctx, DISPATCH_CAPABILITY) {
                    return BN_DISPATCH_POLICY_DENIED;
                }
                let cloned = with_immutable_arc::<H, _, _>(
                    ctx,
                    handle,
                    || BN_DISPATCH_INVALID_HANDLE,
                    |inner| Ok(extract(inner)),
                );
                match cloned {
                    Ok(object) => operation(ctx, &object),
                    Err(code) => code,
                }
            })
        }
    }))
}

/// `Group.New()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_group_new(
    ctx: *const bn_ctx,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(
        ctx,
        "BNDispatch.Group.New",
        || Ok(GroupHandle(Arc::new(DispatchGroup::new()))),
        out,
    )
}

/// `group.Enter()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_group_enter(
    ctx: *const bn_ctx,
    group: BNDispatchHandle,
) -> BNDispatchStatus {
    with_handle::<GroupHandle, _>(
        ctx,
        group,
        |h| Arc::clone(&h.0),
        |_ctx, group| {
            group.enter();
            BN_OK
        },
    )
}

/// `group.Leave()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_group_leave(
    ctx: *const bn_ctx,
    group: BNDispatchHandle,
) -> BNDispatchStatus {
    with_handle::<GroupHandle, _>(
        ctx,
        group,
        |h| Arc::clone(&h.0),
        |ctx, group| status(ctx, "BNDispatch.Group.Leave", group.leave()),
    )
}

/// `group.Wait(timeoutMs)`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_group_wait(
    ctx: *const bn_ctx,
    group: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    with_handle::<GroupHandle, _>(
        ctx,
        group,
        |h| Arc::clone(&h.0),
        |ctx, group| {
            status(
                ctx,
                "BNDispatch.Group.Wait",
                group.wait(i128::from(timeout_ms)),
            )
        },
    )
}

/// `Barrier.New(parties)`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_barrier_new(
    ctx: *const bn_ctx,
    parties: i32,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(
        ctx,
        "BNDispatch.Barrier.New",
        || Barrier::new(i128::from(parties)).map(|b| BarrierHandle(Arc::new(b))),
        out,
    )
}

/// `barrier.Wait(timeoutMs)`: `out_last` receives 1 for the last caller to
/// arrive, 0 for the others.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_barrier_wait(
    ctx: *const bn_ctx,
    barrier: BNDispatchHandle,
    timeout_ms: i32,
    out_last: *mut i32,
) -> BNDispatchStatus {
    // SAFETY: `out_last` is validated for non-null and alignment before writing.
    if unsafe { write_out_slot(out_last, 0) } != BN_OK {
        return BN_DISPATCH_ERROR;
    }
    with_handle::<BarrierHandle, _>(
        ctx,
        barrier,
        |h| Arc::clone(&h.0),
        |ctx, barrier| {
            match barrier.wait(i128::from(timeout_ms)) {
                Ok(last) => {
                    // SAFETY: `out_last` was validated above and remains writable.
                    unsafe { write_out_slot(out_last, i32::from(last)) }
                }
                Err(failure) => failed(ctx, "BNDispatch.Barrier.Wait", &failure),
            }
        },
    )
}

/// `Semaphore.New(permits)`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_semaphore_new(
    ctx: *const bn_ctx,
    permits: i32,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(
        ctx,
        "BNDispatch.Semaphore.New",
        || DispatchSemaphore::new(i128::from(permits)).map(|s| SemaphoreHandle(Arc::new(s))),
        out,
    )
}

/// `semaphore.Acquire(timeoutMs)`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_semaphore_acquire(
    ctx: *const bn_ctx,
    semaphore: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    with_handle::<SemaphoreHandle, _>(
        ctx,
        semaphore,
        |h| Arc::clone(&h.0),
        |ctx, semaphore| {
            status(
                ctx,
                "BNDispatch.Semaphore.Acquire",
                semaphore.acquire(i128::from(timeout_ms)),
            )
        },
    )
}

/// `semaphore.Release()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_semaphore_release(
    ctx: *const bn_ctx,
    semaphore: BNDispatchHandle,
) -> BNDispatchStatus {
    with_handle::<SemaphoreHandle, _>(
        ctx,
        semaphore,
        |h| Arc::clone(&h.0),
        |ctx, semaphore| status(ctx, "BNDispatch.Semaphore.Release", semaphore.release()),
    )
}

/// `Mutex.New()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_mutex_new(
    ctx: *const bn_ctx,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(
        ctx,
        "BNDispatch.Mutex.New",
        || Ok(MutexHandle(Arc::new(DispatchMutex::new()))),
        out,
    )
}

/// `mutex.Lock(timeoutMs)`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_mutex_lock(
    ctx: *const bn_ctx,
    mutex: BNDispatchHandle,
    timeout_ms: i32,
) -> BNDispatchStatus {
    with_handle::<MutexHandle, _>(
        ctx,
        mutex,
        |h| Arc::clone(&h.0),
        |ctx, mutex| {
            let outcome = mutex.lock(i128::from(timeout_ms));
            if outcome.is_ok() {
                let _updated = HELD_MUTEXES.try_with(|held| {
                    if let Ok(mut list) = held.try_borrow_mut() {
                        list.retain(|weak| weak.strong_count() > 0);
                        list.push(Arc::downgrade(mutex));
                    }
                });
            }
            status(ctx, "BNDispatch.Mutex.Lock", outcome)
        },
    )
}

/// `mutex.Unlock()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_mutex_unlock(
    ctx: *const bn_ctx,
    mutex: BNDispatchHandle,
) -> BNDispatchStatus {
    with_handle::<MutexHandle, _>(
        ctx,
        mutex,
        |h| Arc::clone(&h.0),
        |ctx, mutex| {
            let outcome = mutex.unlock();
            if outcome.is_ok() {
                let _updated = HELD_MUTEXES.try_with(|held| {
                    if let Ok(mut list) = held.try_borrow_mut() {
                        list.retain(|weak| {
                            weak.upgrade()
                                .is_some_and(|candidate| !Arc::ptr_eq(&candidate, mutex))
                        });
                    }
                });
            }
            status(ctx, "BNDispatch.Mutex.Unlock", outcome)
        },
    )
}

/// Unlocks any mutex currently held by the calling thread (e.g. when an ASYNC task ends).
pub fn unlock_held_mutexes_for_current_thread() {
    let thread_id = std::thread::current().id();
    let held: Vec<Weak<DispatchMutex>> = HELD_MUTEXES
        .try_with(|held| {
            held.try_borrow_mut()
                .map(|mut list| list.drain(..).collect())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    for weak in held {
        if let Some(mutex) = weak.upgrade() {
            mutex.unlock_if_held_by(thread_id);
        }
    }
}
