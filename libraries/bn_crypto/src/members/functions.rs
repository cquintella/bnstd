// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The module-level `BNCrypto` functions: randomness, digests, encodings,
//! envelopes, files, explicit-nonce AEAD, MACs, password hashing and key
//! derivation, signatures and the post-quantum primitives.

use super::{
    Aead, Argon2Params, CryptoFailure, Done, Fail, HASH_SHA256, Input, KeyEntry, KeyValue,
    MAC_HMAC_SHA256, Output, PrivateKeyValue, PublicKeyValue, Zeroizing, bn_ctx, bn_hash,
    bn_hash_file, bn_mac, bn_mac_verify, boolean, bytes, c_char, catalog, crypto, crypto_csprng,
    crypto_encoding, decode_hex, export_void, generate_private_entry, host_text, key_material,
    member, new_bytes, new_secret_key, optional_text, policy, private_material, public_material,
    publish, required_key_length, secret_key_material, sha256_hex, sha512_hex, stop_member, text,
    void_member, zeroize_bytes,
};
use bn_core_crypto::catalog::generated::crypto as txt;

// --- Randomness ---------------------------------------------------------------

member!(bn_crypto_random_bytes(length: i32) -> u64, catalog("op.random_bytes"), |ctx| {
    new_bytes(ctx, crypto_csprng::random_bytes(i128::from(length))?)
});

member!(bn_crypto_random_int(min: i32, max: i32) -> i64, catalog("op.random_int"), |_ctx| {
    Ok(crypto_csprng::random_int(i64::from(min), i64::from(max))?)
});

member!(bn_crypto_random_token(n_bytes: i32) -> *mut c_char, catalog("op.random_token"), |ctx| {
    host_text(ctx, &crypto_csprng::random_token(i64::from(n_bytes))?)
});

stop_member!(bn_crypto_random_uuid_v4() -> *mut c_char, |ctx| {
    host_text(ctx, &crypto_csprng::random_uuid_v4()?)
});

stop_member!(bn_crypto_uuid_v7() -> *mut c_char, |ctx| {
    host_text(ctx, &crypto_csprng::uuid_v7()?)
});

// A negative length is length 0, which the core refuses.
member!(
    bn_crypto_random_password_fields(
        length: i32,
        upper: i32,
        lower: i32,
        digits: i32,
        symbols: i32
    ) -> *mut c_char,
    catalog("op.random_password"),
    |ctx| {
        let options = crypto_csprng::PasswordGenOptions {
            length: usize::try_from(length).unwrap_or(0),
            include_uppercase: upper != 0,
            include_lowercase: lower != 0,
            include_digits: digits != 0,
            include_symbols: symbols != 0,
        };
        host_text(ctx, &crypto_csprng::random_password(options)?)
    }
);

member!(bn_crypto_generate_nonce(algorithm: i32) -> u64, catalog("op.generate_nonce"), |ctx| {
    new_bytes(ctx, crypto::generate_nonce(algorithm)?)
});

member!(bn_crypto_generate_key(algorithm: i32) -> u64, catalog("op.generate_key"), |ctx| {
    let material = crypto::generate_key_material(algorithm)?;
    publish(ctx, KeyValue(KeyEntry::new(algorithm, &material)))
});

member!(
    bn_crypto_import_key(material: u64, algorithm: i32) -> u64,
    catalog("op.import_key"),
    |ctx| {
        let expected =
            required_key_length(algorithm).ok_or(CryptoFailure::Algorithm(algorithm))?;
        let material = bytes(ctx, material)?;
        if material.len() != expected {
            return Err(CryptoFailure::KeyLength {
                expected,
                actual: material.len(),
            }
            .into());
        }
        publish(ctx, KeyValue(KeyEntry::new(algorithm, &material)))
    }
);

// --- Digests ------------------------------------------------------------------

stop_member!(bn_crypto_sha256(data: *const c_char) -> *mut c_char, |ctx| {
    host_text(ctx, &sha256_hex(text(ctx, data)?.as_bytes()))
});

stop_member!(bn_crypto_sha512(data: *const c_char) -> *mut c_char, |ctx| {
    host_text(ctx, &sha512_hex(text(ctx, data)?.as_bytes()))
});

