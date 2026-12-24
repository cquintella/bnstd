// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Detached signatures and PKCS#8 PEM for `BNCrypto` asymmetric keys.

use crate::catalog::generated::crypto as txt;
use std::io::Read;

use pkcs8::DecodePrivateKey;
use pkcs8::EncodePrivateKey;
use pkcs8::der::{Decode, Encode};

use crate::crypto::{ed25519_sign, ed25519_verify, p256_sign, p256_verify};
use crate::crypto_asymmetric::{
    KEY_ALG_ECDSA_P256, KEY_ALG_ED25519, KEY_ALG_X25519, private_entry_from_seed,
    public_entry_from_spki,
};
use crate::crypto_encoding::bn_pem_encode;
use crate::crypto_error::CryptoFailure;

/// `PemFormat.PKCS8` in `modules/bn/BNCrypto.bn`. Any other value is rejected.
pub const PEM_FORMAT_PKCS8: i32 = 1;

const LABEL_PRIVATE: &str = txt::MSG_PRIVATE_KEY;
const LABEL_ENCRYPTED: &str = txt::MSG_ENCRYPTED_PRIVATE_KEY;
const LABEL_PUBLIC: &str = txt::MSG_PUBLIC_KEY;
const SIGN: &str = txt::OP_SIGN;
pub const SIGN_FILE: &str = txt::OP_SIGN_FILE;
pub const EXPORT: &str = txt::OP_EXPORT_PEM;
pub const EXPORT_PLAIN: &str = txt::OP_EXPORT_PEM_UNENCRYPTED;
const LOAD_PRIVATE: &str = txt::OP_LOAD_PRIVATE_KEY;
const LOAD_PUBLIC: &str = txt::OP_LOAD_PUBLIC_KEY;

fn parse(operation: &'static str) -> CryptoFailure {
    CryptoFailure::Parse { operation }
}

/// Detached signature. Ed25519 is RFC 8032; ECDSA P-256 is RFC 6979 raw `r || s`.
/// X25519 is not a signature algorithm.
pub fn bn_sign(seed: &[u8], algorithm: i32, message: &[u8]) -> Result<Vec<u8>, CryptoFailure> {
    match algorithm {
        KEY_ALG_ED25519 => ed25519_sign(seed, message).ok_or(CryptoFailure::Key(SIGN)),
        KEY_ALG_ECDSA_P256 => p256_sign(seed, message).ok_or(CryptoFailure::Key(SIGN)),
        KEY_ALG_X25519 => Err(CryptoFailure::WrongKeyType { operation: SIGN }),
        _ => Err(CryptoFailure::UnsupportedAlgorithm { operation: SIGN }),
    }
}

/// `FALSE` for a bad signature, a mismatched key, or an algorithm that does not sign.
#[must_use]
pub fn bn_verify(raw_public: &[u8], algorithm: i32, message: &[u8], signature: &[u8]) -> bool {
    match algorithm {
        KEY_ALG_ED25519 => ed25519_verify(raw_public, message, signature),
        KEY_ALG_ECDSA_P256 => p256_verify(raw_public, message, signature),
        _ => false,
    }
}

fn read_file(file: &mut impl Read, operation: &'static str) -> Result<Vec<u8>, CryptoFailure> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|_| CryptoFailure::Io { operation })?;
    Ok(bytes)
}

/// Signs the whole file. The signature is over the bytes, not a prehash.
///
/// # Errors
///
/// `Io` when `file` cannot be read, and the failures of [`bn_sign`].
pub fn bn_sign_file(
    seed: &[u8],
    algorithm: i32,
    file: &mut impl Read,
) -> Result<Vec<u8>, CryptoFailure> {
    let message = read_file(file, SIGN_FILE)?;
    bn_sign(seed, algorithm, &message).map_err(|failure| match failure {
        CryptoFailure::WrongKeyType { .. } => CryptoFailure::WrongKeyType {
            operation: SIGN_FILE,
        },
        CryptoFailure::UnsupportedAlgorithm { .. } => CryptoFailure::UnsupportedAlgorithm {
            operation: SIGN_FILE,
        },
        CryptoFailure::Key(_) => CryptoFailure::Key(SIGN_FILE),
        other => other,
    })
}

/// `FALSE` when the file cannot be read or the signature does not verify.
#[must_use]
pub fn bn_verify_file(
    raw_public: &[u8],
    algorithm: i32,
    file: &mut impl Read,
    signature: &[u8],
) -> bool {
    let Ok(message) = read_file(file, SIGN_FILE) else {
        return false;
    };
    bn_verify(raw_public, algorithm, &message, signature)
}

