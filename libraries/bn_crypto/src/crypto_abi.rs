// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI handle table for `BNCrypto.Bytes` in compiled binaries. The
//! interpreter keeps its own table in `bn_lib_crypto`; both hand out opaque
//! `u64` handles and neither observes the other. Digest and hex logic is not
//! duplicated here — it comes from [`crate::crypto`].

use std::collections::HashMap;
use std::ffi::c_char;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use zeroize::Zeroize;

use crate::crypto::{
    Aead, Argon2Params, argon2id, decode_hex, ed25519_public_key, ed25519_sign, ed25519_verify,
    encode_hex, hmac_sha256, hmac_verify, ml_dsa_keypair, ml_dsa_sign, ml_dsa_verify,
    ml_kem_decapsulate, ml_kem_encapsulate, ml_kem_keypair, open, p256_public_key, p256_sign,
    p256_verify, seal,
};
use crate::{c_str, c_string};

/// Returned by fallible entry points; `0` is success, mirroring the other
/// `bn_rt` ABIs.
pub(crate) const BN_CRYPTO_OK: i32 = 0;
pub(crate) const BN_CRYPTO_INVALID_ARGUMENT: i32 = 1;
pub(crate) const BN_CRYPTO_INVALID_HANDLE: i32 = 2;

use crate::counted::{Counted, Release};
use crate::crypto::KeyEntry;
pub use crate::crypto_bytes::{
    bytes, bytes_len, release_bytes, retain_bytes, store, with_buffers, zeroize_bytes,
};

#[derive(Default)]
struct Keys(Mutex<Counted<KeyEntry>>);

fn with_keys<T>(operation: impl FnOnce(&mut HashMap<u64, KeyEntry>) -> T) -> T {
    let keys = bn_core_copy::table::<Keys>();
    operation(&mut keys.0.lock().unwrap_or_else(PoisonError::into_inner).values)
}

fn store_key(algorithm: i32, material: zeroize::Zeroizing<Vec<u8>>) -> u64 {
    let handle = next_handle();
    bn_core_copy::table::<Keys>()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(handle, KeyEntry::new(algorithm, material));
    handle
}

/// The material of the `Key` `handle`: `Err(BN_CRYPTO_INVALID_HANDLE)` for an
/// unknown or released handle, and the `INVALID_ARGUMENT` `Error` of
/// `bncrypto.md` for a key erased with `Zeroize()`.
pub(crate) fn get_key_material(
    ctx: *const bn_abi::bn_ctx,
    handle: u64,
) -> Result<zeroize::Zeroizing<Vec<u8>>, i32> {
    let material = with_keys(|keys| {
        keys.get(&handle)
            .map(|entry| (!entry.zeroized).then(|| entry.material.clone()))
    });
    match material {
        Some(Some(material)) => Ok(material),
        Some(None) => Err(failed(
            ctx,
            &crate::crypto_error::CryptoFailure::ZeroizedKey,
        )),
        None => Err(BN_CRYPTO_INVALID_HANDLE),
    }
}

pub(crate) fn next_handle() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Stores the UTF-8 bytes of `text` and returns the handle. A null pointer or
/// an argument that is not a BN STRING is refused and returns no
/// handle (0), so a later use of it is `USE_AFTER_RELEASE`.
#[allow(unsafe_code)] // C ABI: STRING in, opaque handle out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_from_text(
    _ctx: *const bn_abi::bn_ctx,
    text: *const c_char,
) -> u64 {
    // Not a BN STRING: refused, no handle. An empty buffer here would become
    // an empty key or MAC key downstream.
    match c_str(text) {
        Some(text) => store(text.as_bytes().to_vec()),
        // No error record: `FromText` returns `Bytes`, not `OR Error`, so nothing
        // would read it, and a stale record could reach a later failure.
        None => 0,
    }
}

/// Decodes `text` as hex into a new buffer. Writes the handle through `out` and
/// returns [`BN_CRYPTO_OK`], or leaves `out` untouched and returns
/// [`BN_CRYPTO_INVALID_ARGUMENT`] when the string is not even-length hex.
#[allow(unsafe_code)] // C ABI: STRING in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_from_hex(
    ctx: *const bn_abi::bn_ctx,
    text: *const c_char,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(text) = c_str(text) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Utf8);
    };
    let Some(bytes) = decode_hex(text) else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Hex(text.to_owned()),
        );
    };
    let handle = store(bytes);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Byte length of `handle`, or `-1` when the handle is unknown.
