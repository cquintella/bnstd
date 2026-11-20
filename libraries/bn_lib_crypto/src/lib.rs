// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNCrypto` — an external library module (`IMPORT BNCrypto`), served through
//! the provider seam. This file marshals `Value` arguments and diagnostics and
//! owns the interpreter-side `Bytes` registry; the digests and hex codecs live
//! in `bn_rt::crypto`, shared with the compiled path so the two backends cannot
//! drift. Nothing here is language.

#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "DEC-55 tier 3"
)]

use std::collections::HashMap;
use zeroize::Zeroize;

use bn_crypto::crypto_error::CryptoFailure;
use bn_diag::Diagnostic;
use bn_source::Span;
use bn_types::IntegerType;
use bn_value::{Handle, Value, shared_string};

use bn_interp::provider::{CoreContext, Provider};
use bn_interp::{
    name_not_found, require_arity_pub as require_arity, runtime_error_pub as runtime_error,
    type_mismatch,
};

pub const NAME: &str = "BNCrypto";

use bn_crypto::crypto::KeyEntry;
use bn_crypto::crypto_abi::{PrivateKeyEntry, PublicKeyEntry, SecretKeyEntry};
use bn_crypto::crypto_policy::CryptoPolicy;
use bn_value::RecordValue;

/// Interpreter-side owner of the `BNCrypto` key and secret handles. `BNCrypto.Bytes` live in
/// the one store of `bn_crypto::crypto_abi`, shared with `BNWeb` and with compiled programs,
/// so a handle names the same bytes whichever library made it.
#[derive(Debug, Default)]
pub struct CryptoProvider {
    keys: HashMap<u64, KeyEntry>,
    key_holders: HashMap<u64, usize>,
    secrets: HashMap<u64, zeroize::Zeroizing<Vec<u8>>>,
    secret_holders: HashMap<u64, usize>,
    secret_keys: HashMap<u64, SecretKeyEntry>,
    secret_key_holders: HashMap<u64, usize>,
    public_keys: HashMap<u64, PublicKeyEntry>,
    public_key_holders: HashMap<u64, usize>,
    private_keys: HashMap<u64, PrivateKeyEntry>,
    private_key_holders: HashMap<u64, usize>,
    hashers: HashMap<Handle, i64>,
    mac_streams: HashMap<Handle, i64>,
    next: u64,
}

const KIND_BYTES: &str = "Bytes";
const KIND_SECRET: &str = "Secret";
const KIND_KEY: &str = "Key";
const KIND_SECRET_KEY: &str = "SecretKey";
const KIND_PUBLIC_KEY: &str = "PublicKey";
const KIND_PRIVATE_KEY: &str = "PrivateKey";

fn crypto_handle(kind: &str, id: u64) -> Value {
    Value::LibraryHandle {
        provider: shared_string(NAME),
        kind: shared_string(kind),
        id,
    }
}

fn crypto_id(value: &Value, expected_kind: &str) -> Option<u64> {
    let Value::LibraryHandle { provider, kind, id } = value else {
        return None;
    };
    (provider.as_ref() == NAME && kind.as_ref() == expected_kind).then_some(*id)
}

fn crypto_any_key_id(value: &Value) -> Option<u64> {
    let Value::LibraryHandle { provider, kind, id } = value else {
        return None;
    };
    (provider.as_ref() == NAME
        && matches!(kind.as_ref(), KIND_KEY | KIND_PUBLIC_KEY | KIND_PRIVATE_KEY))
    .then_some(*id)
}

/// Inserts raw bytes into the shared crypto buffer store and returns a `BNCrypto.Bytes` handle.
#[must_use]
pub fn insert_crypto_bytes(bytes: Vec<u8>) -> Value {
    let handle = bn_crypto::crypto_abi::store(bytes);
    crypto_handle(KIND_BYTES, handle)
}

include!("ops_basic.rs");
include!("ops_symmetric.rs");
include!("ops_asymmetric.rs");

impl Provider for CryptoProvider {
    fn call(
        &mut self,
        core: &mut dyn CoreContext,
        member: &str,
        arguments: Vec<Value>,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        self.call_slice(core, None, member, &arguments, span)
    }