fn require_pkcs8(format: i32, operation: &'static str) -> Result<(), CryptoFailure> {
    if format == PEM_FORMAT_PKCS8 {
        Ok(())
    } else {
        Err(CryptoFailure::Format { operation })
    }
}

/// PBES2 parameters for a new encrypted PEM: scrypt at the ceilings the loader
/// accepts (N = 2^17, r = 8, p = 1, the `scrypt` crate's recommended values),
/// a fresh 16-byte salt and AES-256-CBC with a fresh 16-byte IV. Written out
/// rather than taken from `pkcs8` defaults, which lowered N to 2^14 in 0.11.
fn pbes2_parameters() -> Result<pkcs8::pkcs5::pbes2::Parameters, CryptoFailure> {
    let mut salt = [0_u8; PBES2_SALT_BYTES];
    let mut iv = [0_u8; PBES2_IV_BYTES];
    getrandom::fill(&mut salt).map_err(|_| CryptoFailure::Random(EXPORT))?;
    getrandom::fill(&mut iv).map_err(|_| CryptoFailure::Random(EXPORT))?;
    let scrypt = pkcs8::pkcs5::scrypt::Params::new(
        SCRYPT_LOG_COST,
        u32::from(SCRYPT_MAX_BLOCK_SIZE),
        u32::from(SCRYPT_MAX_PARALLELIZATION),
    )
    .map_err(|_| parse(EXPORT))?;
    pkcs8::pkcs5::pbes2::Parameters::generate_scrypt_aes256cbc(scrypt, &salt, iv)
        .map_err(|_| parse(EXPORT))
}

fn pem_string(pem: impl AsRef<str>) -> String {
    pem.as_ref().to_owned()
}

/// OID of Ed25519 keys (RFC 8410).
const OID_ED25519: &str = "1.3.101.112";
/// OID of X25519 keys (RFC 8410).
const OID_X25519: &str = "1.3.101.110";

fn x25519_private_der(seed: &[u8]) -> Result<zeroize::Zeroizing<Vec<u8>>, CryptoFailure> {
    curve_private_der(seed, OID_X25519, None)
}

/// RFC 8410 PKCS#8 of an Ed25519 seed, with its public key (version 2), the
/// form ed25519-dalek writes.
fn ed25519_private_der(seed: &[u8]) -> Result<zeroize::Zeroizing<Vec<u8>>, CryptoFailure> {
    let public = crate::crypto::ed25519_public_key(seed).ok_or_else(|| parse(EXPORT))?;
    curve_private_der(seed, OID_ED25519, Some(&public))
}

/// RFC 8410 `PrivateKeyInfo` of a 32-byte curve seed: the key is an OCTET
/// STRING holding the seed.
fn curve_private_der(
    seed: &[u8],
    oid: &str,
    public_key: Option<&[u8]>,
) -> Result<zeroize::Zeroizing<Vec<u8>>, CryptoFailure> {
    let seed = zeroize::Zeroizing::new(<[u8; 32]>::try_from(seed).map_err(|_| parse(EXPORT))?);
    let mut wrapped = zeroize::Zeroizing::new([0_u8; 34]);
    wrapped[0] = 0x04;
    wrapped[1] = 0x20;
    wrapped[2..].copy_from_slice(seed.as_ref());
    let algorithm = pkcs8::AlgorithmIdentifierRef {
        oid: pkcs8::ObjectIdentifier::new(oid).map_err(|_| parse(EXPORT))?,
        parameters: None,
    };
    let private_key =
        pkcs8::der::asn1::OctetStringRef::new(wrapped.as_ref()).map_err(|_| parse(EXPORT))?;
    let mut info = pkcs8::PrivateKeyInfoRef::new(algorithm, private_key);
    info.public_key = public_key
        .map(|key| pkcs8::der::asn1::BitStringRef::new(0, key))
        .transpose()
        .map_err(|_| parse(EXPORT))?;
    info.to_der()
        .map(zeroize::Zeroizing::new)
        .map_err(|_| parse(EXPORT))
}

fn encrypt_der(der: &[u8], password: &str) -> Result<String, CryptoFailure> {
    let info = pkcs8::PrivateKeyInfoRef::from_der(der).map_err(|_| parse(EXPORT))?;
    let document = info
        .encrypt_with_params(pbes2_parameters()?, password.as_bytes())
        .map_err(|_| parse(EXPORT))?;
    document
        .to_pem(LABEL_ENCRYPTED, pkcs8::LineEnding::LF)
        .map(pem_string)
        .map_err(|_| parse(EXPORT))
}