stop_member!(bn_crypto_hash(data: u64) -> u64, |ctx| {
    new_bytes(ctx, bn_hash(&bytes(ctx, data)?, HASH_SHA256)?)
});

stop_member!(bn_crypto_hash_text(value: *const c_char) -> *mut c_char, |ctx| {
    host_text(ctx, &sha256_hex(text(ctx, value)?.as_bytes()))
});

member!(bn_crypto_hash_file(path: *const c_char) -> u64, catalog("op.hash_file"), |ctx| {
    let mut input = Input::open(ctx, text(ctx, path)?)?;
    new_bytes(ctx, bn_hash_file(&mut input, HASH_SHA256)?)
});

member!(
    bn_crypto_hash_with_fields(data: u64, alg: i32, allow_legacy: i32, fips_only: i32) -> u64,
    catalog("op.hash_with"),
    |ctx| {
        policy(allow_legacy, fips_only).admits_hash(alg)?;
        new_bytes(ctx, bn_hash(&bytes(ctx, data)?, alg)?)
    }
);

// --- Encodings ----------------------------------------------------------------

member!(bn_crypto_from_hex(value: *const c_char) -> u64, catalog("op.from_hex"), |ctx| {
    let value = text(ctx, value)?;
    let decoded = decode_hex(value).ok_or_else(|| CryptoFailure::Hex(value.to_owned()))?;
    new_bytes(ctx, decoded)
});

stop_member!(bn_crypto_from_text(value: *const c_char) -> u64, |ctx| {
    new_bytes(ctx, text(ctx, value)?.as_bytes().to_vec())
});

member!(bn_crypto_to_text(data: u64) -> *mut c_char, catalog("op.to_text"), |ctx| {
    host_text(ctx, &crypto_encoding::bn_bytes_to_text(&bytes(ctx, data)?)?)
});

stop_member!(bn_crypto_to_base64(data: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &crypto_encoding::bn_base64_encode(&bytes(ctx, data)?))
});

member!(bn_crypto_from_base64(value: *const c_char) -> u64, catalog("op.from_base64"), |ctx| {
    new_bytes(ctx, crypto_encoding::bn_base64_decode(text(ctx, value)?)?)
});

stop_member!(bn_crypto_to_base64_url(data: u64) -> *mut c_char, |ctx| {
    host_text(ctx, &crypto_encoding::bn_base64url_encode(&bytes(ctx, data)?))
});

member!(
    bn_crypto_from_base64_url(value: *const c_char) -> u64,
    catalog("op.from_base64url"),
    |ctx| {
        new_bytes(ctx, crypto_encoding::bn_base64url_decode(text(ctx, value)?)?)
    }
);

stop_member!(bn_crypto_concat(left: u64, right: u64) -> u64, |ctx| {
    let left = bytes(ctx, left)?;
    let right = bytes(ctx, right)?;
    new_bytes(ctx, crypto_encoding::bn_bytes_concat(&left, &right))
});

stop_member!(bn_crypto_to_pem(label: *const c_char, der: u64) -> *mut c_char, |ctx| {
    let label = text(ctx, label)?;
    host_text(ctx, &crypto_encoding::bn_pem_encode(label, &bytes(ctx, der)?))
});

member!(bn_crypto_from_pem(pem: *const c_char) -> u64, catalog("op.from_pem"), |ctx| {
    new_bytes(ctx, crypto_encoding::bn_pem_decode(text(ctx, pem)?)?)
});

stop_member!(bn_crypto_constant_time_equals(left: u64, right: u64) -> i32, |ctx| {
    let left = bytes(ctx, left)?;
    let right = bytes(ctx, right)?;
    Ok(boolean(crypto::constant_time_equals(&left, &right)))
});

#[allow(unsafe_code, reason = "C ABI exported symbol")]
#[unsafe(no_mangle)]
pub extern "C" fn bn_crypto_zeroize(ctx: *const bn_ctx, data: u64) {
    let body = move |ctx_ref: Option<&bn_ctx>| {
        if let Some(ctx) = ctx_ref {
            drop(zeroize_bytes(ctx, data));
        }
    };
    // SAFETY: the host passes a readable context for this call.
    unsafe { export_void(ctx, body) };
}

