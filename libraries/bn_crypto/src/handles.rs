// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The eight `BNCrypto` handle classes as host ARC payloads
//! (`HOST.NativeHandle`). Each payload sits behind a `Mutex`; key material
//! is `Zeroizing`, so it is erased when the last reference goes.

use std::ffi::{CStr, c_void};
use std::sync::Mutex;

use bn_core_crypto::KeyEntry;
use bn_core_crypto::crypto_asymmetric::{PrivateKeyEntry, PublicKeyEntry};
use bn_core_crypto::crypto_hash::Hasher;
use bn_core_crypto::crypto_mac::MacStream;
use bn_core_crypto::crypto_secret::SecretKeyEntry;
use bn_provider_abi::abi_types::{BnLibraryDestructor, bn_ctx};
use bn_provider_abi::host::{destroy_arc_payload, register_arc_payload, resolve_arc_ref};
use zeroize::Zeroizing;

use crate::outcome::{Done, Fail};

/// A `Bytes` or `Secret` buffer.
pub(crate) type Buffer = Zeroizing<Vec<u8>>;
/// A `Hasher`: `None` once `Finish` has taken its result.
pub(crate) type HasherSlot = Option<Hasher>;
/// A `MacStream`: `None` once `Finish` or `Verify` has taken its result.
pub(crate) type MacSlot = Option<MacStream>;

/// One handle class: its ARC class name and the destructor the host calls.
pub(crate) trait Class: Sized + Send + 'static {
    const NAME: &'static CStr;
    const DESTROY: BnLibraryDestructor;
}

/// Declares the destructor export of a class and binds the class to it.
macro_rules! class {
    ($payload:ty, $wrapper:ident, $name:literal, $destroy:ident) => {
        /// The payload of one handle class.
        pub(crate) struct $wrapper(pub(crate) $payload);

        impl Class for $wrapper {
            const NAME: &'static CStr = $name;
            const DESTROY: BnLibraryDestructor = $destroy;
        }

        /// Destructor the host ARC calls when the last reference goes.
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $destroy(payload: *mut c_void) {
            std::panic::catch_unwind(|| destroy_arc_payload::<Mutex<$wrapper>>(payload))
                .unwrap_or_default();
        }
    };
}

class!(
    Buffer,
    BytesValue,
    c"BNCrypto.Bytes",
    bn_crypto_bytes_destroy
);
class!(
    Buffer,
    SecretValue,
    c"BNCrypto.Secret",
    bn_crypto_secret_destroy
);
class!(KeyEntry, KeyValue, c"BNCrypto.Key", bn_crypto_key_destroy);
class!(
    SecretKeyEntry,
    SecretKeyValue,
    c"BNCrypto.SecretKey",
    bn_crypto_secret_key_destroy
);
class!(
    PublicKeyEntry,
    PublicKeyValue,
    c"BNCrypto.PublicKey",
    bn_crypto_public_key_destroy
);
class!(
    PrivateKeyEntry,
    PrivateKeyValue,
    c"BNCrypto.PrivateKey",
    bn_crypto_private_key_destroy
);
class!(
    HasherSlot,
    HasherValue,
    c"BNCrypto.Hasher",
    bn_crypto_hasher_destroy
);
class!(
    MacSlot,
    MacStreamValue,
    c"BNCrypto.MacStream",
    bn_crypto_mac_stream_destroy
);

/// Registers `value` with the host ARC and returns its handle.
pub(crate) fn publish<T: Class>(ctx: &bn_ctx, value: T) -> Done<u64> {
    register_arc_payload(ctx, T::NAME, Mutex::new(value), T::DESTROY).ok_or_else(Fail::contract)
}

/// Runs `operation` on the payload of `handle`. A dead handle, one of
/// another class, or a payload whose earlier call panicked mid-change is a
/// broken contract.
pub(crate) fn with<T: Class, R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut T) -> Done<R>,
) -> Done<R> {
    let payload = resolve_arc_ref::<Mutex<T>>(ctx, handle, T::NAME).ok_or_else(Fail::contract)?;
    let mut guard = payload.lock().map_err(|_| Fail::contract())?;
    operation(&mut guard)
}

/// A copy of the bytes of the `Bytes` handle, erased when dropped.
pub(crate) fn bytes(ctx: &bn_ctx, handle: u64) -> Done<Buffer> {
    with(ctx, handle, |value: &mut BytesValue| Ok(value.0.clone()))
}

/// A new `Bytes` handle holding `data`.
pub(crate) fn new_bytes(ctx: &bn_ctx, data: Vec<u8>) -> Done<u64> {
    publish(ctx, BytesValue(Zeroizing::new(data)))
}

/// The material of the `Key` handle for `algorithm` (an `Alg` code), read by
/// `operation`: a zeroized key is `ZeroizedKey`, and a key made for another
/// algorithm is `WrongKeyType`, so material is never used under an algorithm
/// it was not made for (`bncrypto.md`, "Raw keys").
pub(crate) fn key_material(
    ctx: &bn_ctx,
    handle: u64,
    algorithm: i32,
    operation: &'static str,
) -> Done<Buffer> {
    with(ctx, handle, |value: &mut KeyValue| {
        if value.0.zeroized {
            Err(bn_core_crypto::CryptoFailure::ZeroizedKey.into())
        } else if value.0.algorithm != algorithm {
            Err(bn_core_crypto::CryptoFailure::WrongKeyType { operation }.into())
        } else {
            Ok(Zeroizing::new(value.0.material.to_vec()))
        }
    })
}

/// The material of the `SecretKey` handle; a zeroized key is `ZeroizedKey`.
pub(crate) fn secret_key_material(ctx: &bn_ctx, handle: u64) -> Done<Buffer> {
    with(ctx, handle, |value: &mut SecretKeyValue| {
        if value.0.zeroized {
            Err(bn_core_crypto::CryptoFailure::ZeroizedKey.into())
        } else {
            Ok(Zeroizing::new(value.0.material.to_vec()))
        }
    })
}

/// A new `SecretKey` handle.
pub(crate) fn new_secret_key(ctx: &bn_ctx, entry: SecretKeyEntry) -> Done<u64> {
    publish(ctx, SecretKeyValue(entry))
}

/// The seed and algorithm of the `PrivateKey` handle; a zeroized key is
/// `ZeroizedKey`.
pub(crate) fn private_material(ctx: &bn_ctx, handle: u64) -> Done<(Buffer, i32)> {
    with(ctx, handle, |value: &mut PrivateKeyValue| {
        if value.0.zeroized {
            Err(bn_core_crypto::CryptoFailure::ZeroizedKey.into())
        } else {
            Ok((Zeroizing::new(value.0.seed.to_vec()), value.0.algorithm))
        }
    })
}

/// The raw key and algorithm of the `PublicKey` handle.
pub(crate) fn public_material(ctx: &bn_ctx, handle: u64) -> Done<(Vec<u8>, i32)> {
    with(ctx, handle, |value: &mut PublicKeyValue| {
        Ok((value.0.raw.clone(), value.0.algorithm))
    })
}
