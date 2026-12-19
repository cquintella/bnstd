// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The `BNCrypto` native members (`BNCrypto.binding`, binding 2, ABI 0).
//! Every member is a thin boundary over `bn_core_crypto`: it reads its
//! handles and strings, calls the core, and publishes the result. A
//! `T OR Error` member reports a `CryptoFailure` as its `Error`; every other
//! member has a `stop` record, so any failure of its stops the program.
//! A `Verify*` member fails closed: a key it cannot use verifies nothing.

#![allow(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "C ABI callers own the argument and out-slot pointers"
)]

use std::ffi::c_char;

use bn_core_crypto::catalog::text as catalog;
use bn_core_crypto::crypto::{
    Aead, Argon2Params, KeyEntry, decode_hex, encode_hex, required_key_length, sha256_hex,
    sha512_hex,
};
use bn_core_crypto::crypto_asymmetric::{
    PrivateKeyEntry, PublicKeyEntry, bn_spki_fingerprint, fingerprint_operation,
    generate_private_entry,
};
use bn_core_crypto::crypto_hash::{HASH_SHA256, Hasher, bn_hash, bn_hash_file};
use bn_core_crypto::crypto_mac::{MAC_HMAC_SHA256, MacStream, bn_mac, bn_mac_verify};
use bn_core_crypto::crypto_secret::{
    SecretKeyEntry, compute_secret_key_id, rfc3394_key_unwrap, rfc3394_key_wrap,
};
use bn_core_crypto::locked_memory::LockedSecret;
use bn_core_crypto::{CryptoFailure, CryptoPolicy, crypto, crypto_csprng, crypto_encoding};
use bn_provider_abi::abi_types::bn_ctx;
use bn_provider_abi::host::{Outcome, export_status, export_void, export_with};
use zeroize::{Zeroize, Zeroizing};

use crate::files::{Input, Output};
use crate::handles::{
    BytesValue, HasherValue, KeyValue, MacStreamValue, PrivateKeyValue, PublicKeyValue,
    SecretKeyValue, SecretValue, bytes, key_material, new_bytes, new_secret_key, private_material,
    public_material, publish, secret_key_material, with,
};
use crate::outcome::{Done, Fail, boolean, context, count, host_text, optional_text, text};

/// The value an out-slot holds before the member writes its result.
trait Initial: Copy {
    const INITIAL: Self;
}

impl Initial for u64 {
    const INITIAL: Self = 0;
}

impl Initial for i64 {
    const INITIAL: Self = 0;
}

impl Initial for i32 {
    const INITIAL: Self = 0;
}

impl Initial for *mut c_char {
    const INITIAL: Self = std::ptr::null_mut();
}

/// One `T OR Error` export whose value travels through `out`.
macro_rules! member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty,)* out: *mut $out) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<$out> {
                let run = || -> Done<$out> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|fail| fail.report(ctx_ref))
            };
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { export_with(ctx, out, <$out as Initial>::INITIAL, body) }
        }
    };
}

/// One export with a `stop` record whose value travels through `out`.
macro_rules! stop_member {
    ($export:ident($($arg:ident: $ty:ty),*) -> $out:ty, |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty,)* out: *mut $out) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<$out> {
                let run = || -> Done<$out> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|fail| fail.stop(ctx_ref))
            };
            // SAFETY: the host passes a readable context and an out-slot for
            // this call.
            unsafe { export_with(ctx, out, <$out as Initial>::INITIAL, body) }
        }
    };
}

/// One `VOID OR Error` export.
macro_rules! void_member {
    ($export:ident($($arg:ident: $ty:ty),*), |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty),*) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<()> {
                let run = || -> Done<()> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|fail| fail.report(ctx_ref))
            };
            // SAFETY: the host passes a readable context for this call.
            unsafe { export_status(ctx, body) }
        }
    };
}