    fn call_slice(
        &mut self,
        core: &mut dyn CoreContext,
        _member_id: Option<u16>,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        let method = member.rsplit('.').next().unwrap_or_default();
        match method {
            "SHA256" | "SHA512" | "FromText" | "FromHex" | "Length" | "ToHex" | "Slice"
            | "ToBytes" | "ConstantTimeEquals" | "NewSecret" | "SecretFromText" => {
                self.digest_or_buffer(method, member, arguments, span)
            }
            "SealAesGcm" | "SealChaCha20" | "OpenAesGcm" | "OpenChaCha20" => {
                self.aead(method, member, arguments, span)
            }
            "HmacSha256" | "VerifyHmacSha256" | "Argon2id" => {
                self.mac_or_kdf(method, member, arguments, span)
            }
            "Ed25519PublicKey" | "Ed25519Sign" | "Ed25519Verify" | "EcdsaP256PublicKey"
            | "EcdsaP256Sign" | "EcdsaP256Verify" => {
                self.signature(method, member, arguments, span)
            }
            "MlKemKeypair" | "MlKemEncapsulate" | "MlKemDecapsulate" | "MlDsaKeypair"
            | "MlDsaSign" | "MlDsaVerify" => self.post_quantum(method, member, arguments, span),
            "NewKeyPair"
            | "NewKeyPairFor"
            | "NewKeyPairWith"
            | "PublicKey"
            | "Sign"
            | "SignFile"
            | "VerifyFile"
            | "ExportPem"
            | "ExportPemUnencrypted"
            | "Fingerprint"
            | "LoadPrivateKey"
            | "LoadPublicKey" => {
                self.asymmetric_op(core.host().filesystem(), method, member, arguments, span)
            }
            "Verify" if arguments.len() == 3 => {
                self.asymmetric_op(core.host().filesystem(), method, member, arguments, span)
            }
            "Id" => {
                if arguments
                    .first()
                    .and_then(crypto_any_key_id)
                    .is_some_and(|h| {
                        self.public_keys.contains_key(&h) || self.private_keys.contains_key(&h)
                    })
                {
                    self.asymmetric_op(core.host().filesystem(), method, member, arguments, span)
                } else {
                    self.secret_key_op(core.host().filesystem(), method, member, arguments, span)
                }
            }
            "Algorithm" => {
                if arguments
                    .first()
                    .and_then(crypto_any_key_id)
                    .is_some_and(|h| {
                        self.public_keys.contains_key(&h) || self.private_keys.contains_key(&h)
                    })
                {
                    self.asymmetric_op(core.host().filesystem(), method, member, arguments, span)
                } else {
                    self.key_or_entropy(method, member, arguments, span)
                }
            }
            "Zeroize" => {
                if arguments
                    .first()
                    .and_then(|v| crypto_id(v, KIND_PRIVATE_KEY))
                    .is_some_and(|h| self.private_keys.contains_key(&h))
                {
                    self.asymmetric_op(core.host().filesystem(), method, member, arguments, span)
                } else {
                    self.key_or_entropy(method, member, arguments, span)
                }
            }
            "RandomBytes" | "GenerateNonce" | "GenerateKey" | "ImportKey" => {
                self.key_or_entropy(method, member, arguments, span)
            }
            "RandomInt"
            | "RandomToken"
            | "RandomUuidV4"
            | "UuidV7"
            | "RandomPassword"
            | "RandomPasswordFields" => csprng_dispatch(method, member, arguments, span),
            "NewSecretKey" | "NewSecretKeyWith" | "SecretKeyFromBytes" | "WrapKey"
            | "UnwrapKey" | "UnwrapKeyWith" | "Bits" | "Purpose" | "ExportSecret" | "Encrypt"
            | "Decrypt" | "EncryptText" | "DecryptText" | "EncryptFile" | "DecryptFile" => {
                self.secret_key_op(core.host().filesystem(), method, member, arguments, span)
            }
            "EncryptWith" | "DecryptWith" => self.aead_with_op(method, member, arguments, span),
            "EncryptFileWithPassword" | "DecryptFileWithPassword" => {
                password_file_op(core.host().filesystem(), method, member, arguments, span)
            }
            "HashPasswordWith" | "NeedsRehash" | "DeriveKey" | "DeriveSubkey" => {
                self.kdf_options_op(method, member, arguments, span)
            }
            "Hash" | "HashText" | "HashFile" | "HashWith" | "Update" | "Finish" | "Verify" => {
                self.hash_op(core, method, member, arguments, span)
            }
            "Mac" | "VerifyMac" | "MacWith" => self.mac_op(method, member, arguments, span),
            "HashPassword" | "VerifyPassword" | "Hkdf" => {
                self.password_op(method, member, arguments, span)
            }
            "ToText" | "ToBase64" | "FromBase64" | "ToBase64Url" | "FromBase64Url" | "Concat"
            | "ToPem" | "FromPem" => Self::encoding_op(method, member, arguments, span),
            "Crc32" | "Crc32c" | "Adler32" | "XxHash64" | "VerifyFileChecksum" => {
                Self::checksum_op(core.host().filesystem(), method, member, arguments, span)
            }
            "New" | "NewWith" if member.contains("Hasher") => {
                self.hash_op(core, method, member, arguments, span)
            }
            "New" | "NewWith" if member.contains("MacStream") => {
                self.mac_stream_new(core, member, arguments, span)
            }
            "HashWithFields" => {
                require_arity(member, arguments, 4, span)?;
                let policy = Value::Record {
                    record: RecordValue::new(
                        "Policy",
                        vec![arguments[2].clone(), arguments[3].clone()],
                    ),
                };
                let opts = Value::Record {
                    record: RecordValue::new("HashOptions", vec![arguments[1].clone(), policy]),
                };
                self.hash_op(
                    core,
                    "HashWith",
                    member,
                    &[arguments[0].clone(), opts],
                    span,
                )
            }
            "NewFields" if member.contains("Hasher") => {
                require_arity(member, arguments, 3, span)?;
                let policy = Value::Record {
                    record: RecordValue::new(
                        "Policy",
                        vec![arguments[1].clone(), arguments[2].clone()],
                    ),
                };
                let opts = Value::Record {
                    record: RecordValue::new("HashOptions", vec![arguments[0].clone(), policy]),
                };
                self.hash_op(core, "NewWith", member, &[opts], span)
            }
            "NewFields" if member.contains("MacStream") => {
                require_arity(member, arguments, 4, span)?;
                let policy = Value::Record {
                    record: RecordValue::new(
                        "Policy",
                        vec![arguments[2].clone(), arguments[3].clone()],
                    ),
                };
                let opts = Value::Record {
                    record: RecordValue::new("MacOptions", vec![arguments[1].clone(), policy]),
                };
                self.mac_stream_new(core, member, &[arguments[0].clone(), opts], span)
            }
            "MacWithFields" => {
                require_arity(member, arguments, 5, span)?;
                let policy = Value::Record {
                    record: RecordValue::new(
                        "Policy",
                        vec![arguments[3].clone(), arguments[4].clone()],
                    ),
                };
                let opts = Value::Record {
                    record: RecordValue::new("MacOptions", vec![arguments[2].clone(), policy]),
                };
                self.mac_op(
                    "MacWith",
                    member,
                    &[arguments[0].clone(), arguments[1].clone(), opts],
                    span,
                )
            }
            "EncryptWithFields" => {
                require_arity(member, arguments, 5, span)?;
                let opts = Value::Record {
                    record: RecordValue::new(
                        "AeadOptions",
                        vec![
                            arguments[2].clone(),
                            arguments[3].clone(),
                            arguments[4].clone(),
                        ],
                    ),
                };
                self.aead_with_op(
                    "EncryptWith",
                    member,
                    &[arguments[0].clone(), arguments[1].clone(), opts],
                    span,
                )
            }
            "DecryptWithFields" => {
                require_arity(member, arguments, 4, span)?;
                let opts = Value::Record {
                    record: RecordValue::new(
                        "AeadOptions",
                        vec![
                            arguments[2].clone(),
                            arguments[3].clone(),
                            Value::Boolean(false),
                        ],
                    ),
                };
                self.aead_with_op(
                    "DecryptWith",
                    member,
                    &[arguments[0].clone(), arguments[1].clone(), opts],
                    span,
                )
            }
            "GenerateFields" => {
                require_arity(member, arguments, 3, span)?;
                let policy = Value::Record {
                    record: RecordValue::new(
                        "Policy",
                        vec![arguments[1].clone(), arguments[2].clone()],
                    ),
                };
                let opts = Value::Record {
                    record: RecordValue::new("KeyPairOptions", vec![arguments[0].clone(), policy]),
                };
                let kp = self.asymmetric_op(
                    core.host().filesystem(),
                    "NewKeyPairWith",
                    member,
                    &[opts],
                    span,
                )?;
                match kp {
                    Value::Record { record } if record.len() >= 2 => {
                        Ok(record.get(1).cloned().unwrap_or(Value::Null))
                    }
                    other => Ok(other),
                }
            }
            "CONSTRUCTOR" => Ok(Value::Null),
            _ => Err(name_not_found(method, "BNCrypto function", span)),
        }
    }

