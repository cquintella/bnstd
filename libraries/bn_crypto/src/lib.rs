#![allow(clippy::not_unsafe_ptr_arg_deref)] // C ABI exports validate nullable out-pointers.
#![allow(clippy::single_match_else)]
#![allow(clippy::cast_precision_loss)]
#![allow(clippy::missing_panics_doc)]
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::must_use_candidate)]
// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Basic Next `BNCrypto` standard library native implementation.

#![allow(
    unreachable_pub,
    clippy::allow_attributes_without_reason,
    clippy::let_underscore_must_use,
    clippy::string_slice,
    clippy::expect_used,
    clippy::panic,
    reason = "DEC-55: native"
)]

pub use bn_abi;
pub use bn_rt::*;

pub mod catalog;
pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/module_constants.rs"));
}

#[allow(unsafe_code)]
pub(crate) fn arc_register<T>(
    ctx: *const bn_abi::bn_ctx,
    class: &std::ffi::CStr,
    destructor: extern "C" fn(*mut std::ffi::c_void),
    value: T,
) -> u64 {
    if ctx.is_null() {
        return 0;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return 0;
    }
    let payload = Box::into_raw(Box::new(value)).cast::<std::ffi::c_void>();
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_register = unsafe { (*host).arc_register };
    let id = arc_register(host_context, class.as_ptr(), payload, Some(destructor));
    if id == 0 {
        destructor(payload);
    }
    id
}

#[allow(unsafe_code)]
pub(crate) fn arc_resolve<'a, T>(
    ctx: *const bn_abi::bn_ctx,
    class: &std::ffi::CStr,
    handle: u64,
) -> Option<&'a T> {
    if ctx.is_null() || handle == 0 {
        return None;
    }
    // SAFETY: `ctx` was checked non-null.
    let host = unsafe { (*ctx).host };
    if host.is_null() {
        return None;
    }
    // SAFETY: `ctx` was checked non-null.
    let host_context = unsafe { (*ctx).host_context };
    // SAFETY: `host` was checked non-null.
    let arc_resolve = unsafe { (*host).arc_resolve };
    let ptr = arc_resolve(host_context, handle, class.as_ptr());
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `ptr` was registered for `T` under `class`.
        Some(unsafe { &*ptr.cast::<T>() })
    }
}

pub mod crypto;
pub mod crypto_abi;
pub mod crypto_asymmetric;
mod crypto_bytes;
pub mod crypto_csprng;
pub mod crypto_encoding;
pub mod crypto_envelope;
pub mod crypto_error;
pub mod crypto_file;
pub mod crypto_hash;
pub mod crypto_mac;
pub mod crypto_password;
pub mod crypto_policy;
pub mod crypto_secret_abi;
pub mod crypto_sign;

pub use crypto::{bn_rt_crypto_sha256, bn_rt_crypto_sha512};
pub use crypto_abi::*;

/// The library name in `IMPORT BNCrypto`.
pub const LIBRARY_NAME: &str = "BNCrypto";
/// Path of the binding descriptor relative to `modules/bn`.
pub const BINDING_PATH: &str = "BNCrypto.binding";
/// Embedded binding descriptor text.
pub const BINDING_TEXT: &str = include_str!("../../../modules/bn/BNCrypto.binding");

/// Generated thunks for `BNCrypto`.
#[allow(
    non_snake_case,
    unsafe_code,
    reason = "generated thunks match BN names and dereference marshalled pointers"
)]
pub mod thunks {
    include!(concat!(env!("OUT_DIR"), "/crypto_thunks.rs"));
}