/// One `VOID` export with a `stop` record.
macro_rules! void_stop_member {
    ($export:ident($($arg:ident: $ty:ty),*), |$ctx:ident| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $($arg: $ty),*) -> i32 {
            let body = move |ctx_ref: Option<&bn_ctx>| -> Outcome<()> {
                let run = || -> Done<()> {
                    let $ctx = context(ctx_ref)?;
                    $body
                };
                run().map_err(|fail| fail.stop(ctx_ref))
            };
            // SAFETY: the host passes a readable context for this call.
            unsafe { export_status(ctx, body) }
        }
    };
}

/// One `VOID` export with no status (`Zeroize`): it cannot fail, so a
/// handle the host does not resolve leaves nothing to erase.
macro_rules! zeroize_member {
    ($export:ident($handle:ident), |$value:ident: $class:ty| $body:expr) => {
        #[allow(unsafe_code, reason = "C ABI exported symbol")]
        #[unsafe(no_mangle)]
        pub extern "C" fn $export(ctx: *const bn_ctx, $handle: u64) {
            let body = move |ctx_ref: Option<&bn_ctx>| {
                if let Some(ctx) = ctx_ref {
                    with(ctx, $handle, |$value: &mut $class| {
                        $body;
                        Ok(())
                    })
                    .ok();
                }
            };
            // SAFETY: the host passes a readable context for this call.
            unsafe { export_void(ctx, body) }
        }
    };
}

/// The per-call policy of an options record.
fn policy(allow_legacy: i32, fips_only: i32) -> CryptoPolicy {
    CryptoPolicy {
        allow_legacy: allow_legacy != 0,
        fips_only: fips_only != 0,
    }
}

/// A new `Hasher` of `alg`.
fn new_hasher(ctx: &bn_ctx, alg: i32) -> Done<u64> {
    let hasher = Hasher::new(alg)?;
    publish(ctx, HasherValue(Some(hasher)))
}

/// A new `MacStream` of `alg` keyed by the `SecretKey` handle.
fn new_mac_stream(ctx: &bn_ctx, key: u64, alg: i32) -> Done<u64> {
    let material = secret_key_material(ctx, key)?;
    let stream = MacStream::new(&material, alg)?;
    publish(ctx, MacStreamValue(Some(stream)))
}

/// A stream whose result was taken: a later call stops (`bncrypto.md`).
fn ended() -> Fail {
    Fail::contract()
}

/// A `SecretKey` entry of fresh material.
#[allow(
    clippy::needless_pass_by_value,
    reason = "takes the unlocked copy so it is erased as soon as it is locked"
)]
fn secret_key_entry(
    material: Zeroizing<Vec<u8>>,
    bits: usize,
    purpose: &str,
    alg: &str,
) -> SecretKeyEntry {
    SecretKeyEntry {
        material: LockedSecret::new(&material),
        bits,
        purpose: purpose.to_owned(),
        alg: alg.to_owned(),
        zeroized: false,
    }
}

/// `NewSecretKeyWith`: `bits` of OS entropy; `0` or a negative count is the
/// 256-bit default.
fn generate_secret_key(ctx: &bn_ctx, bits: i64, purpose: &str, alg: &str) -> Done<u64> {
    const DEFAULT_BITS: usize = 256;
    let bits = usize::try_from(bits)
        .ok()
        .filter(|bits| *bits != 0)
        .unwrap_or(DEFAULT_BITS);
    let length = i128::try_from(bits / 8).map_err(|_| Fail::contract())?;
    let material = Zeroizing::new(crypto_csprng::random_bytes(length)?);
    new_secret_key(ctx, secret_key_entry(material, bits, purpose, alg))
}

/// `UnwrapKey`/`UnwrapKeyWith`: `bits` of `0` or less records the length of
/// the unwrapped key.
fn unwrap_secret_key(
    ctx: &bn_ctx,
    kek: u64,
    wrapped: u64,
    bits: i64,
    purpose: &str,
    alg: &str,
) -> Done<u64> {
    let kek = secret_key_material(ctx, kek)?;
    let wrapped = bytes(ctx, wrapped)?;
    let material = rfc3394_key_unwrap(&kek, &wrapped)?;
    let bits = if bits <= 0 {
        material.len() * 8
    } else {
        usize::try_from(bits).map_err(|_| Fail::contract())?
    };
    new_secret_key(ctx, secret_key_entry(material, bits, purpose, alg))
}