member!(bn_crypto_slice(data: u64, start: i32, length: i32) -> u64, catalog("op.slice"), |ctx| {
    let data = bytes(ctx, data)?;
    let range = usize::try_from(start)
        .ok()
        .zip(usize::try_from(length).ok())
        .and_then(|(from, count)| Some((from, from.checked_add(count)?)))
        .filter(|(_, end)| *end <= data.len());
    let Some((from, end)) = range else {
        return Err(CryptoFailure::Slice {
            start: i64::from(start),
            length: i64::from(length),
            size: data.len(),
        }
        .into());
    };
    new_bytes(ctx, data[from..end].to_vec())
});

// --- Sealed envelopes ---------------------------------------------------------

member!(bn_crypto_encrypt(key: u64, plaintext: u64) -> u64, catalog("op.encrypt"), |ctx| {
    let material = secret_key_material(ctx, key)?;
    let plaintext = bytes(ctx, plaintext)?;
    new_bytes(
        ctx,
        bn_core_crypto::crypto_envelope::bn_encrypt_envelope(&material, &plaintext)?,
    )
});

member!(bn_crypto_decrypt(key: u64, sealed: u64) -> u64, catalog("op.decrypt"), |ctx| {
    let material = secret_key_material(ctx, key)?;
    let sealed = bytes(ctx, sealed)?;
    new_bytes(
        ctx,
        bn_core_crypto::crypto_envelope::bn_decrypt_envelope(&material, &sealed)?,
    )
});

member!(
    bn_crypto_encrypt_with_fields(
        key: u64,
        plaintext: u64,
        alg: i32,
        aad: u64,
        include_key_id: i32
    ) -> u64,
    catalog("op.encrypt_with"),
    |ctx| {
        use bn_core_crypto::crypto_envelope::{
            EnvelopeOptions, admit_aead, bn_encrypt_envelope_with,
        };
        let material = secret_key_material(ctx, key)?;
        admit_aead(alg, catalog("op.encrypt_with"))?;
        let aad = bytes(ctx, aad)?;
        let plaintext = bytes(ctx, plaintext)?;
        let options = EnvelopeOptions {
            aad: &aad,
            include_key_id: include_key_id != 0,
        };
        new_bytes(ctx, bn_encrypt_envelope_with(&material, &plaintext, &options)?)
    }
);

member!(
    bn_crypto_decrypt_with_fields(key: u64, sealed: u64, alg: i32, aad: u64) -> u64,
    catalog("op.decrypt_with"),
    |ctx| {
        use bn_core_crypto::crypto_envelope::{admit_aead, bn_decrypt_envelope_with};
        let material = secret_key_material(ctx, key)?;
        admit_aead(alg, catalog("op.decrypt_with"))?;
        let aad = bytes(ctx, aad)?;
        let sealed = bytes(ctx, sealed)?;
        new_bytes(ctx, bn_decrypt_envelope_with(&material, &sealed, &aad)?)
    }
);

member!(
    bn_crypto_encrypt_text(key: u64, value: *const c_char) -> *mut c_char,
    catalog("op.encrypt_text"),
    |ctx| {
        let material = secret_key_material(ctx, key)?;
        let value = text(ctx, value)?;
        let sealed =
            bn_core_crypto::crypto_envelope::bn_encrypt_envelope(&material, value.as_bytes())?;
        host_text(ctx, &crypto_csprng::encode_base64url_unpadded(&sealed))
    }
);

member!(
    bn_crypto_decrypt_text(key: u64, token: *const c_char) -> *mut c_char,
    catalog("op.decrypt_text"),
    |ctx| {
        let material = secret_key_material(ctx, key)?;
        let sealed = crypto_csprng::decode_base64url(text(ctx, token)?)
            .ok_or(CryptoFailure::EnvelopeFormat)?;
        let plain = bn_core_crypto::crypto_envelope::bn_decrypt_envelope(&material, &sealed)?;
        let plain = String::from_utf8(plain).map_err(|_| CryptoFailure::Utf8)?;
        host_text(ctx, &plain)
    }
);

// --- Files --------------------------------------------------------------------

/// The material of the `SecretKey` handle for a file member: a zeroized key
/// is a key failure of `operation`.
fn file_key(ctx: &bn_ctx, key: u64, operation: &'static str) -> Done<Zeroizing<Vec<u8>>> {
    secret_key_material(ctx, key).map_err(|fail| match fail {
        Fail::Domain(CryptoFailure::ZeroizedKey) => CryptoFailure::Key(operation).into(),
        other => other,
    })
}