#[allow(unsafe_code)] // C ABI: opaque handle in, length out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_length(_ctx: *const bn_abi::bn_ctx, handle: u64) -> i64 {
    with_buffers(|buffers| {
        buffers
            .get(&handle)
            .and_then(|bytes| i64::try_from(bytes.len()).ok())
            .unwrap_or(-1)
    })
}

/// Lowercase hex of `handle` as a freshly allocated NUL-terminated string,
/// owned by the caller. An unknown handle yields `""`.
#[allow(unsafe_code)] // C ABI: owned UTF-8 STRING.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_to_hex(
    _ctx: *const bn_abi::bn_ctx,
    handle: u64,
) -> *mut c_char {
    let hex = with_buffers(|buffers| buffers.get(&handle).map(|bytes| encode_hex(bytes)));
    c_string(&hex.unwrap_or_default())
}

/// One more binding holds `handle` (a copy). Handle 0 is the error case
/// of `Bytes OR Error`, which holds no buffer.
#[allow(unsafe_code)] // C ABI: opaque handle in, status out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_retain(_ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    if retain_bytes(handle) {
        BN_CRYPTO_OK
    } else {
        BN_CRYPTO_INVALID_HANDLE
    }
}

/// Drops one reference to `handle`. When the count reaches zero, the buffer
/// is freed. Returns [`BN_CRYPTO_INVALID_HANDLE`] when it was already released.
/// Handle 0 is the error case of `Bytes OR Error`.
#[allow(unsafe_code)] // C ABI: opaque handle in, status out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_release(_ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    if release_bytes(handle) {
        BN_CRYPTO_OK
    } else {
        BN_CRYPTO_INVALID_HANDLE
    }
}

/// Explicitly zeroizes the buffer memory in `handle`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_zeroize(_ctx: *const bn_abi::bn_ctx, handle: u64) -> i32 {
    if zeroize_bytes(handle) {
        BN_CRYPTO_OK
    } else {
        BN_CRYPTO_INVALID_HANDLE
    }
}

/// Compares two `Bytes` buffers in constant time without short-circuiting.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_bytes_constant_time_equals(
    _ctx: *const bn_abi::bn_ctx,
    a: u64,
    b: u64,
) -> i32 {
    let a_bytes = with_buffers(|buffers| buffers.get(&a).cloned());
    let b_bytes = with_buffers(|buffers| buffers.get(&b).cloned());
    match (a_bytes, b_bytes) {
        (Some(a_buf), Some(b_buf)) => {
            i32::from(crate::crypto::constant_time_equals(&a_buf, &b_buf))
        }
        _ => 0,
    }
}

pub use crate::crypto_asymmetric::*;
pub use crate::crypto_csprng::*;
pub use crate::crypto_encoding::*;
pub use crate::crypto_envelope::*;
pub use crate::crypto_file::*;
pub use crate::crypto_hash::*;
pub use crate::crypto_mac::*;
pub use crate::crypto_password::*;
pub use crate::crypto_secret_abi::*;
pub use crate::crypto_sign::*;

/// Algorithm selector shared with the backends: `0` is AES-256-GCM, `1` is
/// ChaCha20-Poly1305. Anything else is rejected.
/// Records `failure` for the emitted code's `Error` and returns the status.
pub(crate) fn failed(
    ctx: *const bn_abi::bn_ctx,
    failure: &crate::crypto_error::CryptoFailure,
) -> i32 {
    let _ = bn_abi::report_failure(
        ctx,
        failure.code(),
        failure.operation(),
        &failure.message(),
        &failure.cause(),
    );
    BN_CRYPTO_INVALID_ARGUMENT
}

fn algorithm(selector: i32) -> Option<Aead> {
    match selector {
        0 => Some(Aead::Aes256Gcm),
        1 => Some(Aead::ChaCha20Poly1305),
        _ => None,
    }
}

/// The four operands an AEAD call needs: key, nonce, message and AAD. Key,
/// nonce and message stay in `Zeroizing`, so these copies are erased when the call ends.
type AeadOperands = (
    zeroize::Zeroizing<Vec<u8>>,
    zeroize::Zeroizing<Vec<u8>>,
    zeroize::Zeroizing<Vec<u8>>,
    Vec<u8>,
);