// --- Hasher -------------------------------------------------------------------

member!(bn_crypto_hasher_new(alg: i32) -> u64, |ctx| new_hasher(ctx, alg));

member!(
    bn_crypto_hasher_new_fields(alg: i32, allow_legacy: i32, fips_only: i32) -> u64,
    |ctx| {
        policy(allow_legacy, fips_only).admits_hash(alg)?;
        new_hasher(ctx, alg)
    }
);

void_stop_member!(bn_crypto_hasher_update(hasher: u64, data: u64), |ctx| {
    let data = bytes(ctx, data)?;
    with(ctx, hasher, |value: &mut HasherValue| {
        value.0.as_mut().ok_or_else(ended)?.update(&data);
        Ok(())
    })
});

stop_member!(bn_crypto_hasher_finish(hasher: u64) -> u64, |ctx| {
    let digest = with(ctx, hasher, |value: &mut HasherValue| {
        Ok(value.0.take().ok_or_else(ended)?.finish())
    })?;
    new_bytes(ctx, digest)
});

// --- MacStream ----------------------------------------------------------------

member!(bn_crypto_mac_stream_new(key: u64) -> u64, |ctx| {
    new_mac_stream(ctx, key, MAC_HMAC_SHA256)
});

member!(
    bn_crypto_mac_stream_new_fields(key: u64, alg: i32, allow_legacy: i32, fips_only: i32) -> u64,
    |ctx| {
        policy(allow_legacy, fips_only).admits_mac(alg)?;
        new_mac_stream(ctx, key, alg)
    }
);

void_stop_member!(bn_crypto_mac_stream_update(stream: u64, data: u64), |ctx| {
    let data = bytes(ctx, data)?;
    with(ctx, stream, |value: &mut MacStreamValue| {
        value.0.as_mut().ok_or_else(ended)?.update(&data);
        Ok(())
    })
});

stop_member!(bn_crypto_mac_stream_finish(stream: u64) -> u64, |ctx| {
    let tag = with(ctx, stream, |value: &mut MacStreamValue| {
        Ok(value.0.take().ok_or_else(ended)?.finish())
    })?;
    new_bytes(ctx, tag)
});

stop_member!(bn_crypto_mac_stream_verify(stream: u64, tag: u64) -> i32, |ctx| {
    let tag = bytes(ctx, tag)?;
    with(ctx, stream, |value: &mut MacStreamValue| {
        Ok(boolean(value.0.take().ok_or_else(ended)?.verify(&tag)))
    })
});

// --- Bytes --------------------------------------------------------------------

stop_member!(bn_crypto_bytes_new() -> u64, |ctx| new_bytes(ctx, Vec::new()));

stop_member!(bn_crypto_bytes_length(data: u64) -> i64, |ctx| {
    with(ctx, data, |value: &mut BytesValue| count(value.0.len()))
});

stop_member!(bn_crypto_bytes_to_hex(data: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &encode_hex(&bytes(ctx, data)?))
});

member!(bn_crypto_bytes_to_text(data: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &crypto_encoding::bn_bytes_to_text(&bytes(ctx, data)?)?)
});

stop_member!(bn_crypto_bytes_to_base64(data: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &crypto_encoding::bn_base64_encode(&bytes(ctx, data)?))
});

stop_member!(bn_crypto_bytes_to_base64_url(data: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &crypto_encoding::bn_base64url_encode(&bytes(ctx, data)?))
});

zeroize_member!(bn_crypto_bytes_zeroize(data), |value: BytesValue| value
    .0
    .as_mut_slice()
    .zeroize());

stop_member!(bn_crypto_bytes_constant_time_equals(data: u64, other: u64) -> i32, |ctx| {
    let left = bytes(ctx, data)?;
    let right = bytes(ctx, other)?;
    Ok(boolean(crypto::constant_time_equals(&left, &right)))
});

// --- Secret -------------------------------------------------------------------

stop_member!(bn_crypto_secret_new() -> u64, |ctx| {
    publish(ctx, SecretValue(Zeroizing::new(Vec::new())))
});