    fn allocate(&mut self, class: &str, _span: Span) -> Option<Result<Value, Diagnostic>> {
        let base = class.rsplit('.').next();
        if base == Some("Bytes") {
            Some(Ok(insert_crypto_bytes(Vec::new())))
        } else if base == Some("Key") {
            Some(Ok(self.insert_key(0, zeroize::Zeroizing::new(Vec::new()))))
        } else if base == Some("Secret") {
            Some(Ok(self.insert_secret(Vec::new())))
        } else if base == Some("SecretKey") {
            Some(Ok(self.insert_secret_key(SecretKeyEntry {
                material: zeroize::Zeroizing::new(Vec::new()),
                bits: 0,
                purpose: String::new(),
                alg: String::new(),
                zeroized: false,
            })))
        } else if base == Some("PublicKey") {
            Some(Ok(self.insert_public_key(PublicKeyEntry {
                spki: Vec::new(),
                raw: Vec::new(),
                algorithm: 0,
                key_id: String::new(),
            })))
        } else if base == Some("PrivateKey") {
            Some(Ok(self.insert_private_key(PrivateKeyEntry {
                seed: zeroize::Zeroizing::new(Vec::new()),
                spki: Vec::new(),
                raw_public: Vec::new(),
                algorithm: 0,
                key_id: String::new(),
                zeroized: false,
            })))
        } else {
            None
        }
    }