/// The AEAD operands, or the status to return (see [`get_key_material`]).
fn borrow_aead(
    ctx: *const bn_abi::bn_ctx,
    key_handle: u64,
    b: u64,
    c: u64,
    d: u64,
) -> Result<AeadOperands, i32> {
    let key = get_key_material(ctx, key_handle)?;
    let (nonce, msg, aad) = with_buffers(|buffers| {
        Some((
            zeroize::Zeroizing::new(buffers.get(&b)?.to_vec()),
            zeroize::Zeroizing::new(buffers.get(&c)?.to_vec()),
            buffers.get(&d)?.to_vec(),
        ))
    })
    .ok_or(BN_CRYPTO_INVALID_HANDLE)?;
    Ok((key, nonce, msg, aad))
}

/// Seals `plaintext` under `key`/`nonce` with `aad`, storing the ciphertext and
/// its tag in a new buffer whose handle is written through `out`.
#[allow(unsafe_code)] // C ABI: opaque handles in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_seal(
    ctx: *const bn_abi::bn_ctx,
    selector: i32,
    key: u64,
    nonce: u64,
    plaintext: u64,
    aad: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(algorithm) = algorithm(selector) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    let (key, nonce, plaintext, aad) = match borrow_aead(ctx, key, nonce, plaintext, aad) {
        Ok(operands) => operands,
        Err(status) => return status,
    };
    let Some(sealed) = seal(algorithm, &key, &nonce, &plaintext, &aad) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Seal(algorithm));
    };
    let handle = store(sealed);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Verifies and opens `ciphertext`. A tag that does not verify returns
/// [`BN_CRYPTO_INVALID_ARGUMENT`] and writes nothing: there is no partial or
/// unauthenticated plaintext.
#[allow(unsafe_code)] // C ABI: opaque handles in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_open(
    ctx: *const bn_abi::bn_ctx,
    selector: i32,
    key: u64,
    nonce: u64,
    ciphertext: u64,
    aad: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(algorithm) = algorithm(selector) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    let (key, nonce, ciphertext, aad) = match borrow_aead(ctx, key, nonce, ciphertext, aad) {
        Ok(operands) => operands,
        Err(status) => return status,
    };
    let Some(plain) = open(algorithm, &key, &nonce, &ciphertext, &aad) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Open(algorithm));
    };
    let handle = store(plain);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// C ABI: `SealAesGcm(key, nonce, plaintext, aad) -> Bytes OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_seal_aes_gcm(
    ctx: *const bn_abi::bn_ctx,
    key: u64,
    nonce: u64,
    plaintext: u64,
    aad: u64,
    out: *mut u64,
) -> i32 {
    bn_rt_crypto_seal(ctx, 0, key, nonce, plaintext, aad, out)
}

/// C ABI: `SealChaCha20(key, nonce, plaintext, aad) -> Bytes OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_seal_chacha20(
    ctx: *const bn_abi::bn_ctx,
    key: u64,
    nonce: u64,
    plaintext: u64,
    aad: u64,
    out: *mut u64,
) -> i32 {
    bn_rt_crypto_seal(ctx, 1, key, nonce, plaintext, aad, out)
}

/// C ABI: `OpenAesGcm(key, nonce, ciphertext, aad) -> Bytes OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_open_aes_gcm(
    ctx: *const bn_abi::bn_ctx,
    key: u64,
    nonce: u64,
    ciphertext: u64,
    aad: u64,
    out: *mut u64,
) -> i32 {
    bn_rt_crypto_open(ctx, 0, key, nonce, ciphertext, aad, out)
}

/// C ABI: `OpenChaCha20(key, nonce, ciphertext, aad) -> Bytes OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_open_chacha20(
    ctx: *const bn_abi::bn_ctx,
    key: u64,
    nonce: u64,
    ciphertext: u64,
    aad: u64,
    out: *mut u64,
) -> i32 {
    bn_rt_crypto_open(ctx, 1, key, nonce, ciphertext, aad, out)
}

/// HMAC-SHA-256 over two buffers, storing the tag in a new buffer.
#[allow(unsafe_code)] // C ABI: opaque handles in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hmac(
    ctx: *const bn_abi::bn_ctx,
    key: u64,
    data: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let key = match get_key_material(ctx, key) {
        Ok(material) => material,
        Err(status) => return status,
    };
    let Some(data) = with_buffers(|buffers| {
        buffers
            .get(&data)
            .map(|b| zeroize::Zeroizing::new(b.to_vec()))
    }) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    let handle = store(hmac_sha256(&key, &data));
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// C ABI: `HmacSha256(key, data) -> Bytes`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_hmac_sha256(ctx: *const bn_abi::bn_ctx, key: u64, data: u64) -> u64 {
    let mut out = 0u64;
    let rc = bn_rt_crypto_hmac(ctx, key, data, &raw mut out);
    if rc == 0 { out } else { 0 }
}

