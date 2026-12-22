// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Shared host ARC handle lifecycle (`HOST.NativeHandle`) and out-slot
//! initialization for `bnstd` native providers.
//!
//! Providers keep class identities, payload types, and error catalogs local,
//! while sharing one audited implementation of registration, resolution,
//! mutex-guarded mutable access, lock-free immutable access, and panic-safe
//! exported destructors.

use std::ffi::{CStr, c_char};
use std::sync::Mutex;

use crate::abi_types::{BnLibraryDestructor, bn_ctx};
use crate::host::{register_arc_payload, resolve_arc_ref};

/// Default value an ABI out-slot holds until a provider writes its result.
pub trait InitialOut: Copy {
    const INITIAL: Self;
}

impl InitialOut for u64 {
    const INITIAL: Self = 0;
}

impl InitialOut for i64 {
    const INITIAL: Self = 0;
}

impl InitialOut for i32 {
    const INITIAL: Self = 0;
}

impl InitialOut for f64 {
    const INITIAL: Self = 0.0;
}

impl InitialOut for *mut c_char {
    const INITIAL: Self = std::ptr::null_mut();
}

/// A mutable host ARC handle class stored behind a [`Mutex`].
pub trait ArcClass: Sized + Send + 'static {
    const NAME: &'static CStr;
    const DESTROY: BnLibraryDestructor;
}

/// An immutable, lock-free host ARC handle class (`Send + Sync`, no [`Mutex`]).
pub trait ImmutableArcClass: Sized + Send + Sync + 'static {
    const NAME: &'static CStr;
    const DESTROY: BnLibraryDestructor;
}

/// Registers a mutable `ArcClass` payload with the host ARC.
#[must_use]
pub fn publish_arc<T: ArcClass>(ctx: &bn_ctx, value: T) -> Option<u64> {
    register_arc_payload(ctx, T::NAME, Mutex::new(value), T::DESTROY)
}

/// Resolves and locks a mutable `ArcClass` payload for `handle`.
///
/// # Errors
///
/// Calls `on_invalid` if the handle is dead, belongs to another class, or its
/// mutex was poisoned by a prior panic.
pub fn with_arc<T: ArcClass, R, E>(
    ctx: &bn_ctx,
    handle: u64,
    on_invalid: impl FnOnce() -> E,
    operation: impl FnOnce(&mut T) -> Result<R, E>,
) -> Result<R, E> {
    let Some(payload) = resolve_arc_ref::<Mutex<T>>(ctx, handle, T::NAME) else {
        return Err(on_invalid());
    };
    let Ok(mut guard) = payload.lock() else {
        return Err(on_invalid());
    };
    operation(&mut guard)
}

/// Resolves and locks two `ArcClass` payloads (which may alias the same handle)
/// in deterministic address order so concurrent calls never deadlock.
///
/// # Errors
///
/// Calls `on_invalid` if either handle is dead, belongs to another class, or
/// its mutex was poisoned by a prior panic.
pub fn with_two_arcs<T: ArcClass, R, E>(
    ctx: &bn_ctx,
    left: u64,
    right: u64,
    on_invalid: impl Fn() -> E,
    operation: impl FnOnce(&T, &T) -> Result<R, E>,
) -> Result<R, E> {
    let Some(left_payload) = resolve_arc_ref::<Mutex<T>>(ctx, left, T::NAME) else {
        return Err(on_invalid());
    };
    let Some(right_payload) = resolve_arc_ref::<Mutex<T>>(ctx, right, T::NAME) else {
        return Err(on_invalid());
    };
    if std::ptr::eq(left_payload, right_payload) {
        let Ok(both) = left_payload.lock() else {
            return Err(on_invalid());
        };
        return operation(&both, &both);
    }
    if std::ptr::from_ref(left_payload) < std::ptr::from_ref(right_payload) {
        let Ok(left_guard) = left_payload.lock() else {
            return Err(on_invalid());
        };
        let Ok(right_guard) = right_payload.lock() else {
            return Err(on_invalid());
        };
        operation(&left_guard, &right_guard)
    } else {
        let Ok(right_guard) = right_payload.lock() else {
            return Err(on_invalid());
        };
        let Ok(left_guard) = left_payload.lock() else {
            return Err(on_invalid());
        };
        operation(&left_guard, &right_guard)
    }
}

/// Registers an immutable `ImmutableArcClass` payload with the host ARC
/// without mutex wrapping.
#[must_use]
pub fn publish_immutable_arc<T: ImmutableArcClass>(ctx: &bn_ctx, value: T) -> Option<u64> {
    register_arc_payload(ctx, T::NAME, value, T::DESTROY)
}