/// PKCS#8 PEM. Encryption is PBES2 scrypt + AES-256-CBC. An empty password still encrypts.
pub fn bn_export_private_pem(
    seed: &[u8],
    algorithm: i32,
    format: i32,
    password: &str,
) -> Result<String, CryptoFailure> {
    require_pkcs8(format, EXPORT)?;
    match algorithm {
        KEY_ALG_ED25519 => {
            if seed.len() != 32 {
                return Err(CryptoFailure::Key(EXPORT));
            }
            encrypt_der(&ed25519_private_der(seed)?, password)
        }
        KEY_ALG_ECDSA_P256 => {
            let key = p256::SecretKey::from_slice(seed).map_err(|_| CryptoFailure::Key(EXPORT))?;
            let der = key.to_pkcs8_der().map_err(|_| parse(EXPORT))?;
            encrypt_der(der.as_bytes(), password)
        }
        KEY_ALG_X25519 => {
            let der = x25519_private_der(seed)?;
            encrypt_der(&der, password)
        }
        _ => Err(CryptoFailure::UnsupportedAlgorithm { operation: EXPORT }),
    }
}

/// Explicit plaintext PKCS#8. This is the only unencrypted private-key export.
pub fn bn_export_private_pem_unencrypted(
    seed: &[u8],
    algorithm: i32,
    format: i32,
) -> Result<String, CryptoFailure> {
    require_pkcs8(format, EXPORT_PLAIN)?;
    match algorithm {
        KEY_ALG_ED25519 => {
            if seed.len() != 32 {
                return Err(CryptoFailure::Key(EXPORT_PLAIN));
            }
            let der = ed25519_private_der(seed).map_err(|_| parse(EXPORT_PLAIN))?;
            Ok(bn_pem_encode(LABEL_PRIVATE, &der))
        }
        KEY_ALG_ECDSA_P256 => {
            let key =
                p256::SecretKey::from_slice(seed).map_err(|_| CryptoFailure::Key(EXPORT_PLAIN))?;
            key.to_pkcs8_pem(pkcs8::LineEnding::LF)
                .map(pem_string)
                .map_err(|_| parse(EXPORT_PLAIN))
        }
        KEY_ALG_X25519 => {
            let der = x25519_private_der(seed).map_err(|_| parse(EXPORT_PLAIN))?;
            Ok(bn_pem_encode(LABEL_PRIVATE, &der))
        }
        _ => Err(CryptoFailure::UnsupportedAlgorithm {
            operation: EXPORT_PLAIN,
        }),
    }
}

/// SPKI PEM for a public key (`PUBLIC KEY`).
pub fn bn_export_public_pem(spki: &[u8]) -> String {
    bn_pem_encode(LABEL_PUBLIC, spki)
}

fn one_pem_block(pem: &str, operation: &'static str) -> Result<(String, Vec<u8>), CryptoFailure> {
    if pem.matches("-----BEGIN ").count() != 1 {
        return Err(parse(operation));
    }
    let (label, document) = pkcs8::Document::from_pem(pem).map_err(|_| parse(operation))?;
    Ok((label.to_owned(), document.as_bytes().to_vec()))
}

fn curve_seed_from_private(
    private_key: &[u8],
) -> Result<zeroize::Zeroizing<Vec<u8>>, CryptoFailure> {
    if private_key.len() == 34 && private_key[0] == 0x04 && private_key[1] == 0x20 {
        return Ok(zeroize::Zeroizing::new(private_key[2..].to_vec()));
    }
    if private_key.len() == 32 {
        return Ok(zeroize::Zeroizing::new(private_key.to_vec()));
    }
    Err(parse(LOAD_PRIVATE))
}

fn material_from_pkcs8(der: &[u8]) -> Result<(zeroize::Zeroizing<Vec<u8>>, i32), CryptoFailure> {
    let info = pkcs8::PrivateKeyInfoRef::from_der(der).map_err(|_| parse(LOAD_PRIVATE))?;
    let ed25519 = pkcs8::ObjectIdentifier::new_unwrap(OID_ED25519);
    let x25519 = pkcs8::ObjectIdentifier::new_unwrap(OID_X25519);
    let ec = pkcs8::ObjectIdentifier::new_unwrap("1.2.840.10045.2.1");
    if info.algorithm.oid == ed25519 {
        let seed = curve_seed_from_private(info.private_key.as_bytes())?;
        // A version-2 key carries its public key: one that is not the
        // seed's own, or not a whole number of bytes, is refused, as
        // ed25519-dalek does.
        if let Some(public) = info.public_key
            && (public.as_bytes().is_none()
                || crate::crypto::ed25519_public_key(&seed).as_deref() != public.as_bytes())
        {
            return Err(parse(LOAD_PRIVATE));
        }
        return Ok((seed, KEY_ALG_ED25519));
    }
    if info.algorithm.oid == x25519 {
        return Ok((
            curve_seed_from_private(info.private_key.as_bytes())?,
            KEY_ALG_X25519,
        ));
    }
    if info.algorithm.oid == ec {
        let key = p256::SecretKey::from_pkcs8_der(der).map_err(|_| parse(LOAD_PRIVATE))?;
        return Ok((
            zeroize::Zeroizing::new(key.to_bytes().to_vec()),
            KEY_ALG_ECDSA_P256,
        ));
    }
    Err(CryptoFailure::UnsupportedAlgorithm {
        operation: LOAD_PRIVATE,
    })
}