/// Constant-time MAC verification. Returns `1` for a match, `0` otherwise, and
/// [`BN_CRYPTO_INVALID_HANDLE`] when a handle is unknown.
#[unsafe(no_mangle)]
#[allow(unsafe_code)] // C ABI: opaque handles in, boolean out.
pub extern "C" fn bn_rt_crypto_hmac_verify(
    ctx: *const bn_abi::bn_ctx,
    key: u64,
    data: u64,
    tag: u64,
) -> i32 {
    let key = match get_key_material(ctx, key) {
        Ok(material) => material,
        Err(status) => return status,
    };
    let Some((data, tag)) = with_buffers(|buffers| {
        Some((
            zeroize::Zeroizing::new(buffers.get(&data)?.to_vec()),
            buffers.get(&tag)?.to_vec(),
        ))
    }) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    i32::from(hmac_verify(&key, &data, &tag))
}

/// Argon2id over a password and salt with the three cost parameters, producing
/// a 32-byte tag. Parameters outside the algorithm's range are rejected rather
/// than clamped to something weaker.
#[allow(unsafe_code)] // C ABI: opaque handles in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_argon2id(
    ctx: *const bn_abi::bn_ctx,
    password: u64,
    salt: u64,
    memory_kib: i64,
    iterations: i64,
    parallelism: i64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let (Ok(memory_kib), Ok(iterations), Ok(parallelism)) = (
        u32::try_from(memory_kib),
        u32::try_from(iterations),
        u32::try_from(parallelism),
    ) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Argon2id);
    };
    let Some((password, salt)) = with_buffers(|buffers| {
        Some((
            zeroize::Zeroizing::new(buffers.get(&password)?.to_vec()),
            buffers.get(&salt)?.to_vec(),
        ))
    }) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    let Some(tag) = argon2id(
        &password,
        &salt,
        Argon2Params {
            secret: &[],
            associated_data: &[],
            memory_kib,
            iterations,
            parallelism,
            tag_length: 32,
        },
    ) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Argon2id);
    };
    let handle = store(tag);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Signature scheme selector: `0` is Ed25519, `1` is ECDSA P-256.
fn scheme(selector: i32) -> Option<bool> {
    match selector {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

/// Public key for a private key handle, under the selected scheme.
#[allow(unsafe_code)] // C ABI: opaque handle in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_public_key(
    ctx: *const bn_abi::bn_ctx,
    selector: i32,
    private_key: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(ed25519) = scheme(selector) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    let private_key = match get_key_material(ctx, private_key) {
        Ok(material) => material,
        Err(status) => return status,
    };
    let derived = if ed25519 {
        ed25519_public_key(&private_key)
    } else {
        p256_public_key(&private_key)
    };
    let Some(public_key) = derived else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Key(if ed25519 {
                "BNCrypto.Ed25519PublicKey"
            } else {
                "BNCrypto.EcdsaP256PublicKey"
            }),
        );
    };
    let handle = store(public_key);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Signs `message` under the selected scheme. Both schemes are deterministic.
#[allow(unsafe_code)] // C ABI: opaque handles in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_sign(
    ctx: *const bn_abi::bn_ctx,
    selector: i32,
    private_key: u64,
    message: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(ed25519) = scheme(selector) else {
        return BN_CRYPTO_INVALID_ARGUMENT;
    };
    let private_key = match get_key_material(ctx, private_key) {
        Ok(material) => material,
        Err(status) => return status,
    };
    let Some(message) = with_buffers(|buffers| buffers.get(&message).cloned()) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    let signed = if ed25519 {
        ed25519_sign(&private_key, &message)
    } else {
        p256_sign(&private_key, &message)
    };
    let Some(signature) = signed else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Key(if ed25519 {
                "BNCrypto.Ed25519Sign"
            } else {
                "BNCrypto.EcdsaP256Sign"
            }),
        );
    };
    let handle = store(signature);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Verifies a signature. Returns `1` for a valid signature and `0` for anything