stop_member!(bn_crypto_secret_length(secret: u64) -> i64, |ctx| {
    with(ctx, secret, |value: &mut SecretValue| count(value.0.len()))
});

stop_member!(bn_crypto_secret_to_bytes(secret: u64) -> u64, |ctx| {
    let copy = with(ctx, secret, |value: &mut SecretValue| Ok(value.0.to_vec()))?;
    new_bytes(ctx, copy)
});

stop_member!(bn_crypto_secret_constant_time_equals(secret: u64, other: u64) -> i32, |ctx| {
    let left = with(ctx, secret, |value: &mut SecretValue| Ok(value.0.clone()))?;
    let right = with(ctx, other, |value: &mut SecretValue| Ok(value.0.clone()))?;
    Ok(boolean(crypto::constant_time_equals(&left, &right)))
});

zeroize_member!(bn_crypto_secret_zeroize(secret), |value: SecretValue| value
    .0
    .as_mut_slice()
    .zeroize());

stop_member!(bn_crypto_new_secret(value: *const c_char) -> u64, |ctx| {
    let secret = Zeroizing::new(text(ctx, value)?.as_bytes().to_vec());
    publish(ctx, SecretValue(secret))
});

stop_member!(bn_crypto_secret_from_text(value: *const c_char) -> u64, |ctx| {
    let secret = Zeroizing::new(text(ctx, value)?.as_bytes().to_vec());
    publish(ctx, SecretValue(secret))
});

// --- Key ----------------------------------------------------------------------

stop_member!(bn_crypto_key_new() -> u64, |ctx| {
    publish(
        ctx,
        KeyValue(KeyEntry {
            algorithm: 0,
            material: LockedSecret::empty(),
            zeroized: true,
        }),
    )
});

// The algorithm is not secret: it survives `Zeroize`.
stop_member!(bn_crypto_key_algorithm(key: u64) -> i64, |ctx| {
    with(ctx, key, |value: &mut KeyValue| Ok(i64::from(value.0.algorithm)))
});

stop_member!(bn_crypto_key_length(key: u64) -> i64, |ctx| {
    with(ctx, key, |value: &mut KeyValue| {
        if value.0.zeroized {
            Ok(0)
        } else {
            count(value.0.material.len())
        }
    })
});

zeroize_member!(bn_crypto_key_zeroize(key), |value: KeyValue| {
    value.0.material.zeroize();
    value.0.zeroized = true;
});

// --- SecretKey ----------------------------------------------------------------

stop_member!(bn_crypto_secret_key_new() -> u64, |ctx| {
    new_secret_key(
        ctx,
        SecretKeyEntry {
            material: LockedSecret::empty(),
            bits: 0,
            purpose: String::new(),
            alg: String::new(),
            zeroized: true,
        },
    )
});

stop_member!(bn_crypto_secret_key_id(key: u64) -> *mut c_char, |ctx| {
    let id = with(ctx, key, |value: &mut SecretKeyValue| {
        Ok(compute_secret_key_id(&value.0.material))
    })?;
    host_text(ctx, &id)
});

stop_member!(bn_crypto_secret_key_bits(key: u64) -> i64, |ctx| {
    with(ctx, key, |value: &mut SecretKeyValue| {
        if value.0.zeroized { Ok(0) } else { count(value.0.bits) }
    })
});

stop_member!(bn_crypto_secret_key_length(key: u64) -> i64, |ctx| {
    with(ctx, key, |value: &mut SecretKeyValue| {
        if value.0.zeroized {
            Ok(0)
        } else {
            count(value.0.material.len())
        }
    })
});

stop_member!(bn_crypto_secret_key_purpose(key: u64) -> *mut c_char, |ctx| {
    let purpose = with(ctx, key, |value: &mut SecretKeyValue| Ok(value.0.purpose.clone()))?;
    host_text(ctx, &purpose)
});

stop_member!(bn_crypto_secret_key_algorithm(key: u64) -> *mut c_char, |ctx| {
    let alg = with(ctx, key, |value: &mut SecretKeyValue| Ok(value.0.alg.clone()))?;
    host_text(ctx, &alg)
});