/// Resolves an immutable `ImmutableArcClass` payload for `handle` lock-free.
///
/// # Errors
///
/// Calls `on_invalid` if the handle is dead or belongs to another class.
pub fn with_immutable_arc<T: ImmutableArcClass, R, E>(
    ctx: &bn_ctx,
    handle: u64,
    on_invalid: impl FnOnce() -> E,
    operation: impl FnOnce(&T) -> Result<R, E>,
) -> Result<R, E> {
    let Some(payload) = resolve_arc_ref::<T>(ctx, handle, T::NAME) else {
        return Err(on_invalid());
    };
    operation(payload)
}

/// Declares a mutable `ArcClass` wrapper struct and its panic-safe exported
/// `extern "C"` destructor symbol.
#[macro_export]
macro_rules! define_arc_class {
    ($vis:vis $wrapper:ident($payload:ty), $name:literal, $destroy:ident) => {
        /// Host ARC payload wrapper for a mutable native handle class.
        $vis struct $wrapper($vis $payload);

        impl $crate::arc::ArcClass for $wrapper {
            const NAME: &'static ::std::ffi::CStr = $name;
            const DESTROY: $crate::abi_types::BnLibraryDestructor = $destroy;
        }

        /// Destructor the host ARC invokes when the last handle reference ends.
        #[allow(
            unsafe_code,
            unreachable_pub,
            reason = "C ABI exported symbol reached by symbol name"
        )]
        #[unsafe(no_mangle)]
        pub extern "C" fn $destroy(payload: *mut ::std::ffi::c_void) {
            ::std::panic::catch_unwind(|| {
                $crate::host::destroy_arc_payload::<::std::sync::Mutex<$wrapper>>(payload);
            })
            .unwrap_or_default();
        }
    };
}

/// Declares an immutable, lock-free `ImmutableArcClass` wrapper struct and its
/// panic-safe exported `extern "C"` destructor symbol.
#[macro_export]
macro_rules! define_immutable_arc_class {
    ($vis:vis $wrapper:ident($payload:ty), $name:literal, $destroy:ident) => {
        /// Host ARC payload wrapper for an immutable, lock-free native handle class.
        $vis struct $wrapper($vis $payload);

        impl $crate::arc::ImmutableArcClass for $wrapper {
            const NAME: &'static ::std::ffi::CStr = $name;
            const DESTROY: $crate::abi_types::BnLibraryDestructor = $destroy;
        }

        /// Destructor the host ARC invokes when the last handle reference ends.
        #[allow(
            unsafe_code,
            unreachable_pub,
            reason = "C ABI exported symbol reached by symbol name"
        )]
        #[unsafe(no_mangle)]
        pub extern "C" fn $destroy(payload: *mut ::std::ffi::c_void) {
            ::std::panic::catch_unwind(|| {
                $crate::host::destroy_arc_payload::<$wrapper>(payload);
            })
            .unwrap_or_default();
        }
    };
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    struct DropCounter(Arc<AtomicUsize>);

    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    define_arc_class!(
        MutableProbe(DropCounter),
        c"BNTest.MutableProbe",
        bn_test_mutable_probe_destroy
    );

    define_immutable_arc_class!(
        ImmutableProbe(DropCounter),
        c"BNTest.ImmutableProbe",
        bn_test_immutable_probe_destroy
    );

    #[test]
    fn mutable_and_immutable_destructors_run_once_and_ignore_null() {
        let mut_drops = Arc::new(AtomicUsize::new(0));
        bn_test_mutable_probe_destroy(std::ptr::null_mut());
        assert_eq!(mut_drops.load(Ordering::SeqCst), 0);

        let probe_mut = MutableProbe(DropCounter(Arc::clone(&mut_drops)));
        let _ = &probe_mut.0;
        let raw_mut = Box::into_raw(Box::new(Mutex::new(probe_mut))).cast::<c_void>();
        assert_eq!(mut_drops.load(Ordering::SeqCst), 0);
        bn_test_mutable_probe_destroy(raw_mut);
        assert_eq!(mut_drops.load(Ordering::SeqCst), 1);

        let imm_drops = Arc::new(AtomicUsize::new(0));
        bn_test_immutable_probe_destroy(std::ptr::null_mut());
        assert_eq!(imm_drops.load(Ordering::SeqCst), 0);

        let probe_imm = ImmutableProbe(DropCounter(Arc::clone(&imm_drops)));
        let _ = &probe_imm.0;
        let raw_imm = Box::into_raw(Box::new(probe_imm)).cast::<c_void>();
        assert_eq!(imm_drops.load(Ordering::SeqCst), 0);
        bn_test_immutable_probe_destroy(raw_imm);
        assert_eq!(imm_drops.load(Ordering::SeqCst), 1);
    }
}