/// else — a malformed key, a tampered message, or a signature from another key.
#[allow(unsafe_code)] // C ABI: opaque handles in, boolean out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_verify(
    _ctx: *const bn_abi::bn_ctx,
    selector: i32,
    public_key: u64,
    message: u64,
    signature: u64,
) -> i32 {
    let Some(ed25519) = scheme(selector) else {
        return 0;
    };
    let Some((public_key, message, signature)) = with_buffers(|buffers| {
        Some((
            buffers.get(&public_key)?.clone(),
            buffers.get(&message)?.clone(),
            buffers.get(&signature)?.clone(),
        ))
    }) else {
        return 0;
    };
    i32::from(if ed25519 {
        ed25519_verify(&public_key, &message, &signature)
    } else {
        p256_verify(&public_key, &message, &signature)
    })
}

/// C ABI: `Ed25519PublicKey(private_key) -> PublicKey OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_ed25519_public_key(
    ctx: *const bn_abi::bn_ctx,
    private_key: u64,
    out: *mut u64,
) -> i32 {
    bn_rt_crypto_public_key(ctx, 0, private_key, out)
}

/// C ABI: `EcdsaP256PublicKey(private_key) -> PublicKey OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_p256_public_key(
    ctx: *const bn_abi::bn_ctx,
    private_key: u64,
    out: *mut u64,
) -> i32 {
    bn_rt_crypto_public_key(ctx, 1, private_key, out)
}

/// C ABI: `Ed25519Sign(private_key, message) -> Bytes OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_ed25519_sign(
    ctx: *const bn_abi::bn_ctx,
    private_key: u64,
    message: u64,
    out: *mut u64,
) -> i32 {
    bn_rt_crypto_sign(ctx, 0, private_key, message, out)
}

/// C ABI: `EcdsaP256Sign(private_key, message) -> Bytes OR Error`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_p256_sign(
    ctx: *const bn_abi::bn_ctx,
    private_key: u64,
    message: u64,
    out: *mut u64,
) -> i32 {
    bn_rt_crypto_sign(ctx, 1, private_key, message, out)
}

/// C ABI: `Ed25519Verify(public_key, message, signature) -> BOOLEAN`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_ed25519_verify(
    ctx: *const bn_abi::bn_ctx,
    public_key: u64,
    message: u64,
    signature: u64,
) -> i32 {
    bn_rt_crypto_verify(ctx, 0, public_key, message, signature)
}

/// C ABI: `EcdsaP256Verify(public_key, message, signature) -> BOOLEAN`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_p256_verify(
    ctx: *const bn_abi::bn_ctx,
    public_key: u64,
    message: u64,
    signature: u64,
) -> i32 {
    bn_rt_crypto_verify(ctx, 1, public_key, message, signature)
}

/// ML-KEM-768 key pair from a 64-byte seed handle, as `publicKey || seed`.
#[allow(unsafe_code)] // C ABI: opaque handle in, two opaque handles out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_kem_keypair(
    ctx: *const bn_abi::bn_ctx,
    seed: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let seed = match get_key_material(ctx, seed) {
        Ok(material) => material,
        Err(status) => return status,
    };
    let Some((mut public_key, private_key)) = ml_kem_keypair(&seed) else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Seed("BNCrypto.MlKemKeypair"),
        );
    };
    public_key.extend_from_slice(&private_key);
    let handle = store(public_key);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Encapsulates with fresh randomness, as `ciphertext || sharedSecret`.
#[allow(unsafe_code)] // C ABI: opaque handle in, two opaque handles out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_kem_encapsulate(
    ctx: *const bn_abi::bn_ctx,
    public_key: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(public_key) = with_buffers(|buffers| buffers.get(&public_key).cloned()) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    let Some((mut ciphertext, secret)) = ml_kem_encapsulate(&public_key) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::EncapsulationKey);
    };
    ciphertext.extend_from_slice(&secret);
    let handle = store(ciphertext);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Recovers the shared secret from a ciphertext.
#[allow(unsafe_code)] // C ABI: opaque handles in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_kem_decapsulate(
    ctx: *const bn_abi::bn_ctx,
    private_key: u64,
    ciphertext: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let private_key = match get_key_material(ctx, private_key) {
        Ok(material) => material,
        Err(status) => return status,
    };
    let Some(ciphertext) = with_buffers(|buffers| buffers.get(&ciphertext).cloned()) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    let Some(secret) = ml_kem_decapsulate(&private_key, &ciphertext) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Decapsulate);
    };
    let handle = store(secret);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// ML-DSA-65 key pair from a 32-byte seed handle, as `verifyingKey || seed`.