// `ExportSecret("HEX")` exports the hexadecimal text; any other format the
// raw material. A zeroized key has nothing to export.
stop_member!(bn_crypto_secret_key_export_secret(key: u64, format: *const c_char) -> u64, |ctx| {
    let format = text(ctx, format)?;
    let material = secret_key_material(ctx, key)?;
    if format == catalog("secret.export.hex") {
        new_bytes(ctx, encode_hex(&material).into_bytes())
    } else {
        new_bytes(ctx, material.to_vec())
    }
});

zeroize_member!(
    bn_crypto_secret_key_zeroize(key),
    |value: SecretKeyValue| {
        value.0.material.as_mut_slice().zeroize();
        value.0.zeroized = true;
    }
);

stop_member!(bn_crypto_new_secret_key() -> u64, |ctx| {
    generate_secret_key(
        ctx,
        0,
        catalog("key.purpose.default"),
        catalog("key.alg.default"),
    )
});

stop_member!(
    bn_crypto_new_secret_key_with(bits: i64, purpose: *const c_char, alg: *const c_char) -> u64,
    |ctx| generate_secret_key(ctx, bits, text(ctx, purpose)?, text(ctx, alg)?)
);

stop_member!(bn_crypto_secret_key_from_bytes(data: u64, purpose: *const c_char) -> u64, |ctx| {
    let purpose = text(ctx, purpose)?;
    let material = bytes(ctx, data)?;
    let bits = material.len() * 8;
    new_secret_key(
        ctx,
        secret_key_entry(material, bits, purpose, catalog("key.alg.default")),
    )
});

stop_member!(bn_crypto_wrap_key(kek: u64, key: u64) -> u64, |ctx| {
    let kek = secret_key_material(ctx, kek)?;
    let key = secret_key_material(ctx, key)?;
    new_bytes(ctx, rfc3394_key_wrap(&kek, &key)?)
});

stop_member!(bn_crypto_unwrap_key(kek: u64, wrapped: u64) -> u64, |ctx| {
    const UNWRAP_KEY_BITS: i64 = 256;
    unwrap_secret_key(
        ctx,
        kek,
        wrapped,
        UNWRAP_KEY_BITS,
        catalog("key.purpose.default"),
        catalog("key.alg.default"),
    )
});

stop_member!(
    bn_crypto_unwrap_key_with(
        kek: u64,
        wrapped: u64,
        bits: i64,
        purpose: *const c_char,
        alg: *const c_char
    ) -> u64,
    |ctx| unwrap_secret_key(ctx, kek, wrapped, bits, text(ctx, purpose)?, text(ctx, alg)?)
);

// --- PublicKey ----------------------------------------------------------------

stop_member!(bn_crypto_public_key_new() -> u64, |ctx| {
    publish(
        ctx,
        PublicKeyValue(PublicKeyEntry {
            spki: Vec::new(),
            raw: Vec::new(),
            algorithm: 0,
            key_id: String::new(),
        }),
    )
});

stop_member!(bn_crypto_public_key_id(key: u64) -> *mut c_char, |ctx| {
    let id = with(ctx, key, |value: &mut PublicKeyValue| Ok(value.0.key_id.clone()))?;
    host_text(ctx, &id)
});

stop_member!(bn_crypto_public_key_algorithm(key: u64) -> i64, |ctx| {
    with(ctx, key, |value: &mut PublicKeyValue| Ok(i64::from(value.0.algorithm)))
});

/// The SPKI of the `PublicKey` handle; an empty key is a key failure of
/// `operation`.
fn spki(ctx: &bn_ctx, key: u64, operation: &'static str) -> Done<Vec<u8>> {
    let spki = with(ctx, key, |value: &mut PublicKeyValue| {
        Ok(value.0.spki.clone())
    })?;
    if spki.is_empty() {
        return Err(CryptoFailure::Key(operation).into());
    }
    Ok(spki)
}

member!(bn_crypto_public_key_fingerprint(key: u64, hash_alg: i32) -> *mut c_char, |ctx| {
    let spki = spki(ctx, key, fingerprint_operation())?;
    host_text(ctx, &bn_spki_fingerprint(&spki, hash_alg)?)
});

