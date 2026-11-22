// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Asymmetric key operations (`PublicKey`, `PrivateKey`, `KeyPair`) for `BNCrypto`.

use std::ffi::{CStr, c_char, c_void};
use std::sync::{Mutex, PoisonError};

use bn_abi::bn_ctx;
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use crate::c_string;
use crate::crypto_error::CryptoFailure;
use crate::crypto_hash::{
    HASH_BLAKE2B, HASH_BLAKE3, HASH_MD5, HASH_SHA1, HASH_SHA3_256, HASH_SHA3_512, HASH_SHA256,
    HASH_SHA384, HASH_SHA512, HASH_SHA512_256, bn_hash,
};

/// Ed25519 SPKI DER header (12 bytes) per RFC 8410.
pub const ED25519_SPKI_HEADER: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// X25519 SPKI DER header (12 bytes) per RFC 8410.
pub const X25519_SPKI_HEADER: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00,
];

/// ECDSA P-256 SPKI DER header (26 bytes) per RFC 5480.
pub const P256_SPKI_HEADER: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

/// Computes the 64-character lowercase hex `KeyId` from SPKI DER bytes.
#[must_use]
pub fn compute_spki_key_id(spki: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(spki);
    crate::crypto::encode_hex(&hasher.finalize())
}

#[derive(Clone, Debug)]
pub struct PublicKeyEntry {
    pub spki: Vec<u8>,
    pub raw: Vec<u8>,
    pub algorithm: i32,
    pub key_id: String,
}

pub struct PrivateKeyEntry {
    pub seed: zeroize::Zeroizing<Vec<u8>>,
    pub spki: Vec<u8>,
    pub raw_public: Vec<u8>,
    pub algorithm: i32,
    pub key_id: String,
    pub zeroized: bool,
}

/// The seed is redacted: a formatted entry never shows secret bytes.
impl std::fmt::Debug for PrivateKeyEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrivateKeyEntry")
            .field("algorithm", &self.algorithm)
            .field("key_id", &self.key_id)
            .field("zeroized", &self.zeroized)
            .finish_non_exhaustive()
    }
}

impl PrivateKeyEntry {
    #[must_use]
    pub fn to_public_entry(&self) -> PublicKeyEntry {
        PublicKeyEntry {
            spki: self.spki.clone(),
            raw: self.raw_public.clone(),
            algorithm: self.algorithm,
            key_id: self.key_id.clone(),
        }
    }
}

const PUBLIC_KEY_ARC_CLASS: &CStr = c"BNCrypto.PublicKey";
const PRIVATE_KEY_ARC_CLASS: &CStr = c"BNCrypto.PrivateKey";

/// Destructor registered with the core ARC for `BNCrypto.PublicKey` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_public_key_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(entry))`.
        drop(unsafe { Box::from_raw(payload.cast::<PublicKeyEntry>()) });
    }
}

/// Destructor registered with the core ARC for `BNCrypto.PrivateKey` payloads.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_private_key_destroy(payload: *mut c_void) {
    if !payload.is_null() {
        // SAFETY: `payload` was allocated with `Box::into_raw(Box::new(Mutex::new(entry)))`.
        let boxed = unsafe { Box::from_raw(payload.cast::<Mutex<PrivateKeyEntry>>()) };
        if let Ok(mut entry) = boxed.into_inner() {
            entry.seed.as_mut_slice().zeroize();
        }
    }
}

pub fn with_public_key<T>(
    ctx: *const bn_ctx,
    handle: u64,
    operation: impl FnOnce(&PublicKeyEntry) -> T,
) -> Option<T> {
    let entry = crate::arc_resolve::<PublicKeyEntry>(ctx, PUBLIC_KEY_ARC_CLASS, handle)?;
    Some(operation(entry))
}

pub fn with_private_key<T>(
    ctx: *const bn_ctx,
    handle: u64,
    operation: impl FnOnce(&mut PrivateKeyEntry) -> T,
) -> Option<T> {
    let mutex = crate::arc_resolve::<Mutex<PrivateKeyEntry>>(ctx, PRIVATE_KEY_ARC_CLASS, handle)?;
    let mut guard = mutex.lock().unwrap_or_else(PoisonError::into_inner);
    Some(operation(&mut guard))
}