    fn retain(&mut self, value: &Value, span: Span) -> Option<Result<(), Diagnostic>> {
        match value {
            Value::LibraryHandle { provider, kind, id } if provider.as_ref() == NAME => {
                match kind.as_ref() {
                    KIND_BYTES => Some(if bn_crypto::crypto_abi::retain_bytes(*id) {
                        Ok(())
                    } else {
                        Err(released_bytes(span))
                    }),
                    KIND_KEY | KIND_PUBLIC_KEY | KIND_PRIVATE_KEY => {
                        Some(if let Some(holders) = self.key_holders.get_mut(id) {
                            *holders += 1;
                            Ok(())
                        } else if let Some(holders) = self.public_key_holders.get_mut(id) {
                            *holders += 1;
                            Ok(())
                        } else if let Some(holders) = self.private_key_holders.get_mut(id) {
                            *holders += 1;
                            Ok(())
                        } else {
                            Err(runtime_error(
                                bn_diag::DiagId::USE_AFTER_RELEASE,
                                bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                                span,
                            ))
                        })
                    }
                    KIND_SECRET => Some(match self.secret_holders.get_mut(id) {
                        Some(holders) => {
                            *holders += 1;
                            Ok(())
                        }
                        None => Err(runtime_error(
                            bn_diag::DiagId::USE_AFTER_RELEASE,
                            "BNCrypto.Secret was already released",
                            span,
                        )),
                    }),
                    KIND_SECRET_KEY => Some(match self.secret_key_holders.get_mut(id) {
                        Some(holders) => {
                            *holders += 1;
                            Ok(())
                        }
                        None => Err(runtime_error(
                            bn_diag::DiagId::USE_AFTER_RELEASE,
                            "BNCrypto.SecretKey was already released",
                            span,
                        )),
                    }),
                    _ => None,
                }
            }
            Value::Object { handle, .. } => {
                if let Some(stream_id) = self.hashers.get(handle).copied() {
                    let _ = bn_crypto::crypto::retain_hasher(stream_id);
                    return Some(Ok(()));
                }
                if let Some(stream_id) = self.mac_streams.get(handle).copied() {
                    let _ = bn_crypto::crypto::retain_mac_stream(stream_id);
                    return Some(Ok(()));
                }
                None
            }
            _ => None,
        }
    }