#[allow(unsafe_code)] // C ABI: opaque handle in, two opaque handles out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_dsa_keypair(
    ctx: *const bn_abi::bn_ctx,
    seed: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let seed = match get_key_material(ctx, seed) {
        Ok(material) => material,
        Err(status) => return status,
    };
    let Some((mut public_key, private_key)) = ml_dsa_keypair(&seed) else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Seed("BNCrypto.MlDsaKeypair"),
        );
    };
    public_key.extend_from_slice(&private_key);
    let handle = store(public_key);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// ML-DSA-65 signature.
#[allow(unsafe_code)] // C ABI: opaque handles in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_dsa_sign(
    ctx: *const bn_abi::bn_ctx,
    private_key: u64,
    message: u64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let private_key = match get_key_material(ctx, private_key) {
        Ok(material) => material,
        Err(status) => return status,
    };
    let Some(message) = with_buffers(|buffers| buffers.get(&message).cloned()) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    let Some(signature) = ml_dsa_sign(&private_key, &message) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::SigningKey);
    };
    let handle = store(signature);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Verifies an ML-DSA-65 signature. `1` for valid, `0` for anything else.
#[allow(unsafe_code)] // C ABI: opaque handles in, boolean out.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_dsa_verify(
    _ctx: *const bn_abi::bn_ctx,
    public_key: u64,
    message: u64,
    signature: u64,
) -> i32 {
    let Some((public_key, message, signature)) = with_buffers(|buffers| {
        Some((
            buffers.get(&public_key)?.clone(),
            buffers.get(&message)?.clone(),
            buffers.get(&signature)?.clone(),
        ))
    }) else {
        return 0;
    };
    i32::from(ml_dsa_verify(&public_key, &message, &signature))
}

/// A sub-range of a buffer. Out-of-range is rejected rather than clamped, so a
/// bad offset can never yield a short buffer that looks like a key.
#[allow(unsafe_code)] // C ABI: opaque handle in, opaque handle out through `out`.
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_slice(
    ctx: *const bn_abi::bn_ctx,
    data: u64,
    start: i64,
    length: i64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Some(data) = with_buffers(|buffers| buffers.get(&data).cloned()) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    let range = usize::try_from(start)
        .ok()
        .zip(usize::try_from(length).ok())
        .and_then(|(from, count)| Some((from, from.checked_add(count)?)))
        .filter(|(_, end)| *end <= data.len());
    let Some((start, end)) = range else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Slice {
                start,
                length,
                size: data.len(),
            },
        );
    };
    let handle = store(data[start..end].to_vec());
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Generates a CSPRNG nonce suitable for `algorithm` and stores it in a new buffer.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_generate_nonce(
    ctx: *const bn_abi::bn_ctx,
    algorithm: i64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Ok(algorithm) = i32::try_from(algorithm) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Algorithm(-1));
    };
    let nonce = match crate::crypto::generate_nonce(algorithm) {
        Ok(n) => n,
        Err(err) => return failed(ctx, &err),
    };
    let handle = store(nonce);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Generates a new cryptographic key for `algorithm` using OS entropy.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_generate_key(
    ctx: *const bn_abi::bn_ctx,
    algorithm: i64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Ok(algorithm) = i32::try_from(algorithm) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Algorithm(-1));
    };
    let material = match crate::crypto::generate_key_material(algorithm) {
        Ok(m) => m,
        Err(err) => return failed(ctx, &err),
    };
    let handle = store_key(algorithm, material);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// Imports raw key material from `material_handle` as a `Key` for `algorithm`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_import_key(
    ctx: *const bn_abi::bn_ctx,
    material_handle: u64,
    algorithm: i64,
    out: *mut u64,
) -> i32 {
    if out.is_null() {
        return BN_CRYPTO_INVALID_ARGUMENT;
    }
    let Ok(algorithm) = i32::try_from(algorithm) else {
        return failed(ctx, &crate::crypto_error::CryptoFailure::Algorithm(-1));
    };
    let Some(expected_len) = crate::crypto::required_key_length(algorithm) else {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::Algorithm(algorithm),
        );
    };
    let Some(raw_bytes) = with_buffers(|b| b.get(&material_handle).cloned()) else {
        return BN_CRYPTO_INVALID_HANDLE;
    };
    if raw_bytes.len() != expected_len {
        return failed(
            ctx,
            &crate::crypto_error::CryptoFailure::KeyLength {
                expected: expected_len,
                actual: raw_bytes.len(),
            },
        );
    }
    let handle = store_key(algorithm, raw_bytes);
    // SAFETY: the pointer was checked non-null and points at a writable slot the caller allocated.
    unsafe { *out = handle };
    BN_CRYPTO_OK
}

