// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI of the `BNDispatch` synchronization classes (`Group`,
//! `Barrier`, `Semaphore`, `Mutex`) using `bn_provider_abi::arc` for
//! panic-safe, alignment-checked host ARC lifecycle.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bn_provider_abi::abi_types::{BN_OK, bn_ctx};
use bn_provider_abi::arc::publish_immutable_arc;
use bn_provider_abi::define_immutable_arc_class;
use bn_provider_abi::host::{at_copy_end, guarded, module_copy, write_out_slot};

use crate::dispatch_abi::{
    BN_DISPATCH_ERROR, BNDispatchHandle, BNDispatchStatus, create, failed, status, with_handle,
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

type HeldMutexes = BTreeMap<u64, Vec<Weak<DispatchMutex>>>;

/// The mutexes each live module copy holds, by the id of the copy. A copy has
/// an entry from its first `Lock` until it ends.
static HELD_MUTEXES: Mutex<HeldMutexes> = Mutex::new(BTreeMap::new());

fn held_mutexes() -> MutexGuard<'static, HeldMutexes> {
    HELD_MUTEXES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The copy that makes this call, whose locks end with it; `None` when the
/// host cannot promise to tell its end.
fn holder(ctx: &bn_ctx) -> Option<u64> {
    let copy = module_copy(ctx)?;
    let known = held_mutexes().contains_key(&copy);
    if !known {
        // Outside the lock: a host call never runs under it.
        if !at_copy_end(ctx, release_held_mutexes, copy) {
            return None;
        }
        held_mutexes().insert(copy, Vec::new());
    }
    Some(copy)
}

/// Unlocks what the ended `copy` still holds (`bndispatch.md`, "Sharing
/// between tasks").
extern "C" fn release_held_mutexes(copy: u64) {
    let _status = guarded(|| {
        let held = held_mutexes().remove(&copy).unwrap_or_default();
        for mutex in held.iter().filter_map(Weak::upgrade) {
            // Only a mutex it unlocked meanwhile refuses.
            let _unlocked = mutex.unlock(copy);
        }
        BN_OK
    });
}

/// `Group.New()`.
#[allow(unsafe_code, reason = "C ABI export")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_dispatch_group_new(
    ctx: *const bn_ctx,
    out: *mut BNDispatchHandle,
) -> BNDispatchStatus {
    create(ctx, "BNDispatch.Group.New", out, |ctx| {
        Ok(publish_immutable_arc(
            ctx,
            GroupHandle(Arc::new(DispatchGroup::new())),
        ))
    })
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
        "BNDispatch.Group.Enter",
        group,
        |held| &held.0,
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
        "BNDispatch.Group.Leave",
        group,
        |held| &held.0,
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
        "BNDispatch.Group.Wait",
        group,
        |held| &held.0,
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
    create(ctx, "BNDispatch.Barrier.New", out, |ctx| {
        let made = Barrier::new(i128::from(parties))?;
        Ok(publish_immutable_arc(ctx, BarrierHandle(Arc::new(made))))
    })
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
        "BNDispatch.Barrier.Wait",
        barrier,
        |held| &held.0,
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
    create(ctx, "BNDispatch.Semaphore.New", out, |ctx| {
        let made = DispatchSemaphore::new(i128::from(permits))?;
        Ok(publish_immutable_arc(ctx, SemaphoreHandle(Arc::new(made))))
    })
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
        "BNDispatch.Semaphore.Acquire",
        semaphore,
        |held| &held.0,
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
        "BNDispatch.Semaphore.Release",
        semaphore,
        |held| &held.0,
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
    create(ctx, "BNDispatch.Mutex.New", out, |ctx| {
        Ok(publish_immutable_arc(
            ctx,
            MutexHandle(Arc::new(DispatchMutex::new())),
        ))
    })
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
        "BNDispatch.Mutex.Lock",
        mutex,
        |held| &held.0,
        |ctx, mutex| {
            const OPERATION: &str = "BNDispatch.Mutex.Lock";
            let Some(copy) = holder(ctx) else {
                let failure = DispatchFailure::Unavailable("the host names no holder of the lock");
                return failed(ctx, OPERATION, &failure);
            };
            let outcome = mutex.lock(copy, i128::from(timeout_ms));
            if outcome.is_ok() {
                let mut held = held_mutexes();
                let held = held.entry(copy).or_default();
                held.retain(|mutex| mutex.strong_count() > 0);
                held.push(Arc::downgrade(mutex));
            }
            status(ctx, OPERATION, outcome)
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
        "BNDispatch.Mutex.Unlock",
        mutex,
        |held| &held.0,
        |ctx, mutex| {
            // A copy the host does not name holds nothing.
            let copy = module_copy(ctx).unwrap_or(0);
            let outcome = mutex.unlock(copy);
            if outcome.is_ok()
                && let Some(held) = held_mutexes().get_mut(&copy)
            {
                    held.retain(|other| !std::ptr::eq(other.as_ptr(), Arc::as_ptr(mutex)));
            }
            status(ctx, "BNDispatch.Mutex.Unlock", outcome)
        },
    )
}