void_member!(
    bn_crypto_encrypt_file(key: u64, in_path: *const c_char, out_path: *const c_char),
    catalog("op.encrypt_file"),
    |ctx| {
        let in_path = text(ctx, in_path)?;
        let out_path = text(ctx, out_path)?;
        let key = file_key(ctx, key, catalog("op.encrypt_file"))?;
        let mut input = Input::open(ctx, in_path)?;
        Ok(bn_core_crypto::crypto_file::bn_encrypt_file(
            &key,
            &mut input,
            Output::creator(ctx, out_path),
        )?)
    }
);

void_member!(
    bn_crypto_decrypt_file(key: u64, in_path: *const c_char, out_path: *const c_char),
    catalog("op.decrypt_file"),
    |ctx| {
        let in_path = text(ctx, in_path)?;
        let out_path = text(ctx, out_path)?;
        let key = file_key(ctx, key, catalog("op.decrypt_file"))?;
        let mut input = Input::open(ctx, in_path)?;
        Ok(bn_core_crypto::crypto_file::bn_decrypt_file(
            &key,
            &mut input,
            Output::creator(ctx, out_path),
        )?)
    }
);

void_member!(
    bn_crypto_encrypt_file_with_password(
        in_path: *const c_char,
        out_path: *const c_char,
        password: *const c_char
    ),
    catalog("op.encrypt_file_with_password"),
    |ctx| {
        let in_path = text(ctx, in_path)?;
        let out_path = text(ctx, out_path)?;
        let password = text(ctx, password)?;
        let mut input = Input::open(ctx, in_path)?;
        Ok(bn_core_crypto::crypto_file::bn_encrypt_file_with_password(
            password,
            &mut input,
            Output::creator(ctx, out_path),
        )?)
    }
);

void_member!(
    bn_crypto_decrypt_file_with_password(
        in_path: *const c_char,
        out_path: *const c_char,
        password: *const c_char
    ),
    catalog("op.decrypt_file_with_password"),
    |ctx| {
        let in_path = text(ctx, in_path)?;
        let out_path = text(ctx, out_path)?;
        let password = text(ctx, password)?;
        let mut input = Input::open(ctx, in_path)?;
        Ok(bn_core_crypto::crypto_file::bn_decrypt_file_with_password(
            password,
            &mut input,
            Output::creator(ctx, out_path),
        )?)
    }
);

// --- Explicit-nonce AEAD (expert API) -----------------------------------------

/// Seals or opens under `algorithm` with the `Key` handle and three buffers.
fn aead(
    ctx: &bn_ctx,
    algorithm: Aead,
    seal: bool,
    key: u64,
    nonce: u64,
    message: u64,
    aad: u64,
) -> Done<u64> {
    let (code, operation) = match (algorithm, seal) {
        (Aead::Aes256Gcm, true) => (crypto::ALG_AES_GCM_256, txt::OP_SEAL_AES_GCM),
        (Aead::Aes256Gcm, false) => (crypto::ALG_AES_GCM_256, txt::OP_OPEN_AES_GCM),
        (Aead::ChaCha20Poly1305, true) => (crypto::ALG_CHACHA20_POLY1305, txt::OP_SEAL_CHACHA20),
        (Aead::ChaCha20Poly1305, false) => (crypto::ALG_CHACHA20_POLY1305, txt::OP_OPEN_CHACHA20),
    };
    let key = key_material(ctx, key, code, operation)?;
    let nonce = bytes(ctx, nonce)?;
    let message = bytes(ctx, message)?;
    let aad = bytes(ctx, aad)?;
    let result = if seal {
        crypto::seal(algorithm, &key, &nonce, &message, &aad).ok_or(CryptoFailure::Seal(algorithm))
    } else {
        crypto::open(algorithm, &key, &nonce, &message, &aad).ok_or(CryptoFailure::Open(algorithm))
    };
    new_bytes(ctx, result?)
}

member!(
    bn_crypto_seal_aes_gcm(key: u64, nonce: u64, plaintext: u64, aad: u64) -> u64,
    catalog("op.seal_aes_gcm"),
    |ctx| aead(ctx, Aead::Aes256Gcm, true, key, nonce, plaintext, aad)
);