    fn release(&mut self, value: &Value, span: Span) -> Option<Result<(), Diagnostic>> {
        match value {
            Value::LibraryHandle { provider, kind, id } if provider.as_ref() == NAME => {
                match kind.as_ref() {
                    KIND_BYTES => Some(if bn_crypto::crypto_abi::release_bytes(*id) {
                        Ok(())
                    } else {
                        Err(released_bytes(span))
                    }),
                    KIND_KEY | KIND_PUBLIC_KEY | KIND_PRIVATE_KEY => {
                        Some(self.release_crypto_key(*id, span))
                    }
                    KIND_SECRET => Some(if let Some(holders) = self.secret_holders.get_mut(id) {
                        *holders -= 1;
                        if *holders == 0 {
                            self.secret_holders.remove(id);
                            if let Some(mut buf) = self.secrets.remove(id) {
                                buf.zeroize();
                            }
                        }
                        Ok(())
                    } else {
                        Err(runtime_error(
                            bn_diag::DiagId::USE_AFTER_RELEASE,
                            "BNCrypto.Secret was already released",
                            span,
                        ))
                    }),
                    KIND_SECRET_KEY => {
                        Some(if let Some(holders) = self.secret_key_holders.get_mut(id) {
                            *holders -= 1;
                            if *holders == 0 {
                                self.secret_key_holders.remove(id);
                                if let Some(mut entry) = self.secret_keys.remove(id) {
                                    entry.material.as_mut_slice().zeroize();
                                }
                            }
                            Ok(())
                        } else {
                            Err(runtime_error(
                                bn_diag::DiagId::USE_AFTER_RELEASE,
                                "BNCrypto.SecretKey was already released",
                                span,
                            ))
                        })
                    }
                    _ => None,
                }
            }
            Value::Object { handle, .. } => {
                if let Some(stream_id) = self.hashers.get(handle).copied() {
                    self.release_stream_handle(stream_id, *handle, true);
                    return Some(Ok(()));
                }
                if let Some(stream_id) = self.mac_streams.get(handle).copied() {
                    self.release_stream_handle(stream_id, *handle, false);
                    return Some(Ok(()));
                }
                None
            }
            _ => None,
        }
    }
}

impl CryptoProvider {
    /// Drops one native holder. The object-to-handle map entry goes away with
    /// the last holder, or when the native entry was already consumed.
    fn release_stream_handle(&mut self, stream_id: i64, handle: Handle, hasher: bool) {
        let gone = if hasher {
            bn_crypto::crypto::release_hasher(stream_id)
        } else {
            bn_crypto::crypto::release_mac_stream(stream_id)
        };
        // One holder remains: the map still names the native entry. The last
        // holder, or a native entry finish already consumed, drops the map.
        if !matches!(gone, Ok(false)) {
            if hasher {
                self.hashers.remove(&handle);
            } else {
                self.mac_streams.remove(&handle);
            }
        }
    }
}

/// A `BNCrypto` `Error` value, as the native ABI records it.
#[allow(clippy::unnecessary_wraps)] // Every call site returns it as its result.
fn failure(failure: &CryptoFailure) -> Result<Value, Diagnostic> {
    Ok(Value::error_report(
        failure.code(),
        failure.operation(),
        failure.message(),
        failure.cause(),
    ))
}

include!("helpers.rs");
include!("tests.rs");