member!(bn_crypto_public_key_export_pem(key: u64) -> *mut c_char, |ctx| {
    let spki = spki(ctx, key, catalog("op.public_key_export_pem"))?;
    host_text(ctx, &bn_core_crypto::crypto_sign::bn_export_public_pem(&spki))
});

// --- PrivateKey ---------------------------------------------------------------

stop_member!(bn_crypto_private_key_new() -> u64, |ctx| {
    publish(
        ctx,
        PrivateKeyValue(PrivateKeyEntry {
            seed: LockedSecret::empty(),
            spki: Vec::new(),
            raw_public: Vec::new(),
            algorithm: 0,
            key_id: String::new(),
            zeroized: true,
        }),
    )
});

stop_member!(bn_crypto_private_key_id(key: u64) -> *mut c_char, |ctx| {
    let id = with(ctx, key, |value: &mut PrivateKeyValue| Ok(value.0.key_id.clone()))?;
    host_text(ctx, &id)
});

stop_member!(bn_crypto_private_key_algorithm(key: u64) -> i64, |ctx| {
    with(ctx, key, |value: &mut PrivateKeyValue| Ok(i64::from(value.0.algorithm)))
});

stop_member!(bn_crypto_private_key_public_key(key: u64) -> u64, |ctx| {
    let public = with(ctx, key, |value: &mut PrivateKeyValue| Ok(value.0.to_public_entry()))?;
    publish(ctx, PublicKeyValue(public))
});

member!(
    bn_crypto_private_key_export_pem(key: u64, format: i32, password: *const c_char) -> *mut c_char,
    |ctx| {
        let password = text(ctx, password)?;
        let (seed, algorithm) = private_material(ctx, key)?;
        let pem = bn_core_crypto::crypto_sign::bn_export_private_pem(
            &seed, algorithm, format, password,
        )?;
        host_text(ctx, &pem)
    }
);

member!(
    bn_crypto_private_key_export_pem_unencrypted(key: u64, format: i32) -> *mut c_char,
    |ctx| {
        let (seed, algorithm) = private_material(ctx, key)?;
        let pem = bn_core_crypto::crypto_sign::bn_export_private_pem_unencrypted(
            &seed, algorithm, format,
        )?;
        host_text(ctx, &pem)
    }
);

zeroize_member!(
    bn_crypto_private_key_zeroize(key),
    |value: PrivateKeyValue| {
        value.0.seed.as_mut_slice().zeroize();
        value.0.zeroized = true;
    }
);

// --- Checksum -----------------------------------------------------------------

stop_member!(bn_crypto_checksum_crc32(data: u64) -> i64, |ctx| {
    Ok(i64::from(crypto_encoding::bn_crc32(&bytes(ctx, data)?)))
});

stop_member!(bn_crypto_checksum_crc32c(data: u64) -> i64, |ctx| {
    Ok(i64::from(crypto_encoding::bn_crc32c(&bytes(ctx, data)?)))
});

stop_member!(bn_crypto_checksum_adler32(data: u64) -> i64, |ctx| {
    Ok(i64::from(crypto_encoding::bn_adler32(&bytes(ctx, data)?)))
});

// `INT64` carries the 64 bits of the digest unchanged.
stop_member!(bn_crypto_checksum_xx_hash64(data: u64) -> i64, |ctx| {
    let digest = crypto_encoding::bn_xxhash64(&bytes(ctx, data)?);
    Ok(i64::from_ne_bytes(digest.to_ne_bytes()))
});

// A file that cannot be read verifies nothing.
stop_member!(
    bn_crypto_checksum_verify_file_checksum(path: *const c_char, expected: *const c_char) -> i32,
    |ctx| {
        let path = text(ctx, path)?;
        let expected = text(ctx, expected)?;
        Ok(boolean(Input::open(ctx, path).is_ok_and(|mut input| {
            crypto_encoding::bn_verify_file_checksum(&mut input, expected)
        })))
    }
);

mod functions;
pub use functions::*;