/// The byte length of `key_handle`; 0 once zeroized (as `bni`). A released
/// handle is `USE_AFTER_RELEASE`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_key_length(_ctx: *const bn_abi::bn_ctx, key_handle: u64) -> i64 {
    with_keys(|keys| {
        keys.get(&key_handle).map(|entry| {
            if entry.zeroized {
                0
            } else {
                i64::try_from(entry.material.len()).unwrap_or(i64::MAX)
            }
        })
    })
    .unwrap_or_else(|| crate::arc_abi::abort_use_after_release())
}

/// The algorithm constant of `key_handle`. A released handle is `USE_AFTER_RELEASE`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_key_algorithm(_ctx: *const bn_abi::bn_ctx, key_handle: u64) -> i64 {
    // The algorithm is not secret: it survives Zeroize (as `bni`).
    with_keys(|keys| {
        keys.get(&key_handle)
            .map(|entry| i64::from(entry.algorithm))
    })
    .unwrap_or_else(|| crate::arc_abi::abort_use_after_release())
}

/// Explicitly zeroizes the key material in `key_handle`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_key_zeroize(_ctx: *const bn_abi::bn_ctx, key_handle: u64) -> i32 {
    with_keys(|keys| {
        if let Some(entry) = keys.get_mut(&key_handle) {
            entry.material.zeroize();
            entry.zeroized = true;
            BN_CRYPTO_OK
        } else {
            BN_CRYPTO_INVALID_HANDLE
        }
    })
}

/// Retains a reference to `key_handle`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_key_retain(_ctx: *const bn_abi::bn_ctx, key_handle: u64) -> i32 {
    if key_handle == 0 {
        return BN_CRYPTO_OK;
    }
    let held = bn_core_copy::table::<Keys>()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(key_handle);
    if held {
        BN_CRYPTO_OK
    } else {
        BN_CRYPTO_INVALID_HANDLE
    }
}

/// Releases a reference to `key_handle`. When refcount drops to 0, zeroizes and frees the key.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_key_release(_ctx: *const bn_abi::bn_ctx, key_handle: u64) -> i32 {
    if key_handle == 0 {
        return BN_CRYPTO_OK;
    }
    let released = bn_core_copy::table::<Keys>()
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .release(key_handle);
    match released {
        Release::Last(mut entry) => {
            entry.material.zeroize();
            BN_CRYPTO_OK
        }
        Release::Held => BN_CRYPTO_OK,
        Release::Unknown => BN_CRYPTO_INVALID_HANDLE,
    }
}

/// The key material of `handle` for a MAC or a derivation: a `SecretKey`, a
/// raw `Key` or a `Bytes`. A zeroized key is `ZeroizedKey`
/// (`INVALID_ARGUMENT`); a handle that is none of them is a key failure of
/// `operation`. One rule for every caller, so each records its failure.
pub(crate) fn any_key_material(
    handle: u64,
    operation: &'static str,
) -> Result<zeroize::Zeroizing<Vec<u8>>, crate::crypto_error::CryptoFailure> {
    use crate::crypto_error::CryptoFailure;
    let secret = crate::crypto_secret_abi::with_secret_keys(|keys| {
        keys.get(&handle)
            .map(|entry| (!entry.zeroized).then(|| entry.material.clone()))
    });
    if let Some(found) = secret {
        return found.ok_or(CryptoFailure::ZeroizedKey);
    }
    let raw = with_keys(|keys| {
        keys.get(&handle)
            .map(|entry| (!entry.zeroized).then(|| entry.material.clone()))
    });
    if let Some(found) = raw {
        return found.ok_or(CryptoFailure::ZeroizedKey);
    }
    with_buffers(|buffers| buffers.get(&handle).cloned()).ok_or(CryptoFailure::Key(operation))
}

#[cfg(test)]
#[path = "crypto_abi_tests.rs"]
mod tests;