pub fn store_public_key(ctx: *const bn_ctx, entry: PublicKeyEntry) -> u64 {
    crate::arc_register(
        ctx,
        PUBLIC_KEY_ARC_CLASS,
        bn_rt_crypto_public_key_destroy,
        entry,
    )
}

pub fn store_private_key(ctx: *const bn_ctx, entry: PrivateKeyEntry) -> u64 {
    crate::arc_register(
        ctx,
        PRIVATE_KEY_ARC_CLASS,
        bn_rt_crypto_private_key_destroy,
        Mutex::new(entry),
    )
}

fn store_keypair(
    ctx: *const bn_ctx,
    seed: Vec<u8>,
    spki: Vec<u8>,
    raw_pub: Vec<u8>,
    algorithm: i32,
    key_id: String,
) -> (u64, u64) {
    let pub_entry = PublicKeyEntry {
        spki: spki.clone(),
        raw: raw_pub.clone(),
        algorithm,
        key_id: key_id.clone(),
    };
    let priv_entry = PrivateKeyEntry {
        seed: zeroize::Zeroizing::new(seed),
        spki,
        raw_public: raw_pub,
        algorithm,
        key_id,
        zeroized: false,
    };
    (
        store_public_key(ctx, pub_entry),
        store_private_key(ctx, priv_entry),
    )
}

/// `Alg` selectors of the key-pair types (`modules/bn/BNCrypto.bn`, class `Alg`).
/// Only these three make a key pair; the symmetric and legacy `ALG_*` ids do not.
pub const KEY_ALG_ED25519: i32 = 30;
pub const KEY_ALG_X25519: i32 = 31;
pub const KEY_ALG_ECDSA_P256: i32 = 32;

/// Generates a keypair for the given algorithm ID.
pub fn bn_keypair_generate_internal(
    ctx: *const bn_ctx,
    algorithm: i32,
) -> Result<(u64, u64), CryptoFailure> {
    match algorithm {
        KEY_ALG_ED25519 => {
            let mut seed = zeroize::Zeroizing::new([0u8; 32]);
            getrandom::getrandom(seed.as_mut())
                .map_err(|_| CryptoFailure::Random("BNCrypto.NewKeyPair"))?;
            let signing_key = ed25519_dalek::SigningKey::from_bytes(&seed);
            let verifying_key = signing_key.verifying_key();
            let raw_pub = verifying_key.to_bytes().to_vec();

            let mut spki = Vec::with_capacity(44);
            spki.extend_from_slice(&ED25519_SPKI_HEADER);
            spki.extend_from_slice(&raw_pub);

            let key_id = compute_spki_key_id(&spki);
            let (pub_h, priv_h) =
                store_keypair(ctx, seed.to_vec(), spki, raw_pub, algorithm, key_id);
            Ok((pub_h, priv_h))
        }
        KEY_ALG_X25519 => {
            let mut seed = zeroize::Zeroizing::new([0u8; 32]);
            getrandom::getrandom(seed.as_mut())
                .map_err(|_| CryptoFailure::Random("BNCrypto.NewKeyPair"))?;
            let raw_pub = curve25519_dalek::montgomery::MontgomeryPoint::mul_base_clamped(*seed)
                .to_bytes()
                .to_vec();

            let mut spki = Vec::with_capacity(44);
            spki.extend_from_slice(&X25519_SPKI_HEADER);
            spki.extend_from_slice(&raw_pub);

            let key_id = compute_spki_key_id(&spki);
            let (pub_h, priv_h) =
                store_keypair(ctx, seed.to_vec(), spki, raw_pub, algorithm, key_id);
            Ok((pub_h, priv_h))
        }
        KEY_ALG_ECDSA_P256 => {
            let mut seed = zeroize::Zeroizing::new([0u8; 32]);
            let secret_key = loop {
                getrandom::getrandom(seed.as_mut())
                    .map_err(|_| CryptoFailure::Random("BNCrypto.NewKeyPair"))?;
                if let Ok(sk) = p256::SecretKey::from_slice(seed.as_ref()) {
                    break sk;
                }
            };
            let signing_key = p256::ecdsa::SigningKey::from(&secret_key);
            let raw_pub = signing_key
                .verifying_key()
                .to_encoded_point(false)
                .as_bytes()
                .to_vec();

            let mut spki = Vec::with_capacity(91);
            spki.extend_from_slice(&P256_SPKI_HEADER);
            spki.extend_from_slice(&raw_pub);

            let key_id = compute_spki_key_id(&spki);
            let (pub_h, priv_h) =
                store_keypair(ctx, seed.to_vec(), spki, raw_pub, algorithm, key_id);
            Ok((pub_h, priv_h))
        }
        _ => Err(CryptoFailure::UnsupportedAlgorithm {
            operation: "BNCrypto.NewKeyPairFor",
        }),
    }
}

