// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Cross-provider C-ABI payload for `BNDispatch.Queue` (`HOST.NativeHandle`).
//!
//! `bn_dispatch` owns the concrete queue implementation while `bn_web`
//! (`Server.UseQueue`) retains and submits work to it across `cdylib`
//! boundaries through a `#[repr(C)]` header + vtable.

use crate::catalog::generated::provider as txt;
use std::ffi::{CStr, c_void};
use std::sync::Arc;

use crate::abi_types::bn_ctx;
use crate::host::resolve_arc_ref;

/// Host ARC class name for `BNDispatch.Queue`.
pub const DISPATCH_QUEUE_ARC_CLASS: &CStr = crate::c_text!(txt::CLASS_QUEUE);

/// Magic tag identifying a valid [`SharedQueueHeader`] (`"BNQUEUE1"`).
const SHARED_QUEUE_MAGIC: u64 = 0x424E_5155_4555_4531;

/// Error returned when a `BNDispatch.Queue` rejects a submitted job (full or closed).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueueSubmitError;

/// C-ABI vtable for `BNDispatch.Queue` operations executed inside
/// `bn_dispatch`'s binary.
#[derive(Debug)]
#[repr(C)]
pub struct SharedQueueVtable {
    /// Increments an owned strong reference to the queue and returns an opaque
    /// pointer (or null on failure). Must be paired with `release`.
    pub retain: unsafe extern "C" fn(payload: *const c_void) -> *mut c_void,
    /// Releases a strong reference previously returned by `retain`.
    pub release: unsafe extern "C" fn(queue_ref: *mut c_void),
    /// Submits a one-shot job to `queue_ref`.
    ///
    /// Ownership of `user_data` transfers unconditionally to `submit`:
    /// it invokes either `run(user_data)` (on worker execution) or
    /// `cancel(user_data)` (on rejection, error, or cancellation) exactly once.
    /// Returns `0` when accepted and non-zero when rejected (e.g. full or closed).
    pub submit: unsafe extern "C" fn(
        queue_ref: *mut c_void,
        name_ptr: *const u8,
        name_len: usize,
        user_data: *mut c_void,
        run: unsafe extern "C" fn(*mut c_void),
        cancel: unsafe extern "C" fn(*mut c_void),
    ) -> i32,
}

/// `#[repr(C)]` header placed at offset 0 of every `BNDispatch.Queue` ARC
/// payload.
#[derive(Debug)]
#[repr(C)]
pub struct SharedQueueHeader {
    magic: u64,
    vtable: *const SharedQueueVtable,
}

impl SharedQueueHeader {
    /// Constructs a valid header bound to `vtable`.
    #[must_use]
    pub const fn new(vtable: &'static SharedQueueVtable) -> Self {
        Self {
            magic: SHARED_QUEUE_MAGIC,
            vtable: std::ptr::from_ref(vtable),
        }
    }
}

struct SharedQueueInner {
    queue_ref: *mut c_void,
    vtable: *const SharedQueueVtable,
}

#[allow(
    unsafe_code,
    reason = "queue_ref is an Arc-backed thread-safe queue handle owned by SharedQueueInner"
)]
// SAFETY: `queue_ref` is a retained strong reference to a thread-safe
// `BNDispatch.Queue` and `vtable` points to a `'static` vtable.
unsafe impl Send for SharedQueueInner {}

#[allow(
    unsafe_code,
    reason = "queue_ref is an Arc-backed thread-safe queue handle owned by SharedQueueInner"
)]
// SAFETY: all vtable operations (`submit`, `release`) are thread-safe.
unsafe impl Sync for SharedQueueInner {}

impl Drop for SharedQueueInner {
    #[allow(
        unsafe_code,
        reason = "C ABI: pairs retain with release when the last SharedQueueHandle drops"
    )]
    fn drop(&mut self) {
        if !self.queue_ref.is_null() && !self.vtable.is_null() && self.vtable.is_aligned() {
            // SAFETY: `self.vtable` was validated at retain time and points to a static vtable.
            let release = unsafe { (*self.vtable).release };
            // SAFETY: `self.queue_ref` was obtained from `retain` and is released once here.
            unsafe { release(self.queue_ref) };
        }
    }
}

