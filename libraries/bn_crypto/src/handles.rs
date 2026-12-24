// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The eight `BNCrypto` handle classes as host ARC payloads
//! (`HOST.NativeHandle`). Each payload sits behind a `Mutex`; key material
//! is `Zeroizing`, so it is erased when the last reference goes.

use bn_core_crypto::catalog::generated::crypto as txt;
use std::ffi::c_void;

use bn_core_crypto::KeyEntry;
use bn_core_crypto::crypto_asymmetric::{PrivateKeyEntry, PublicKeyEntry};
use bn_core_crypto::crypto_hash::Hasher;
use bn_core_crypto::crypto_mac::MacStream;
use bn_core_crypto::crypto_secret::SecretKeyEntry;
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::arc::{ArcClass, publish_arc, with_arc};
use bn_provider_abi::define_arc_class;
use bn_provider_abi::shared_bytes::{
    destroy_shared_bytes, publish_shared_bytes, read_shared_bytes, shared_bytes_len,
    zeroize_shared_bytes,
};
use zeroize::Zeroizing;

use crate::outcome::{Done, Fail};

/// A `Bytes` or `Secret` buffer.
pub(crate) type Buffer = Zeroizing<Vec<u8>>;
/// A `Hasher`: `None` once `Finish` has taken its result.
pub(crate) type HasherSlot = Option<Hasher>;
/// A `MacStream`: `None` once `Finish` or `Verify` has taken its result.
pub(crate) type MacSlot = Option<MacStream>;

/// Destructor the host ARC invokes when the last `BNCrypto.Bytes` reference ends.
#[allow(
    unsafe_code,
    unreachable_pub,
    reason = "C ABI exported symbol reached by symbol name"
)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_crypto_bytes_destroy(payload: *mut c_void) {
    destroy_shared_bytes(payload);
}
define_arc_class!(
    pub(crate) SecretValue(Buffer),
    bn_provider_abi::c_text!(txt::CLASS_SECRET),
    bn_crypto_secret_destroy
);
define_arc_class!(
    pub(crate) KeyValue(KeyEntry),
    bn_provider_abi::c_text!(txt::CLASS_KEY),
    bn_crypto_key_destroy
);
define_arc_class!(
    pub(crate) SecretKeyValue(SecretKeyEntry),
    bn_provider_abi::c_text!(txt::CLASS_SECRET_KEY),
    bn_crypto_secret_key_destroy
);
define_arc_class!(
    pub(crate) PublicKeyValue(PublicKeyEntry),
    bn_provider_abi::c_text!(txt::CLASS_PUBLIC_KEY),
    bn_crypto_public_key_destroy
);
define_arc_class!(
    pub(crate) PrivateKeyValue(PrivateKeyEntry),
    bn_provider_abi::c_text!(txt::CLASS_PRIVATE_KEY),
    bn_crypto_private_key_destroy
);
define_arc_class!(
    pub(crate) HasherValue(HasherSlot),
    bn_provider_abi::c_text!(txt::CLASS_HASHER),
    bn_crypto_hasher_destroy
);
define_arc_class!(
    pub(crate) MacStreamValue(MacSlot),
    bn_provider_abi::c_text!(txt::CLASS_MAC_STREAM),
    bn_crypto_mac_stream_destroy
);

/// Registers `value` with the host ARC and returns its handle.
pub(crate) fn publish<T: ArcClass>(ctx: &bn_ctx, value: T) -> Done<u64> {
    publish_arc(ctx, value).ok_or_else(Fail::contract)
}

/// Runs `operation` on the payload of `handle`. A dead handle, one of
/// another class, or a payload whose earlier call panicked mid-change is a
/// broken contract.
pub(crate) fn with<T: ArcClass, R>(
    ctx: &bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut T) -> Done<R>,
) -> Done<R> {
    with_arc(ctx, handle, Fail::contract, operation)
}

/// A copy of the bytes of the `Bytes` handle, erased when dropped.
pub(crate) fn bytes(ctx: &bn_ctx, handle: u64) -> Done<Buffer> {
    read_shared_bytes(ctx, handle)
        .map(Zeroizing::new)
        .ok_or_else(Fail::contract)
}

/// The byte length of a `Bytes` handle.
pub(crate) fn bytes_len(ctx: &bn_ctx, handle: u64) -> Done<usize> {
    shared_bytes_len(ctx, handle).ok_or_else(Fail::contract)
}

/// Zeroizes a `Bytes` handle in place.
pub(crate) fn zeroize_bytes(ctx: &bn_ctx, handle: u64) -> Done<()> {
    if zeroize_shared_bytes(ctx, handle) {
        Ok(())
    } else {
        Err(Fail::contract())
    }
}

/// A new `Bytes` handle holding `data`.
pub(crate) fn new_bytes(ctx: &bn_ctx, data: Vec<u8>) -> Done<u64> {
    publish_shared_bytes(ctx, data).ok_or_else(Fail::contract)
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