/// Ceilings on the key-derivation cost of an encrypted PEM, checked before
/// any derivation: the parameters come from the file, so without them a hostile
/// key aborts the process (scrypt memory is 128 · r · N bytes) or hangs it
/// (PBKDF2 iterations). The scrypt ceilings are the parameters `ExportPem`
/// writes (N = 2^17, r = 8, p = 1, 128 MiB); the PBKDF2 ceiling is far above
/// the OpenSSL default (2048) and the OWASP recommendation for HMAC-SHA-256.
const SCRYPT_LOG_COST: u8 = 17;
const SCRYPT_MAX_COST: u64 = 1 << SCRYPT_LOG_COST;
/// Salt and IV lengths of a new encrypted PEM (the `pkcs5` defaults).
const PBES2_SALT_BYTES: usize = 16;
const PBES2_IV_BYTES: usize = 16;
const SCRYPT_MAX_BLOCK_SIZE: u16 = 8;
const SCRYPT_MAX_PARALLELIZATION: u16 = 1;
const PBKDF2_MAX_ITERATIONS: u32 = 2_000_000;

/// Whether the PBES2 key derivation of an encrypted PEM is within the ceilings.
/// PBES1 and unknown schemes are refused by `decrypt` itself.
fn kdf_cost_is_bounded(scheme: &pkcs8::pkcs5::EncryptionScheme) -> bool {
    use pkcs8::pkcs5::pbes2::Kdf;
    let Some(parameters) = scheme.pbes2() else {
        return true;
    };
    match &parameters.kdf {
        Kdf::Scrypt(scrypt) => {
            scrypt.cost_parameter <= SCRYPT_MAX_COST
                && scrypt.block_size <= SCRYPT_MAX_BLOCK_SIZE
                && scrypt.parallelization <= SCRYPT_MAX_PARALLELIZATION
        }
        Kdf::Pbkdf2(pbkdf2) => pbkdf2.iteration_count <= PBKDF2_MAX_ITERATIONS,
        _ => false,
    }
}

/// Loads one private key. `password == None` is NULL: plaintext PKCS#8 only.
/// A password on an unencrypted key, or more than one PEM block, is `PARSE_ERROR`.
/// A wrong password is `WRONG_PASSWORD` and the password is not copied into the error.
pub fn bn_load_private_pem(
    pem: &str,
    password: Option<&str>,
) -> Result<crate::crypto_asymmetric::PrivateKeyEntry, CryptoFailure> {
    let (label, der) = one_pem_block(pem, LOAD_PRIVATE)?;
    let pkcs8 = if label == LABEL_ENCRYPTED {
        let Some(password) = password else {
            return Err(CryptoFailure::WrongPassword {
                operation: LOAD_PRIVATE,
            });
        };
        let info = pkcs8::EncryptedPrivateKeyInfoRef::from_der(der.as_slice())
            .map_err(|_| parse(LOAD_PRIVATE))?;
        if !kdf_cost_is_bounded(&info.encryption_algorithm) {
            return Err(parse(LOAD_PRIVATE));
        }
        let secret =
            info.decrypt(password.as_bytes())
                .map_err(|_| CryptoFailure::WrongPassword {
                    operation: LOAD_PRIVATE,
                })?;
        material_from_pkcs8(secret.as_bytes())?
    } else if label == LABEL_PRIVATE {
        if password.is_some() {
            return Err(parse(LOAD_PRIVATE));
        }
        material_from_pkcs8(&der)?
    } else {
        return Err(parse(LOAD_PRIVATE));
    };
    private_entry_from_seed(pkcs8.0, pkcs8.1)
}

/// Loads one SPKI public key. A private PEM is `PARSE_ERROR`, not a guessed public half.
pub fn bn_load_public_pem(
    pem: &str,
) -> Result<crate::crypto_asymmetric::PublicKeyEntry, CryptoFailure> {
    let (label, der) = one_pem_block(pem, LOAD_PUBLIC)?;
    if label != LABEL_PUBLIC {
        return Err(parse(LOAD_PUBLIC));
    }
    public_entry_from_spki(&der)
}