member!(
    bn_crypto_open_aes_gcm(key: u64, nonce: u64, ciphertext: u64, aad: u64) -> u64,
    catalog("op.open_aes_gcm"),
    |ctx| aead(ctx, Aead::Aes256Gcm, false, key, nonce, ciphertext, aad)
);

member!(
    bn_crypto_seal_cha_cha20(key: u64, nonce: u64, plaintext: u64, aad: u64) -> u64,
    catalog("op.seal_chacha20"),
    |ctx| aead(ctx, Aead::ChaCha20Poly1305, true, key, nonce, plaintext, aad)
);

member!(
    bn_crypto_open_cha_cha20(key: u64, nonce: u64, ciphertext: u64, aad: u64) -> u64,
    catalog("op.open_chacha20"),
    |ctx| aead(ctx, Aead::ChaCha20Poly1305, false, key, nonce, ciphertext, aad)
);

// --- MACs ---------------------------------------------------------------------

stop_member!(bn_crypto_hmac_sha256(key: u64, data: u64) -> u64, |ctx| {
    let key = key_material(ctx, key, crypto::ALG_HMAC_SHA256, txt::OP_HMAC_SHA256)?;
    let data = bytes(ctx, data)?;
    new_bytes(ctx, crypto::hmac_sha256(&key, &data)?)
});

stop_member!(bn_crypto_verify_hmac_sha256(key: u64, data: u64, tag: u64) -> i32, |ctx| {
    let data = bytes(ctx, data)?;
    let tag = bytes(ctx, tag)?;
    match key_material(ctx, key, crypto::ALG_HMAC_SHA256, txt::OP_VERIFY_HMAC_SHA256) {
        Ok(key) => Ok(boolean(crypto::hmac_verify(&key, &data, &tag))),
        Err(Fail::Domain(_)) => Ok(boolean(false)),
        Err(stop) => Err(stop),
    }
});

member!(bn_crypto_mac(key: u64, data: u64) -> u64, catalog("op.mac"), |ctx| {
    let key = secret_key_material(ctx, key)?;
    let data = bytes(ctx, data)?;
    new_bytes(ctx, bn_mac(&key, &data, MAC_HMAC_SHA256)?)
});

stop_member!(bn_crypto_verify_mac(key: u64, data: u64, tag: u64) -> i32, |ctx| {
    let data = bytes(ctx, data)?;
    let tag = bytes(ctx, tag)?;
    match secret_key_material(ctx, key) {
        Ok(key) => Ok(boolean(bn_mac_verify(&key, &data, &tag, MAC_HMAC_SHA256))),
        Err(Fail::Domain(_)) => Ok(boolean(false)),
        Err(stop) => Err(stop),
    }
});

member!(
    bn_crypto_mac_with_fields(
        key: u64,
        data: u64,
        alg: i32,
        allow_legacy: i32,
        fips_only: i32
    ) -> u64,
    catalog("op.mac_with"),
    |ctx| {
        policy(allow_legacy, fips_only).admits_mac(alg)?;
        let key = secret_key_material(ctx, key)?;
        let data = bytes(ctx, data)?;
        new_bytes(ctx, bn_mac(&key, &data, alg)?)
    }
);

// --- Passwords and key derivation ---------------------------------------------

member!(
    bn_crypto_argon2id(
        password: u64,
        salt: u64,
        memory_kib: i32,
        iterations: i32,
        parallelism: i32
    ) -> u64,
    catalog("op.argon2id"),
    |ctx| {
        const ARGON2ID_TAG_BYTES: usize = 32;
        let (Ok(memory_kib), Ok(iterations), Ok(parallelism)) = (
            u32::try_from(memory_kib),
            u32::try_from(iterations),
            u32::try_from(parallelism),
        ) else {
            return Err(CryptoFailure::Argon2id.into());
        };
        let password = bytes(ctx, password)?;
        let salt = bytes(ctx, salt)?;
        let tag = crypto::argon2id(
            &password,
            &salt,
            Argon2Params {
                secret: &[],
                associated_data: &[],
                memory_kib,
                iterations,
                parallelism,
                tag_length: ARGON2ID_TAG_BYTES,
            },
        )
        .ok_or(CryptoFailure::Argon2id)?;
        new_bytes(ctx, tag)
    }
);