/// Rebuilds a `PrivateKey` from a seed and the algorithm id stored with it.
pub fn private_entry_from_seed(
    seed: zeroize::Zeroizing<Vec<u8>>,
    algorithm: i32,
) -> Result<PrivateKeyEntry, CryptoFailure> {
    let (spki, raw_public) = spki_from_seed(&seed, algorithm)?;
    let key_id = compute_spki_key_id(&spki);
    Ok(PrivateKeyEntry {
        seed,
        spki,
        raw_public,
        algorithm,
        key_id,
        zeroized: false,
    })
}

/// Rebuilds a `PublicKey` from SPKI bytes. The header selects the algorithm.
pub fn public_entry_from_spki(spki: &[u8]) -> Result<PublicKeyEntry, CryptoFailure> {
    let (algorithm, header_len, raw_len) = if spki.starts_with(&ED25519_SPKI_HEADER) {
        (KEY_ALG_ED25519, ED25519_SPKI_HEADER.len(), 32)
    } else if spki.starts_with(&X25519_SPKI_HEADER) {
        (KEY_ALG_X25519, X25519_SPKI_HEADER.len(), 32)
    } else if spki.starts_with(&P256_SPKI_HEADER) {
        (KEY_ALG_ECDSA_P256, P256_SPKI_HEADER.len(), 65)
    } else {
        return Err(CryptoFailure::Parse {
            operation: "BNCrypto.LoadPublicKey",
        });
    };
    if spki.len() != header_len + raw_len {
        return Err(CryptoFailure::Parse {
            operation: "BNCrypto.LoadPublicKey",
        });
    }
    if algorithm == KEY_ALG_ED25519
        && !crate::crypto::ed25519_public_key_is_strong(&spki[header_len..])
    {
        return Err(CryptoFailure::Parse {
            operation: "BNCrypto.LoadPublicKey",
        });
    }
    Ok(PublicKeyEntry {
        raw: spki[header_len..].to_vec(),
        spki: spki.to_vec(),
        algorithm,
        key_id: compute_spki_key_id(spki),
    })
}

fn spki_from_seed(seed: &[u8], algorithm: i32) -> Result<(Vec<u8>, Vec<u8>), CryptoFailure> {
    let (header, raw): (&[u8], Vec<u8>) = match algorithm {
        KEY_ALG_ED25519 => {
            let raw = crate::crypto::ed25519_public_key(seed).ok_or(CryptoFailure::Parse {
                operation: "BNCrypto.LoadPrivateKey",
            })?;
            (&ED25519_SPKI_HEADER, raw)
        }
        KEY_ALG_X25519 => {
            let seed: [u8; 32] = seed.try_into().map_err(|_| CryptoFailure::Parse {
                operation: "BNCrypto.LoadPrivateKey",
            })?;
            let raw = curve25519_dalek::montgomery::MontgomeryPoint::mul_base_clamped(seed)
                .to_bytes()
                .to_vec();
            (&X25519_SPKI_HEADER, raw)
        }
        KEY_ALG_ECDSA_P256 => {
            let secret = p256::SecretKey::from_slice(seed).map_err(|_| CryptoFailure::Parse {
                operation: "BNCrypto.LoadPrivateKey",
            })?;
            let raw = p256::ecdsa::SigningKey::from(&secret)
                .verifying_key()
                .to_encoded_point(false)
                .as_bytes()
                .to_vec();
            (&P256_SPKI_HEADER, raw)
        }
        _ => {
            return Err(CryptoFailure::UnsupportedAlgorithm {
                operation: "BNCrypto.LoadPrivateKey",
            });
        }
    };
    let mut spki = Vec::with_capacity(header.len() + raw.len());
    spki.extend_from_slice(header);
    spki.extend_from_slice(&raw);
    Ok((spki, raw))
}

