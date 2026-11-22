// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! C ABI handle table for `BNCrypto.Secret` and `BNCrypto.SecretKey` in compiled binaries.

use std::ffi::{CStr, c_char, c_void};
use std::sync::{Mutex, PoisonError};

use aes_gcm::aes::cipher::{BlockDecrypt, BlockEncrypt};
use aes_gcm::aes::{Aes128, Aes192, Aes256};
use bn_abi::bn_ctx;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

use crate::crypto_abi::{BN_CRYPTO_INVALID_HANDLE, BN_CRYPTO_OK, store};
use crate::crypto_error::CryptoFailure;
use crate::{c_str, c_string};

/// `KeyId` for `SecretKey`: SHA-256 of `("BNC-KEYID\0" || raw_bytes)` formatted as 64-character lowercase hex.
#[must_use]
pub fn compute_secret_key_id(material: &[u8]) -> String {
    crate::crypto::encode_hex(&secret_key_id_bytes(material))
}

/// The 32 bytes of a `SecretKey`'s `KeyId` (the digest `Id()` writes as hex):
/// what the KEYID section of a `BNC1` envelope holds.
#[must_use]
pub fn secret_key_id_bytes(material: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"BNC-KEYID\0");
    hasher.update(material);
    hasher.finalize().into()
}

const RFC3394_IV: [u8; 8] = [0xA6, 0xA6, 0xA6, 0xA6, 0xA6, 0xA6, 0xA6, 0xA6];

enum AesCipher {
    Aes128(Aes128),
    Aes192(Aes192),
    Aes256(Aes256),
}

impl AesCipher {
    fn new(kek: &[u8]) -> Option<Self> {
        use aes_gcm::aes::cipher::KeyInit;
        match kek.len() {
            16 => Aes128::new_from_slice(kek).ok().map(AesCipher::Aes128),
            24 => Aes192::new_from_slice(kek).ok().map(AesCipher::Aes192),
            32 => Aes256::new_from_slice(kek).ok().map(AesCipher::Aes256),
            _ => None,
        }
    }

    fn encrypt_block(&self, block: &mut [u8; 16]) {
        let b = aes_gcm::aes::cipher::generic_array::GenericArray::from_mut_slice(block);
        match self {
            AesCipher::Aes128(c) => c.encrypt_block(b),
            AesCipher::Aes192(c) => c.encrypt_block(b),
            AesCipher::Aes256(c) => c.encrypt_block(b),
        }
    }

    fn decrypt_block(&self, block: &mut [u8; 16]) {
        let b = aes_gcm::aes::cipher::generic_array::GenericArray::from_mut_slice(block);
        match self {
            AesCipher::Aes128(c) => c.decrypt_block(b),
            AesCipher::Aes192(c) => c.decrypt_block(b),
            AesCipher::Aes256(c) => c.decrypt_block(b),
        }
    }
}

/// RFC 3394 AES Key Wrap.
#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn rfc3394_key_wrap(kek: &[u8], key_data: &[u8]) -> Result<Vec<u8>, CryptoFailure> {
    let cipher = AesCipher::new(kek).ok_or(CryptoFailure::KeyLength {
        expected: 32,
        actual: kek.len(),
    })?;
    if key_data.len() < 16 || !key_data.len().is_multiple_of(8) {
        return Err(CryptoFailure::KeyWrapLength);
    }
    let n = key_data.len() / 8;
    let mut a = RFC3394_IV;
    let mut r: Vec<[u8; 8]> = Vec::with_capacity(n);
    for chunk in key_data.chunks_exact(8) {
        let mut block = [0u8; 8];
        block.copy_from_slice(chunk);
        r.push(block);
    }

    let mut buf = [0u8; 16];
    for j in 0..6 {
        for i in 1..=n {
            buf[..8].copy_from_slice(&a);
            buf[8..].copy_from_slice(&r[i - 1]);
            cipher.encrypt_block(&mut buf);
            let t = (n * j + i) as u64;
            let mut msb = [0u8; 8];
            msb.copy_from_slice(&buf[..8]);
            let msb_int = u64::from_be_bytes(msb) ^ t;
            a = msb_int.to_be_bytes();
            r[i - 1].copy_from_slice(&buf[8..]);
        }
    }

    let mut out = Vec::with_capacity((n + 1) * 8);
    out.extend_from_slice(&a);
    for block in r {
        out.extend_from_slice(&block);
    }
    Ok(out)
}

