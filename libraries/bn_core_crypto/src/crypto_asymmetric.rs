// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Asymmetric key operations (`PublicKey`, `PrivateKey`, `KeyPair`) for `BNCrypto`.

use crate::catalog::generated::crypto as txt;
use sha2::{Digest, Sha256};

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
    pub seed: crate::locked_memory::LockedSecret,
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

/// `Alg` selectors of the key-pair types (`modules/bn/BNCrypto.bn`, class `Alg`).
/// Only these three make a key pair; the symmetric and legacy `ALG_*` ids do not.
pub const KEY_ALG_ED25519: i32 = 30;
pub const KEY_ALG_X25519: i32 = 31;
pub const KEY_ALG_ECDSA_P256: i32 = 32;

/// A new `PrivateKey` of `algorithm` from OS entropy (`NewKeyPairWith`). A
/// P-256 seed is drawn again until it is a valid scalar.
pub fn generate_private_entry(algorithm: i32) -> Result<PrivateKeyEntry, CryptoFailure> {
    const NEW_KEY_PAIR: &str = txt::OP_NEW_KEY_PAIR;
    if !matches!(
        algorithm,
        KEY_ALG_ED25519 | KEY_ALG_X25519 | KEY_ALG_ECDSA_P256
    ) {
        return Err(CryptoFailure::UnsupportedAlgorithm {
            operation: txt::OP_NEW_KEY_PAIR_FOR,
        });
    }
    let mut seed = zeroize::Zeroizing::new(vec![0_u8; 32]);
    loop {
        getrandom::fill(seed.as_mut_slice()).map_err(|_| CryptoFailure::Random(NEW_KEY_PAIR))?;
        if algorithm != KEY_ALG_ECDSA_P256 || crate::crypto::is_p256_scalar(&seed) {
            break;
        }
    }
    private_entry_from_seed(seed, algorithm)
}

/// Rebuilds a `PrivateKey` from a seed and the algorithm id stored with it.
#[allow(
    clippy::needless_pass_by_value,
    reason = "takes the unlocked copy so it is erased as soon as it is locked"
)]
pub fn private_entry_from_seed(
    seed: zeroize::Zeroizing<Vec<u8>>,
    algorithm: i32,
) -> Result<PrivateKeyEntry, CryptoFailure> {
    let (spki, raw_public) = spki_from_seed(&seed, algorithm)?;
    let key_id = compute_spki_key_id(&spki);
    Ok(PrivateKeyEntry {
        seed: crate::locked_memory::LockedSecret::new(&seed),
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
            operation: txt::OP_LOAD_PUBLIC_KEY,
        });
    };
    if spki.len() != header_len + raw_len {
        return Err(CryptoFailure::Parse {
            operation: txt::OP_LOAD_PUBLIC_KEY,
        });
    }
    if algorithm == KEY_ALG_ED25519
        && !crate::crypto::ed25519_public_key_is_strong(&spki[header_len..])
    {
        return Err(CryptoFailure::Parse {
            operation: txt::OP_LOAD_PUBLIC_KEY,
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
                operation: txt::OP_LOAD_PRIVATE_KEY,
            })?;
            (&ED25519_SPKI_HEADER, raw)
        }
        KEY_ALG_X25519 => {
            let seed: [u8; 32] = seed.try_into().map_err(|_| CryptoFailure::Parse {
                operation: txt::OP_LOAD_PRIVATE_KEY,
            })?;
            let raw = curve25519_dalek::montgomery::MontgomeryPoint::mul_base_clamped(seed)
                .to_bytes()
                .to_vec();
            (&X25519_SPKI_HEADER, raw)
        }
        KEY_ALG_ECDSA_P256 => {
            let secret = p256::SecretKey::from_slice(seed).map_err(|_| CryptoFailure::Parse {
                operation: txt::OP_LOAD_PRIVATE_KEY,
            })?;
            let raw = p256::ecdsa::SigningKey::from(&secret)
                .verifying_key()
                .to_sec1_point(false)
                .as_bytes()
                .to_vec();
            (&P256_SPKI_HEADER, raw)
        }
        _ => {
            return Err(CryptoFailure::UnsupportedAlgorithm {
                operation: txt::OP_LOAD_PRIVATE_KEY,
            });
        }
    };
    let mut spki = Vec::with_capacity(header.len() + raw.len());
    spki.extend_from_slice(header);
    spki.extend_from_slice(&raw);
    Ok((spki, raw))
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
