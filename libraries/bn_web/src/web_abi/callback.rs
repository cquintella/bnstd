// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The BN functions a server calls: a filter or a route handler of `bni` or
//! of a compiled program.

use std::ffi::c_void;
use std::sync::Arc;

use bn_provider_abi::abi_types::{
    BnCallbackDropFn, BnCallbackError, BnCallbackFn, BnCallbackPayload, BnCallbackValue,
    BnCallbackValueKind, bn_ctx,
};
use bn_provider_abi::host::release_host_string;

pub(crate) struct SharedCallback {
    task: Option<BnCallbackFn>,
    context: *mut c_void,
    drop_context: BnCallbackDropFn,
}

// SAFETY: `SharedCallback` is constructed either by `bni` (thread-safe `HostEnv` +
// `Module` synchronized via `Mutex`/`Arc`) or by `bnc` (stateless trampoline
// function pointer with null context).
unsafe impl Send for SharedCallback {}
// SAFETY: same as `Send`.
unsafe impl Sync for SharedCallback {}

impl Drop for SharedCallback {
    fn drop(&mut self) {
        if let Some(drop_fn) = self.drop_context {
            drop_fn(self.context);
        }
    }
}

#[derive(Clone)]
pub(crate) struct CallbackHandler(pub(crate) Arc<SharedCallback>);

impl CallbackHandler {
    pub(crate) fn from_parts(
        task: Option<BnCallbackFn>,
        context: *mut c_void,
        drop_context: BnCallbackDropFn,
    ) -> Self {
        Self(Arc::new(SharedCallback {
            task,
            context,
            drop_context,
        }))
    }

    pub(crate) fn call(&self, ctx: Option<&bn_ctx>, req_handle: u64, resp_handle: u64) -> bool {
        let Some(task) = self.0.task else {
            return false;
        };
        let args = [
            BnCallbackValue {
                kind: BnCallbackValueKind::Handle,
                flags: 0,
                payload: BnCallbackPayload { handle: req_handle },
            },
            BnCallbackValue {
                kind: BnCallbackValueKind::Handle,
                flags: 0,
                payload: BnCallbackPayload {
                    handle: resp_handle,
                },
            },
        ];
        let Some(ctx) = ctx else {
            // Live worker thread under `bni`: pass null result/error slots so
            // `interp_callback_trampoline` never allocates an error string that
            // cannot be released without a host context.
            let status = task(
                self.0.context,
                args.as_ptr(),
                2,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            return status == 0;
        };
        let mut out = BnCallbackValue::null();
        let mut err = BnCallbackError::empty();
        let status = task(self.0.context, args.as_ptr(), 2, &raw mut out, &raw mut err);
        for text in err.texts() {
            release_host_string(ctx, text);
        }
        status == 0
    }
}