stop_member!(bn_crypto_hash_password(password: *const c_char) -> *mut c_char, |ctx| {
    let phc = bn_core_crypto::crypto_password::bn_hash_password(text(ctx, password)?)?;
    host_text(ctx, &phc)
});

stop_member!(
    bn_crypto_verify_password(password: *const c_char, phc: *const c_char) -> i32,
    |ctx| {
        let password = text(ctx, password)?;
        let phc = text(ctx, phc)?;
        Ok(boolean(bn_core_crypto::crypto_password::bn_verify_password(password, phc)))
    }
);

member!(
    bn_crypto_hash_password_with(
        password: *const c_char,
        memory_kib: i64,
        iterations: i64,
        parallelism: i64
    ) -> *mut c_char,
    catalog("op.hash_password_with"),
    |ctx| {
        use bn_core_crypto::crypto_password::{PasswordCost, bn_hash_password_with};
        let password = text(ctx, password)?;
        let cost = PasswordCost::from_options(memory_kib, iterations, parallelism).ok_or(
            CryptoFailure::PasswordCost {
                operation: catalog("op.hash_password_with"),
            },
        )?;
        host_text(ctx, &bn_hash_password_with(password, cost)?)
    }
);

stop_member!(
    bn_crypto_needs_rehash(
        phc: *const c_char,
        memory_kib: i64,
        iterations: i64,
        parallelism: i64
    ) -> i32,
    |ctx| {
        use bn_core_crypto::crypto_password::{PasswordCost, bn_needs_rehash};
        let phc = text(ctx, phc)?;
        let target = PasswordCost::target(memory_kib, iterations, parallelism);
        Ok(boolean(bn_needs_rehash(phc, target)))
    }
);

member!(
    bn_crypto_derive_key(password: *const c_char, salt: u64) -> u64,
    catalog("op.derive_key"),
    |ctx| {
        use bn_core_crypto::crypto_password::{bn_derive_key, derived_key_entry};
        let password = text(ctx, password)?;
        let salt = bytes(ctx, salt)?;
        let material = bn_derive_key(password, &salt)?;
        new_secret_key(ctx, derived_key_entry(material, "key.alg.argon2id"))
    }
);

member!(
    bn_crypto_derive_subkey(master: u64, context: *const c_char) -> u64,
    catalog("op.derive_subkey"),
    |ctx| {
        use bn_core_crypto::crypto_password::{bn_derive_subkey, derived_key_entry};
        let master = secret_key_material(ctx, master)?;
        let context = text(ctx, context)?;
        let material = bn_derive_subkey(&master, context)?;
        new_secret_key(ctx, derived_key_entry(material, "key.alg.hkdf"))
    }
);

member!(
    bn_crypto_hkdf(ikm: u64, salt: u64, info: u64, length: i32) -> u64,
    catalog("op.hkdf"),
    |ctx| {
        use bn_core_crypto::crypto_password::{bn_hkdf_sha256, derived_key_entry};
        let ikm = secret_key_material(ctx, ikm)?;
        let salt = bytes(ctx, salt)?;
        let info = bytes(ctx, info)?;
        let length = usize::try_from(length).map_err(|_| CryptoFailure::HkdfLength {
            operation: catalog("op.hkdf"),
        })?;
        let okm = Zeroizing::new(bn_hkdf_sha256(&ikm, &salt, &info, length)?);
        new_secret_key(ctx, derived_key_entry(okm, "key.alg.hkdf"))
    }
);

// --- Key pairs and signatures -------------------------------------------------

member!(
    bn_crypto_generate_fields(alg: i32, allow_legacy: i32, fips_only: i32) -> u64,
    catalog("op.new_key_pair_with"),
    |ctx| {
        policy(allow_legacy, fips_only).admits_key_pair(alg)?;
        publish(ctx, PrivateKeyValue(generate_private_entry(alg)?))
    }
);

member!(bn_crypto_sign(key: u64, message: u64) -> u64, catalog("op.sign"), |ctx| {
    use bn_core_crypto::crypto_sign::bn_sign;
    let (seed, algorithm) = private_material(ctx, key)?;
    let message = bytes(ctx, message)?;
    new_bytes(ctx, bn_sign(&seed, algorithm, &message)?)
});