/// RFC 3394 AES Key Unwrap.
#[allow(clippy::chunks_exact_to_as_chunks)]
pub fn rfc3394_key_unwrap(kek: &[u8], wrapped: &[u8]) -> Result<Vec<u8>, CryptoFailure> {
    let cipher = AesCipher::new(kek).ok_or(CryptoFailure::KeyLength {
        expected: 32,
        actual: kek.len(),
    })?;
    if wrapped.len() < 24 || !wrapped.len().is_multiple_of(8) {
        return Err(CryptoFailure::KeyWrapLength);
    }
    let n = (wrapped.len() / 8) - 1;
    let mut a = [0u8; 8];
    a.copy_from_slice(&wrapped[..8]);
    let mut r: Vec<[u8; 8]> = Vec::with_capacity(n);
    for chunk in wrapped[8..].chunks_exact(8) {
        let mut block = [0u8; 8];
        block.copy_from_slice(chunk);
        r.push(block);
    }

    let mut buf = [0u8; 16];
    for j in (0..6).rev() {
        for i in (1..=n).rev() {
            let t = (n * j + i) as u64;
            let a_int = u64::from_be_bytes(a) ^ t;
            buf[..8].copy_from_slice(&a_int.to_be_bytes());
            buf[8..].copy_from_slice(&r[i - 1]);
            cipher.decrypt_block(&mut buf);
            a.copy_from_slice(&buf[..8]);
            r[i - 1].copy_from_slice(&buf[8..]);
        }
    }

    if a.as_slice().ct_eq(&RFC3394_IV).into() {
        let mut out = zeroize::Zeroizing::new(Vec::with_capacity(n * 8));
        for block in r {
            out.extend_from_slice(&block);
        }
        Ok(out.to_vec())
    } else {
        Err(CryptoFailure::KeyUnwrapAuth)
    }
}

const SECRET_ARC_CLASS: &CStr = c"BNCrypto.Secret";
const SECRET_KEY_ARC_CLASS: &CStr = c"BNCrypto.SecretKey";

/// Destructor registered with the core ARC for `BNCrypto.Secret` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::new(buf)))`.
        let boxed = unsafe { Box::from_raw(payload.cast::<Mutex<zeroize::Zeroizing<Vec<u8>>>>()) };
        if let Ok(mut buf) = boxed.into_inner() {
            buf.as_mut_slice().zeroize();
        }
    }
}

/// Destructor registered with the core ARC for `BNCrypto.SecretKey` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::new(entry)))`.
        let boxed = unsafe { Box::from_raw(payload.cast::<Mutex<SecretKeyEntry>>()) };
        if let Ok(mut entry) = boxed.into_inner() {
            entry.material.as_mut_slice().zeroize();
        }
    }
}

fn with_secret<T>(
    ctx: *const bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut zeroize::Zeroizing<Vec<u8>>) -> T,
) -> Option<T> {
    let mutex =
        crate::arc_resolve::<Mutex<zeroize::Zeroizing<Vec<u8>>>>(ctx, SECRET_ARC_CLASS, handle)?;
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    Some(operation(&mut guard))
}