/// Retained, thread-safe handle to a `BNDispatch.Queue` obtained across a
/// `cdylib` boundary.
#[derive(Clone)]
pub struct SharedQueueHandle {
    inner: Arc<SharedQueueInner>,
}

impl std::fmt::Debug for SharedQueueHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedQueueHandle").finish_non_exhaustive()
    }
}

impl SharedQueueHandle {
    /// Submits a one-shot closure to the underlying `BNDispatch.Queue`.
    ///
    /// # Errors
    ///
    /// Returns `Err(())` if the queue is full or closed.
    #[allow(
        unsafe_code,
        reason = "C ABI: boxes a Send + 'static closure and hands it to SharedQueueVtable::submit"
    )]
    pub fn submit<F: FnOnce() + Send + 'static>(
        &self,
        name: &str,
        job: F,
    ) -> Result<(), QueueSubmitError> {
        unsafe extern "C" fn run_boxed<F: FnOnce() + Send + 'static>(ptr: *mut c_void) {
            let typed = ptr.cast::<F>();
            if typed.is_null() || !typed.is_aligned() {
                return;
            }
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: `ptr` was allocated with `Box::into_raw` in `submit`
                // and ownership was transferred to the queue on `status == 0`.
                let boxed = unsafe { Box::from_raw(typed) };
                boxed();
            }))
            .unwrap_or_default();
        }

        unsafe extern "C" fn cancel_boxed<F: FnOnce() + Send + 'static>(ptr: *mut c_void) {
            let typed = ptr.cast::<F>();
            if typed.is_null() || !typed.is_aligned() {
                return;
            }
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: `ptr` was allocated with `Box::into_raw` in `submit`
                // and dropped unrun by the queue.
                drop(unsafe { Box::from_raw(typed) });
            }))
            .unwrap_or_default();
        }

        let raw_job = Box::into_raw(Box::new(job));
        let name_ptr = if name.is_empty() {
            std::ptr::null()
        } else {
            name.as_ptr()
        };
        // SAFETY: `self.inner.vtable` was validated at retain time and points to a static vtable.
        let submit_fn = unsafe { (*self.inner.vtable).submit };
        // SAFETY: `self.inner.queue_ref` is valid for the lifetime of `self.inner`.
        // Ownership of `raw_job` transfers unconditionally to `submit_fn`, which
        // invokes `run_boxed` or `cancel_boxed` exactly once.
        let status = unsafe {
            submit_fn(
                self.inner.queue_ref,
                name_ptr,
                name.len(),
                raw_job.cast::<c_void>(),
                run_boxed::<F>,
                cancel_boxed::<F>,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(QueueSubmitError)
        }
    }
}

/// Resolves and retains a `BNDispatch.Queue` handle via its C-ABI vtable.
#[allow(
    unsafe_code,
    reason = "C ABI: validates SharedQueueHeader magic and vtable before calling retain"
)]
#[must_use]
pub fn retain_shared_queue(ctx: &bn_ctx, handle: u64) -> Option<SharedQueueHandle> {
    let header = resolve_arc_ref::<SharedQueueHeader>(ctx, handle, DISPATCH_QUEUE_ARC_CLASS)?;
    if header.magic != SHARED_QUEUE_MAGIC || header.vtable.is_null() || !header.vtable.is_aligned()
    {
        return None;
    }
    // SAFETY: `header.magic` matched and `header.vtable` is non-null and aligned.
    let vtable = unsafe { &*header.vtable };
    let payload_ptr = std::ptr::from_ref(header).cast::<c_void>();
    // SAFETY: `payload_ptr` is the live ARC payload for `handle`.
    let queue_ref = unsafe { (vtable.retain)(payload_ptr) };
    if queue_ref.is_null() {
        return None;
    }
    Some(SharedQueueHandle {
        inner: Arc::new(SharedQueueInner {
            queue_ref,
            vtable: header.vtable,
        }),
    })
}