stop_member!(bn_crypto_verify(key: u64, message: u64, signature: u64) -> i32, |ctx| {
    use bn_core_crypto::crypto_sign::bn_verify;
    let (raw, algorithm) = public_material(ctx, key)?;
    let message = bytes(ctx, message)?;
    let signature = bytes(ctx, signature)?;
    Ok(boolean(bn_verify(&raw, algorithm, &message, &signature)))
});

member!(bn_crypto_sign_file(key: u64, path: *const c_char) -> u64, catalog("op.sign_file"), |ctx| {
    use bn_core_crypto::crypto_sign::{SIGN_FILE, bn_sign_file};
    let path = text(ctx, path)?;
    let (seed, algorithm) = private_material(ctx, key)?;
    let mut input = Input::open(ctx, path).map_err(|_| CryptoFailure::Io {
        operation: SIGN_FILE,
    })?;
    new_bytes(ctx, bn_sign_file(&seed, algorithm, &mut input)?)
});

// A file that cannot be read verifies nothing.
stop_member!(
    bn_crypto_verify_file(key: u64, path: *const c_char, signature: u64) -> i32,
    |ctx| {
        use bn_core_crypto::crypto_sign::bn_verify_file;
        let path = text(ctx, path)?;
        let (raw, algorithm) = public_material(ctx, key)?;
        let signature = bytes(ctx, signature)?;
        Ok(boolean(Input::open(ctx, path).is_ok_and(|mut input| {
            bn_verify_file(&raw, algorithm, &mut input, &signature)
        })))
    }
);

member!(
    bn_crypto_load_private_key(pem: *const c_char, password: *const c_char) -> u64,
    catalog("op.load_private_key"),
    |ctx| {
        let pem = text(ctx, pem)?;
        let password = optional_text(ctx, password)?;
        let entry = bn_core_crypto::crypto_sign::bn_load_private_pem(pem, password)?;
        publish(ctx, PrivateKeyValue(entry))
    }
);

member!(bn_crypto_load_public_key(pem: *const c_char) -> u64, catalog("op.load_public_key"), |ctx| {
    let entry = bn_core_crypto::crypto_sign::bn_load_public_pem(text(ctx, pem)?)?;
    publish(ctx, PublicKeyValue(entry))
});

// --- Raw Ed25519 / ECDSA P-256 over a `Key` -----------------------------------

member!(bn_crypto_ed25519_public_key(key: u64) -> u64, catalog("op.ed25519_public_key"), |ctx| {
    let seed = key_material(ctx, key, crypto::ALG_ED25519, txt::OP_ED25519_PUBLIC_KEY)?;
    let public = crypto::ed25519_public_key(&seed)
        .ok_or(CryptoFailure::Key(txt::OP_ED25519_PUBLIC_KEY))?;
    new_bytes(ctx, public)
});

member!(bn_crypto_ed25519_sign(key: u64, message: u64) -> u64, catalog("op.ed25519_sign"), |ctx| {
    let seed = key_material(ctx, key, crypto::ALG_ED25519, txt::OP_ED25519_SIGN)?;
    let message = bytes(ctx, message)?;
    let signature =
        crypto::ed25519_sign(&seed, &message).ok_or(CryptoFailure::Key(txt::OP_ED25519_SIGN))?;
    new_bytes(ctx, signature)
});

stop_member!(
    bn_crypto_ed25519_verify(public_key: u64, message: u64, signature: u64) -> i32,
    |ctx| {
        let public_key = bytes(ctx, public_key)?;
        let message = bytes(ctx, message)?;
        let signature = bytes(ctx, signature)?;
        Ok(boolean(crypto::ed25519_verify(&public_key, &message, &signature)))
    }
);

member!(
    bn_crypto_ecdsa_p256_public_key(key: u64) -> u64,
    catalog("op.ecdsa_p256_public_key"),
    |ctx| {
        let scalar = key_material(ctx, key, crypto::ALG_ECDSA_P256, txt::OP_ECDSA_P256_PUBLIC_KEY)?;
        let public = crypto::p256_public_key(&scalar)
            .ok_or(CryptoFailure::Key(txt::OP_ECDSA_P256_PUBLIC_KEY))?;
        new_bytes(ctx, public)
    }
);