fn store_secret(ctx: *const bn_ctx, bytes: Vec<u8>) -> u64 {
    crate::arc_register(
        ctx,
        SECRET_ARC_CLASS,
        bn_rt_crypto_secret_destroy,
        Mutex::new(zeroize::Zeroizing::new(bytes)),
    )
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_from_text(ctx: *const bn_ctx, text: *const c_char) -> u64 {
    // Not a BN STRING: refused, no handle (an empty secret is not a default).
    match c_str(text) {
        Some(text) => store_secret(ctx, text.as_bytes().to_vec()),
        // No error record: `SecretFromText` returns `Secret`, not `OR Error`.
        None => 0,
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_length(ctx: *const bn_ctx, handle: u64) -> i64 {
    with_secret(ctx, handle, |bytes| {
        i64::try_from(bytes.len()).unwrap_or(-1)
    })
    .unwrap_or(-1)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_to_bytes(ctx: *const bn_ctx, handle: u64) -> u64 {
    let bytes = with_secret(ctx, handle, |b| b.to_vec());
    bytes.map_or(0, |b| store(ctx, b))
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_constant_time_equals(
    ctx: *const bn_ctx,
    a: u64,
    b: u64,
) -> i32 {
    let a_bytes = with_secret(ctx, a, |buf| buf.clone());
    let b_bytes = with_secret(ctx, b, |buf| buf.clone());
    match (a_bytes, b_bytes) {
        (Some(a_buf), Some(b_buf)) => {
            i32::from(crate::crypto::constant_time_equals(&a_buf, &b_buf))
        }
        _ => 0,
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_zeroize(ctx: *const bn_ctx, handle: u64) -> i32 {
    with_secret(ctx, handle, |buf| {
        buf.as_mut_slice().zeroize();
        BN_CRYPTO_OK
    })
    .unwrap_or(BN_CRYPTO_INVALID_HANDLE)
}

/// The secret key representation for the C ABI runtime.
#[derive(Debug)]
pub struct SecretKeyEntry {
    pub material: zeroize::Zeroizing<Vec<u8>>,
    pub bits: usize,
    pub purpose: String,
    pub alg: String,
    pub zeroized: bool,
}

pub(crate) fn with_secret_key<T>(
    ctx: *const bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut SecretKeyEntry) -> T,
) -> Option<T> {
    let mutex = crate::arc_resolve::<Mutex<SecretKeyEntry>>(ctx, SECRET_KEY_ARC_CLASS, handle)?;
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    Some(operation(&mut guard))
}

pub(crate) fn store_secret_key(ctx: *const bn_ctx, entry: SecretKeyEntry) -> u64 {
    crate::arc_register(
        ctx,
        SECRET_KEY_ARC_CLASS,
        bn_rt_crypto_secret_key_destroy,
        Mutex::new(entry),
    )
}

/// C ABI: `NewSecretKey() -> SecretKey`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_generate_default(ctx: *const bn_ctx) -> u64 {
    bn_rt_crypto_secret_key_generate(ctx, 256, std::ptr::null(), std::ptr::null())
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_generate(
    ctx: *const bn_ctx,
    bits: i64,
    purpose: *const c_char,
    alg: *const c_char,
) -> u64 {
    let num_bits = usize::try_from(bits).unwrap_or(256);
    let byte_len = if num_bits == 0 { 32 } else { num_bits / 8 };
    let mut material = vec![0u8; byte_len];
    if getrandom::getrandom(&mut material).is_err() {
        return 0;
    }
    let purpose_str = c_str(purpose).unwrap_or("AEAD").to_string();
    let alg_str = c_str(alg).unwrap_or("AES256").to_string();
    store_secret_key(
        ctx,
        SecretKeyEntry {
            material: zeroize::Zeroizing::new(material),
            bits: if num_bits == 0 { 256 } else { num_bits },
            purpose: purpose_str,
            alg: alg_str,
            zeroized: false,
        },
    )
}

/// C ABI: `SecretKeyFromBytes(bytes, purpose) -> SecretKey`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_from_bytes_default(
    ctx: *const bn_ctx,
    bytes_handle: u64,
    purpose: *const c_char,
) -> u64 {
    bn_rt_crypto_secret_key_from_bytes(ctx, bytes_handle, purpose, std::ptr::null())
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_from_bytes(
    ctx: *const bn_ctx,
    bytes_handle: u64,
    purpose: *const c_char,
    alg: *const c_char,
) -> u64 {
    let Some(bytes) = crate::crypto_bytes::bytes(ctx, bytes_handle) else {
        return 0;
    };
    let bits = bytes.len() * 8;
    let purpose_str = c_str(purpose).unwrap_or("AEAD").to_string();
    let alg_str = c_str(alg).unwrap_or("AES256").to_string();
    store_secret_key(
        ctx,
        SecretKeyEntry {
            material: zeroize::Zeroizing::new(bytes),
            bits,
            purpose: purpose_str,
            alg: alg_str,
            zeroized: false,
        },
    )
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_id(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    with_secret_key(ctx, handle, |entry| {
        let id = compute_secret_key_id(&entry.material);
        c_string(&id)
    })
    .unwrap_or(std::ptr::null_mut())
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_bits(ctx: *const bn_ctx, handle: u64) -> i64 {
    with_secret_key(ctx, handle, |entry| {
        if entry.zeroized {
            0
        } else {
            i64::try_from(entry.bits).unwrap_or(-1)
        }
    })
    .unwrap_or(-1)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_length(ctx: *const bn_ctx, handle: u64) -> i64 {
    with_secret_key(ctx, handle, |entry| {
        if entry.zeroized {
            0
        } else {
            i64::try_from(entry.material.len()).unwrap_or(-1)
        }
    })
    .unwrap_or(-1)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_purpose(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    with_secret_key(ctx, handle, |entry| c_string(&entry.purpose)).unwrap_or(std::ptr::null_mut())
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_algorithm(
    ctx: *const bn_ctx,
    handle: u64,
) -> *mut c_char {
    with_secret_key(ctx, handle, |entry| c_string(&entry.alg)).unwrap_or(std::ptr::null_mut())
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_export(
    ctx: *const bn_ctx,
    handle: u64,
    format: *const c_char,
) -> u64 {
    let bytes = with_secret_key(ctx, handle, |entry| entry.material.to_vec());
    let Some(material) = bytes else {
        return 0;
    };
    let fmt = c_str(format).unwrap_or("RAW");
    if fmt == "HEX" {
        let hex = crate::crypto::encode_hex(&material);
        store(ctx, hex.into_bytes())
    } else {
        store(ctx, material)
    }
}

#[allow(unsafe_code, clippy::similar_names)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_wrap(
    ctx: *const bn_ctx,
    kek_handle: u64,
    key_handle: u64,
) -> u64 {
    let kek_bytes = with_secret_key(ctx, kek_handle, |e| e.material.to_vec());
    let key_bytes = with_secret_key(ctx, key_handle, |e| e.material.to_vec());
    let (Some(kek), Some(key_data)) = (kek_bytes, key_bytes) else {
        return 0;
    };
    match rfc3394_key_wrap(&kek, &key_data) {
        Ok(wrapped) => store(ctx, wrapped),
        Err(_) => 0,
    }
}

/// C ABI: `UnwrapKey(kek, wrapped) -> SecretKey`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_unwrap_default(
    ctx: *const bn_ctx,
    kek_handle: u64,
    wrapped_handle: u64,
) -> u64 {
    bn_rt_crypto_secret_key_unwrap(
        ctx,
        kek_handle,
        wrapped_handle,
        256,
        std::ptr::null(),
        std::ptr::null(),
    )
}

#[allow(unsafe_code, clippy::similar_names)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_unwrap(
    ctx: *const bn_ctx,
    kek_handle: u64,
    wrapped_handle: u64,
    bits: i64,
    purpose: *const c_char,
    alg: *const c_char,
) -> u64 {
    let kek_bytes = with_secret_key(ctx, kek_handle, |e| e.material.to_vec());
    let Some(wrapped_bytes) = crate::crypto_bytes::bytes(ctx, wrapped_handle) else {
        return 0;
    };
    let Some(kek) = kek_bytes else {
        return 0;
    };
    match rfc3394_key_unwrap(&kek, &wrapped_bytes) {
        Ok(unwrapped) => {
            let num_bits = if bits <= 0 {
                unwrapped.len() * 8
            } else {
                usize::try_from(bits).unwrap_or(256)
            };
            let purpose_str = c_str(purpose).unwrap_or("AEAD").to_string();
            let alg_str = c_str(alg).unwrap_or("AES256").to_string();
            store_secret_key(
                ctx,
                SecretKeyEntry {
                    material: zeroize::Zeroizing::new(unwrapped),
                    bits: num_bits,
                    purpose: purpose_str,
                    alg: alg_str,
                    zeroized: false,
                },
            )
        }
        Err(_) => 0,
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_secret_key_zeroize(ctx: *const bn_ctx, handle: u64) -> i32 {
    with_secret_key(ctx, handle, |entry| {
        entry.material.as_mut_slice().zeroize();
        entry.zeroized = true;
        BN_CRYPTO_OK
    })
    .unwrap_or(BN_CRYPTO_INVALID_HANDLE)
}