pub fn bn_public_key_id(ctx: *const bn_ctx, handle: u64) -> Option<String> {
    with_public_key(ctx, handle, |e| e.key_id.clone())
}

/// Operation named by every `PublicKey.Fingerprint` failure.
#[must_use]
pub fn fingerprint_operation() -> &'static str {
    crate::catalog::text("fingerprint.operation")
}

/// Catalog key of the label written before the colon, per hash algorithm id.
/// Only the digests of `Alg` are listed: MAC and keyed ids have none.
const FINGERPRINT_LABELS: [(i32, &str); 8] = [
    (HASH_SHA256, "fingerprint.label.sha256"),
    (HASH_SHA384, "fingerprint.label.sha384"),
    (HASH_SHA512, "fingerprint.label.sha512"),
    (HASH_SHA512_256, "fingerprint.label.sha512_256"),
    (HASH_SHA3_256, "fingerprint.label.sha3_256"),
    (HASH_SHA3_512, "fingerprint.label.sha3_512"),
    (HASH_BLAKE2B, "fingerprint.label.blake2b"),
    (HASH_BLAKE3, "fingerprint.label.blake3"),
];

/// OpenSSH-style fingerprint of an SPKI DER: `<ALG>:<base64 of the hash, no padding>`
/// as `bncrypto.md` specifies; it differs from the hex `Id`.
///
/// # Errors
/// `LegacyDisabled` for MD5 and SHA-1, `UnsupportedAlgorithm` for any other id that is
/// not a digest of `Alg`.
pub fn bn_spki_fingerprint(spki: &[u8], alg: i32) -> Result<String, CryptoFailure> {
    let operation = fingerprint_operation();
    let Some((_, label_key)) = FINGERPRINT_LABELS.iter().find(|(id, _)| *id == alg) else {
        return Err(if alg == HASH_MD5 || alg == HASH_SHA1 {
            CryptoFailure::LegacyDisabled { operation }
        } else {
            CryptoFailure::UnsupportedAlgorithm { operation }
        });
    };
    let digest = bn_hash(spki, alg)?;
    let encoded = crate::crypto_encoding::bn_base64_encode(&digest);
    let label = crate::catalog::text(label_key);
    Ok(format!("{label}:{}", encoded.trim_end_matches('=')))
}

pub fn bn_public_key_algorithm(ctx: *const bn_ctx, handle: u64) -> Option<i32> {
    with_public_key(ctx, handle, |e| e.algorithm)
}

pub fn bn_private_key_id(ctx: *const bn_ctx, handle: u64) -> Option<String> {
    with_private_key(ctx, handle, |e| e.key_id.clone())
}

pub fn bn_private_key_algorithm(ctx: *const bn_ctx, handle: u64) -> Option<i32> {
    with_private_key(ctx, handle, |e| e.algorithm)
}

pub fn bn_private_key_public_key(ctx: *const bn_ctx, handle: u64) -> Option<u64> {
    let pub_entry = with_private_key(ctx, handle, |e| e.to_public_entry())?;
    Some(store_public_key(ctx, pub_entry))
}

pub fn bn_private_key_zeroize(ctx: *const bn_ctx, handle: u64) -> bool {
    with_private_key(ctx, handle, |entry| {
        entry.seed.as_mut_slice().zeroize();
        entry.zeroized = true;
    })
    .is_some()
}