member!(
    bn_crypto_ecdsa_p256_sign(key: u64, message: u64) -> u64,
    catalog("op.ecdsa_p256_sign"),
    |ctx| {
        let scalar = key_material(ctx, key, crypto::ALG_ECDSA_P256, txt::OP_ECDSA_P256_SIGN)?;
        let message = bytes(ctx, message)?;
        let signature = crypto::p256_sign(&scalar, &message)
            .ok_or(CryptoFailure::Key(txt::OP_ECDSA_P256_SIGN))?;
        new_bytes(ctx, signature)
    }
);

stop_member!(
    bn_crypto_ecdsa_p256_verify(public_key: u64, message: u64, signature: u64) -> i32,
    |ctx| {
        let public_key = bytes(ctx, public_key)?;
        let message = bytes(ctx, message)?;
        let signature = bytes(ctx, signature)?;
        Ok(boolean(crypto::p256_verify(&public_key, &message, &signature)))
    }
);

// --- ML-KEM-768 / ML-DSA-65 (FIPS 203 / FIPS 204) -----------------------------

// `publicKey || privateKey`: BN has no tuple; both sizes are fixed.
member!(bn_crypto_ml_kem_keypair(seed: u64) -> u64, catalog("op.ml_kem_keypair"), |ctx| {
    let seed = key_material(ctx, seed, crypto::ALG_ML_KEM_768, txt::OP_ML_KEM_KEYPAIR)?;
    let (mut public, private) = crypto::ml_kem_keypair(&seed)
        .ok_or(CryptoFailure::Seed(txt::OP_ML_KEM_KEYPAIR))?;
    public.extend_from_slice(&private);
    new_bytes(ctx, public)
});

// `ciphertext || sharedSecret`, with fresh randomness on every call.
member!(
    bn_crypto_ml_kem_encapsulate(public_key: u64) -> u64,
    catalog("op.mlkem_encapsulate"),
    |ctx| {
        let public_key = bytes(ctx, public_key)?;
        let (mut ciphertext, secret) =
            crypto::ml_kem_encapsulate(&public_key).ok_or(CryptoFailure::EncapsulationKey)?;
        ciphertext.extend_from_slice(&secret);
        new_bytes(ctx, ciphertext)
    }
);

member!(
    bn_crypto_ml_kem_decapsulate(key: u64, ciphertext: u64) -> u64,
    catalog("op.mlkem_decapsulate"),
    |ctx| {
        let seed = key_material(ctx, key, crypto::ALG_ML_KEM_768, txt::OP_MLKEM_DECAPSULATE)?;
        let ciphertext = bytes(ctx, ciphertext)?;
        let secret =
            crypto::ml_kem_decapsulate(&seed, &ciphertext).ok_or(CryptoFailure::Decapsulate)?;
        new_bytes(ctx, secret)
    }
);

// `verifyingKey || seed`.
member!(bn_crypto_ml_dsa_keypair(seed: u64) -> u64, catalog("op.ml_dsa_keypair"), |ctx| {
    let seed = key_material(ctx, seed, crypto::ALG_ML_DSA_65, txt::OP_ML_DSA_KEYPAIR)?;
    let (mut public, private) = crypto::ml_dsa_keypair(&seed)
        .ok_or(CryptoFailure::Seed(txt::OP_ML_DSA_KEYPAIR))?;
    public.extend_from_slice(&private);
    new_bytes(ctx, public)
});

member!(bn_crypto_ml_dsa_sign(key: u64, message: u64) -> u64, catalog("op.mldsa_sign"), |ctx| {
    let seed = key_material(ctx, key, crypto::ALG_ML_DSA_65, txt::OP_MLDSA_SIGN)?;
    let message = bytes(ctx, message)?;
    let signature = crypto::ml_dsa_sign(&seed, &message).ok_or(CryptoFailure::SigningKey)?;
    new_bytes(ctx, signature)
});

stop_member!(
    bn_crypto_ml_dsa_verify(public_key: u64, message: u64, signature: u64) -> i32,
    |ctx| {
        let public_key = bytes(ctx, public_key)?;
        let message = bytes(ctx, message)?;
        let signature = bytes(ctx, signature)?;
        Ok(boolean(crypto::ml_dsa_verify(&public_key, &message, &signature)))
    }
);
