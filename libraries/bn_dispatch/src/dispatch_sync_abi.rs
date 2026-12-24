// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Isolated C ABI of the `BNDispatch` synchronization classes (`Group`,
//! `Barrier`, `Semaphore`, `Mutex`) using `bn_provider_abi::arc` for
//! panic-safe, alignment-checked host ARC lifecycle.

use bn_core_dispatch::catalog::generated::dispatch as txt;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use bn_provider_abi::abi_types::{BN_OK, bn_ctx};
use bn_provider_abi::host::{at_copy_end, guarded, module_copy};
use bn_provider_abi::{define_immutable_arc_class, member, void_member, void_stop_member};

use crate::dispatch_abi::{Done, Fail, object, publish};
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

/// The shared object of a handle of one of these classes.
macro_rules! held {
    ($class:ident, $ctx:ident, $handle:ident) => {
        object($ctx, $handle, |held: &$class| &held.0)?
    };
}

member!(bn_dispatch_group_new() -> u64, "BNDispatch.Group.New", |ctx| {
    publish(ctx, GroupHandle(Arc::new(DispatchGroup::new())))
});

void_stop_member!(bn_dispatch_group_enter(group: u64), |ctx| {
    held!(GroupHandle, ctx, group).enter();
    Ok(())
});

void_member!(bn_dispatch_group_leave(group: u64), txt::OP_GROUP_LEAVE, |ctx| {
    Ok(held!(GroupHandle, ctx, group).leave()?)
});

void_member!(bn_dispatch_group_wait(group: u64, timeout_ms: i32), txt::OP_GROUP_WAIT, |ctx| {
    Ok(held!(GroupHandle, ctx, group).wait(i128::from(timeout_ms))?)
});

member!(bn_dispatch_barrier_new(parties: i32) -> u64, "BNDispatch.Barrier.New", |ctx| {
    let made = Barrier::new(i128::from(parties))?;
    publish(ctx, BarrierHandle(Arc::new(made)))
});

// `barrier.Wait(timeoutMs)`: 1 for the last caller to arrive, 0 for the others.
member!(
    bn_dispatch_barrier_wait(barrier: u64, timeout_ms: i32) -> i32,
    txt::OP_BARRIER_WAIT,
    |ctx| {
        let last = held!(BarrierHandle, ctx, barrier).wait(i128::from(timeout_ms))?;
        Ok(last.into())
    }
);

member!(bn_dispatch_semaphore_new(permits: i32) -> u64, "BNDispatch.Semaphore.New", |ctx| {
    let made = DispatchSemaphore::new(i128::from(permits))?;
    publish(ctx, SemaphoreHandle(Arc::new(made)))
});

void_member!(
    bn_dispatch_semaphore_acquire(semaphore: u64, timeout_ms: i32),
    txt::OP_SEMAPHORE_ACQUIRE,
    |ctx| Ok(held!(SemaphoreHandle, ctx, semaphore).acquire(i128::from(timeout_ms))?)
);

void_member!(bn_dispatch_semaphore_release(semaphore: u64), txt::OP_SEMAPHORE_RELEASE, |ctx| {
    Ok(held!(SemaphoreHandle, ctx, semaphore).release()?)
});

member!(bn_dispatch_mutex_new() -> u64, "BNDispatch.Mutex.New", |ctx| {
    publish(ctx, MutexHandle(Arc::new(DispatchMutex::new())))
});

void_member!(bn_dispatch_mutex_lock(mutex: u64, timeout_ms: i32), txt::OP_MUTEX_LOCK, |ctx| {
    let mutex = held!(MutexHandle, ctx, mutex);
    let copy = holder(ctx).ok_or(DispatchFailure::Unavailable(
        txt::MSG_THE_HOST_NAMES_NO_HOLDER_OF_THE_LOCK,
    ))?;
    mutex.lock(copy, i128::from(timeout_ms))?;
    let mut held = held_mutexes();
    let held = held.entry(copy).or_default();
    held.retain(|mutex| mutex.strong_count() > 0);
    held.push(Arc::downgrade(&mutex));
    Ok(())
});

void_member!(bn_dispatch_mutex_unlock(mutex: u64), txt::OP_MUTEX_UNLOCK, |ctx| {
    let mutex = held!(MutexHandle, ctx, mutex);
    // A copy the host does not name holds nothing.
    let copy = module_copy(ctx).unwrap_or(0);
    mutex.unlock(copy)?;
    if let Some(held) = held_mutexes().get_mut(&copy) {
        held.retain(|other| !std::ptr::eq(other.as_ptr(), Arc::as_ptr(&mutex)));
    }
    Ok(())
});