// C ABI exports

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_keypair_generate(
    ctx: *const bn_abi::bn_ctx,
    alg: i32,
    out_pub: *mut u64,
    out_priv: *mut u64,
) -> i32 {
    if out_pub.is_null() || out_priv.is_null() {
        return -1;
    }
    match bn_keypair_generate_internal(ctx, alg) {
        Ok((pub_h, priv_h)) => {
            // SAFETY: both out pointers were checked non-null above; the caller
            // (emitted code) passes slots of a live `KeyPair` record.
            unsafe { *out_pub = pub_h };
            // SAFETY: as above, for the private-key slot.
            unsafe { *out_priv = priv_h };
            0
        }
        Err(failure) => crate::crypto_abi::failed(ctx, &failure),
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_public_key_id(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    bn_public_key_id(ctx, handle).map_or(std::ptr::null_mut(), |id| c_string(&id))
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_public_key_algorithm(ctx: *const bn_ctx, handle: u64) -> i32 {
    bn_public_key_algorithm(ctx, handle).unwrap_or(0)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_private_key_id(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    bn_private_key_id(ctx, handle).map_or(std::ptr::null_mut(), |id| c_string(&id))
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_private_key_algorithm(ctx: *const bn_ctx, handle: u64) -> i32 {
    bn_private_key_algorithm(ctx, handle).unwrap_or(0)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_private_key_public_key(ctx: *const bn_ctx, handle: u64) -> u64 {
    bn_private_key_public_key(ctx, handle).unwrap_or(0)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_private_key_zeroize(ctx: *const bn_ctx, handle: u64) -> i32 {
    if bn_private_key_zeroize(ctx, handle) {
        0
    } else {
        -1
    }
}

/// Offset of `alg AS INT32` in a native `KeyPairOptions` record.
const KEY_PAIR_OPTS_ALG_OFFSET: usize = 16;

/// C ABI: `NewKeyPairWith(opts)`: the algorithm and the policy come from the
/// `KeyPairOptions` record.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_keypair_generate_with(
    ctx: *const bn_abi::bn_ctx,
    opts_ptr: *const u8,
    out_pub: *mut u64,
    out_priv: *mut u64,
) -> i32 {
    if opts_ptr.is_null() {
        return crate::crypto_abi::failed(
            ctx,
            &CryptoFailure::UnsupportedAlgorithm {
                operation: "BNCrypto.NewKeyPairWith",
            },
        );
    }
    // SAFETY: `opts_ptr` was checked non-null and is the `KeyPairOptions`
    // record the backend laid out; `alg` is its `INT32` at its offset.
    let alg = unsafe { crate::crypto_policy::read_option_i32(opts_ptr, KEY_PAIR_OPTS_ALG_OFFSET) };
    // SAFETY: as above; `policy` is at `KEY_PAIR_OPTS_POLICY_OFFSET`.
    let policy = unsafe {
        crate::crypto_policy::read_policy(
            opts_ptr,
            crate::crypto_policy::KEY_PAIR_OPTS_POLICY_OFFSET,
        )
    };
    if let Err(failure) = policy.admits_key_pair(alg) {
        return crate::crypto_abi::failed(ctx, &failure);
    }
    bn_rt_crypto_keypair_generate(ctx, alg, out_pub, out_priv)
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn bn_rt_crypto_private_key_generate_fields(
    ctx: *const bn_abi::bn_ctx,
    alg: i32,
    allow_legacy: i32,
    fips_only: i32,
    out_priv: *mut u64,
) -> i32 {
    if out_priv.is_null() {
        return -1;
    }
    let policy = crate::crypto_policy::CryptoPolicy {
        allow_legacy: allow_legacy != 0,
        fips_only: fips_only != 0,
    };
    if let Err(failure) = policy.admits_key_pair(alg) {
        return crate::crypto_abi::failed(ctx, &failure);
    }
    let mut pub_h = 0u64;
    let mut priv_h = 0u64;
    let rc = bn_rt_crypto_keypair_generate(ctx, alg, &raw mut pub_h, &raw mut priv_h);
    if rc == 0 {
        if !ctx.is_null() {
            // SAFETY: `ctx` was checked non-null.
            let host = unsafe { (*ctx).host };
            if !host.is_null() {
                // SAFETY: `ctx` was checked non-null.
                let host_context = unsafe { (*ctx).host_context };
                // SAFETY: `host` was checked non-null.
                let arc_release = unsafe { (*host).arc_release };
                arc_release(host_context, pub_h);
            }
        }
        // SAFETY: `out_priv` was checked non-null at entry.
        unsafe { *out_priv = priv_h };
    }
    rc
}
