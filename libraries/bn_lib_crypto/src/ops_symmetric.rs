impl CryptoProvider {
    /// `HashPasswordWith`, `NeedsRehash`, `DeriveKey` and `DeriveSubkey`: the
    /// password and key-derivation calls that take options or derive a key.
    fn kdf_options_op(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 2, span)?;
        let text_at = |index: usize| match arguments.get(index) {
            Some(Value::String(text)) => Ok(text.to_string()),
            _ => Err(type_mismatch(
                bn_crypto::catalog::text("type.string.expected"),
                bn_crypto::catalog::text("type.string.found"),
                member,
                span,
            )),
        };
        match method {
            "HashPasswordWith" | "NeedsRehash" => {
                let record = options_record(
                    arguments,
                    1,
                    bn_crypto::catalog::text("type.password_options.expected"),
                    member,
                    span,
                )?;
                let field = |index: usize| match record.get(index) {
                    Some(Value::Integer(value, _)) => Ok(i64::try_from(*value).unwrap_or(i64::MIN)),
                    _ => Err(type_mismatch(
                        bn_crypto::catalog::text("type.integer.expected"),
                        bn_crypto::catalog::text("type.integer.found"),
                        member,
                        span,
                    )),
                };
                let (memory, iterations, parallelism) = (
                    field(PASSWORD_OPTS_MEMORY_FIELD)?,
                    field(PASSWORD_OPTS_ITERATIONS_FIELD)?,
                    field(PASSWORD_OPTS_PARALLELISM_FIELD)?,
                );
                let first = text_at(0)?;
                if method == "NeedsRehash" {
                    let target = bn_crypto::crypto_password::PasswordCost::target(
                        memory,
                        iterations,
                        parallelism,
                    );
                    return Ok(Value::Boolean(bn_crypto::crypto_password::bn_needs_rehash(
                        &first, target,
                    )));
                }
                let operation = bn_crypto::catalog::text("op.hash_password_with");
                let Some(cost) = bn_crypto::crypto_password::PasswordCost::from_options(
                    memory,
                    iterations,
                    parallelism,
                ) else {
                    return failure(&CryptoFailure::PasswordCost { operation });
                };
                match bn_crypto::crypto_password::bn_hash_password_with(&first, cost) {
                    Ok(phc) => Ok(Value::String(shared_string(phc.as_str()))),
                    Err(err) => failure(&err),
                }
            }
            "DeriveKey" => {
                let password = text_at(0)?;
                let salt = Self::bytes_at(arguments, 1, member, span)?;
                match bn_crypto::crypto_password::bn_derive_key(&password, &salt) {
                    Ok(material) => Ok(self.insert_secret_key(
                        bn_crypto::crypto_password::derived_key_entry(material, "key.alg.argon2id"),
                    )),
                    Err(err) => failure(&err),
                }
            }
            _ => {
                let Some(handle) = crypto_id(&arguments[0], KIND_SECRET_KEY) else {
                    return Err(type_mismatch(
                        bn_crypto::catalog::text("type.secret_key.expected"),
                        bn_crypto::catalog::text("type.secret_key.found"),
                        member,
                        span,
                    ));
                };
                let context = text_at(1)?;
                let entry = self.secret_keys.get(&handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                        span,
                    )
                })?;
                // A zeroized master is the `INVALID_ARGUMENT` failure, as an `Error`.
                if entry.zeroized {
                    return failure(&CryptoFailure::ZeroizedKey);
                }
                match bn_crypto::crypto_password::bn_derive_subkey(&entry.material, &context) {
                    Ok(material) => Ok(self.insert_secret_key(
                        bn_crypto::crypto_password::derived_key_entry(material, "key.alg.hkdf"),
                    )),
                    Err(err) => failure(&err),
                }
            }
        }
    }

    /// `EncryptWith(key, data, opts)` and `DecryptWith(key, sealed, opts)`:
    /// `opts` is an `AeadOptions` record (`alg`, `aad`, `includeKeyId`).
    fn aead_with_op(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 3, span)?;
        let Some(key_handle) = crypto_id(&arguments[0], KIND_SECRET_KEY) else {
            return Err(type_mismatch(
                bn_crypto::catalog::text("type.secret_key.expected"),
                bn_crypto::catalog::text("type.secret_key.found"),
                member,
                span,
            ));
        };
        let data = Self::bytes_at(arguments, 1, member, span)?;
        let record = options_record(
            arguments,
            2,
            bn_crypto::catalog::text("type.aead_options.expected"),
            member,
            span,
        )?;
        let alg = options_alg(record, member, span)?;
        let Some(aad_handle) = record.get(AEAD_OPTS_AAD_FIELD).and_then(|v| crypto_id(v, KIND_BYTES)) else {
            return Err(type_mismatch(
                bn_crypto::catalog::text("type.bytes.expected"),
                bn_crypto::catalog::text("type.bytes.found"),
                member,
                span,
            ));
        };
        let aad = buffer_vec(aad_handle, span)?;
        let include_key_id = matches!(
            record.get(AEAD_OPTS_INCLUDE_KEY_ID_FIELD),
            Some(Value::Boolean(true))
        );
        let entry = self.secret_keys.get(&key_handle).ok_or_else(|| {
            runtime_error(
                bn_diag::DiagId::USE_AFTER_RELEASE,
                bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                span,
            )
        })?;
        if entry.zeroized {
            return failure(&CryptoFailure::ZeroizedKey);
        }
        let operation = if method == "EncryptWith" {
            bn_crypto::catalog::text("op.encrypt_with")
        } else {
            bn_crypto::catalog::text("op.decrypt_with")
        };
        if alg != bn_crypto::crypto_envelope::AEAD_ALG_XCHACHA20_POLY1305 {
            return failure(&CryptoFailure::UnsupportedAlgorithm { operation });
        }
        let result = if method == "EncryptWith" {
            let options = bn_crypto::crypto_envelope::EnvelopeOptions {
                aad: &aad,
                include_key_id,
            };
            bn_crypto::crypto_envelope::bn_encrypt_envelope_with(&entry.material, &data, &options)
        } else {
            bn_crypto::crypto_envelope::bn_decrypt_envelope_with(&entry.material, &data, &aad)
        };
        match result {
            Ok(bytes) => Ok(insert_crypto_bytes(bytes)),
            Err(err) => failure(&err),
        }
    }

    fn secret(&self, handle: u64, span: Span) -> Result<&[u8], Diagnostic> {
        self.secrets
            .get(&handle)
            .map(|b| b.as_slice())
            .ok_or_else(|| {
                runtime_error(
                    bn_diag::DiagId::USE_AFTER_RELEASE,
                    "BNCrypto.Secret is invalid",
                    span,
                )
            })
    }

    fn secret_at(
        &self,
        arguments: &[Value],
        index: usize,
        member: &str,
        span: Span,
    ) -> Result<Vec<u8>, Diagnostic> {
        let Some(handle) = arguments.get(index).and_then(|v| crypto_id(v, KIND_SECRET)) else {
            return Err(type_mismatch(
                "BNCrypto.Secret",
                "non-BNCrypto.Secret value",
                member,
                span,
            ));
        };
        Ok(self.secret(handle, span)?.to_vec())
    }

    fn secret_key_at(
        &self,
        arguments: &[Value],
        index: usize,
        member: &str,
        span: Span,
    ) -> Result<&SecretKeyEntry, Diagnostic> {
        let Some(handle) = arguments.get(index).and_then(|v| crypto_id(v, KIND_SECRET_KEY)) else {
            return Err(type_mismatch(
                "BNCrypto.SecretKey",
                "non-SecretKey value",
                member,
                span,
            ));
        };
        self.secret_keys.get(&handle).ok_or_else(|| {
            runtime_error(
                bn_diag::DiagId::USE_AFTER_RELEASE,
                "BNCrypto.SecretKey is invalid",
                span,
            )
        })
    }

    #[allow(clippy::too_many_lines)]
    fn secret_key_op(
        &mut self,
        fs: &bn_rt::FsPolicy,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "NewSecretKey" => {
                let material = match bn_crypto::crypto::random_bytes(32) {
                    Ok(bytes) => bytes,
                    Err(f) => return failure(&f),
                };
                Ok(self.insert_secret_key(SecretKeyEntry {
                    material: zeroize::Zeroizing::new(material),
                    bits: 256,
                    purpose: "AEAD".into(),
                    alg: "AES256".into(),
                    zeroized: false,
                }))
            }
            "NewSecretKeyWith" => {
                require_arity(member, arguments, 1, span)?;
                let Value::Record { record } = &arguments[0] else {
                    return Err(type_mismatch(
                        "Crypto.KeyOptions",
                        "non-record value",
                        member,
                        span,
                    ));
                };
                let bits = match record.get(0) {
                    Some(Value::Integer(b, _)) => usize::try_from(*b).unwrap_or(256),
                    _ => 256,
                };
                let purpose = match record.get(1) {
                    Some(Value::String(s)) => s.to_string(),
                    _ => "AEAD".into(),
                };
                let alg = match record.get(2) {
                    Some(Value::String(s)) => s.to_string(),
                    _ => "AES256".into(),
                };
                let material = match bn_crypto::crypto::random_bytes((bits / 8) as i128) {
                    Ok(bytes) => bytes,
                    Err(f) => return failure(&f),
                };
                Ok(self.insert_secret_key(SecretKeyEntry {
                    material: zeroize::Zeroizing::new(material),
                    bits,
                    purpose,
                    alg,
                    zeroized: false,
                }))
            }
            "SecretKeyFromBytes" => {
                require_arity(member, arguments, 2, span)?;
                let bytes = Self::bytes_at(arguments, 0, member, span)?;
                let Value::String(purpose) = &arguments[1] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let bits = bytes.len() * 8;
                Ok(self.insert_secret_key(SecretKeyEntry {
                    material: zeroize::Zeroizing::new(bytes.clone()),
                    bits,
                    purpose: purpose.to_string(),
                    alg: "AES256".into(),
                    zeroized: false,
                }))
            }
            "WrapKey" => {
                require_arity(member, arguments, 2, span)?;
                let kek = self
                    .secret_key_at(arguments, 0, member, span)?
                    .material
                    .to_vec();
                let key_data = self
                    .secret_key_at(arguments, 1, member, span)?
                    .material
                    .to_vec();
                match bn_crypto::crypto::rfc3394_key_wrap(&kek, &key_data) {
                    Ok(wrapped) => Ok(insert_crypto_bytes(wrapped)),
                    Err(f) => failure(&f),
                }
            }
            "UnwrapKey" => {
                require_arity(member, arguments, 2, span)?;
                let kek = self
                    .secret_key_at(arguments, 0, member, span)?
                    .material
                    .to_vec();
                let wrapped = Self::bytes_at(arguments, 1, member, span)?;
                match bn_crypto::crypto::rfc3394_key_unwrap(&kek, &wrapped) {
                    Ok(unwrapped) => {
                        let bits = unwrapped.len() * 8;
                        Ok(self.insert_secret_key(SecretKeyEntry {
                            material: zeroize::Zeroizing::new(unwrapped),
                            bits,
                            purpose: "AEAD".into(),
                            alg: "AES256".into(),
                            zeroized: false,
                        }))
                    }
                    Err(f) => failure(&f),
                }
            }
            "UnwrapKeyWith" => {
                require_arity(member, arguments, 3, span)?;
                let kek = self
                    .secret_key_at(arguments, 0, member, span)?
                    .material
                    .to_vec();
                let wrapped = Self::bytes_at(arguments, 1, member, span)?;
                let Value::Record { record } = &arguments[2] else {
                    return Err(type_mismatch(
                        "Crypto.KeyOptions",
                        "non-record value",
                        member,
                        span,
                    ));
                };
                let bits = match record.get(0) {
                    Some(Value::Integer(b, _)) => usize::try_from(*b).unwrap_or(256),
                    _ => 256,
                };
                let purpose = match record.get(1) {
                    Some(Value::String(s)) => s.to_string(),
                    _ => "AEAD".into(),
                };
                let alg = match record.get(2) {
                    Some(Value::String(s)) => s.to_string(),
                    _ => "AES256".into(),
                };
                match bn_crypto::crypto::rfc3394_key_unwrap(&kek, &wrapped) {
                    Ok(unwrapped) => Ok(self.insert_secret_key(SecretKeyEntry {
                        material: zeroize::Zeroizing::new(unwrapped),
                        bits,
                        purpose,
                        alg,
                        zeroized: false,
                    })),
                    Err(f) => failure(&f),
                }
            }
            "Id" => {
                require_arity(member, arguments, 1, span)?;
                let entry = self.secret_key_at(arguments, 0, member, span)?;
                let id = bn_crypto::crypto::compute_secret_key_id(&entry.material);
                Ok(Value::String(shared_string(id.as_str())))
            }
            "Bits" => {
                require_arity(member, arguments, 1, span)?;
                let entry = self.secret_key_at(arguments, 0, member, span)?;
                let bits = if entry.zeroized { 0 } else { entry.bits };
                Ok(Value::Integer(
                    i128::try_from(bits).unwrap_or(i128::MAX),
                    IntegerType::Int32,
                ))
            }
            "Purpose" => {
                require_arity(member, arguments, 1, span)?;
                let entry = self.secret_key_at(arguments, 0, member, span)?;
                Ok(Value::String(shared_string(entry.purpose.as_str())))
            }
            "ExportSecret" => {
                let entry = self.secret_key_at(arguments, 0, member, span)?;
                let fmt = if arguments.len() > 1 {
                    match &arguments[1] {
                        Value::String(s) => s.as_ref(),
                        _ => "RAW",
                    }
                } else {
                    "RAW"
                };
                if fmt == "HEX" {
                    let hex = bn_crypto::crypto::encode_hex(&entry.material);
                    Ok(insert_crypto_bytes(hex.into_bytes()))
                } else {
                    Ok(insert_crypto_bytes(entry.material.to_vec()))
                }
            }
            "Encrypt" => {
                require_arity(member, arguments, 2, span)?;
                let Some(key_handle) = crypto_id(&arguments[0], KIND_SECRET_KEY) else {
                    return Err(type_mismatch(
                        "Crypto.SecretKey",
                        "non-SecretKey value",
                        member,
                        span,
                    ));
                };
                let Some(plain_handle) = crypto_id(&arguments[1], KIND_BYTES) else {
                    return Err(type_mismatch(
                        "Crypto.Bytes",
                        "non-Bytes value",
                        member,
                        span,
                    ));
                };
                let entry = self.secret_keys.get(&key_handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.SecretKey is invalid",
                        span,
                    )
                })?;
                if entry.zeroized {
                    return failure(&bn_crypto::crypto_error::CryptoFailure::ZeroizedKey);
                }
                let plain_bytes = bn_crypto::crypto_abi::bytes(plain_handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.Bytes is invalid",
                        span,
                    )
                })?;
                match bn_crypto::crypto::bn_encrypt_envelope(&entry.material, &plain_bytes) {
                    Ok(sealed) => Ok(insert_crypto_bytes(sealed)),
                    Err(f) => failure(&f),
                }
            }
            "Decrypt" => {
                require_arity(member, arguments, 2, span)?;
                let Some(key_handle) = crypto_id(&arguments[0], KIND_SECRET_KEY) else {
                    return Err(type_mismatch(
                        "Crypto.SecretKey",
                        "non-SecretKey value",
                        member,
                        span,
                    ));
                };
                let Some(sealed_handle) = crypto_id(&arguments[1], KIND_BYTES) else {
                    return Err(type_mismatch(
                        "Crypto.Bytes",
                        "non-Bytes value",
                        member,
                        span,
                    ));
                };
                let entry = self.secret_keys.get(&key_handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.SecretKey is invalid",
                        span,
                    )
                })?;
                if entry.zeroized {
                    return failure(&bn_crypto::crypto_error::CryptoFailure::ZeroizedKey);
                }
                let sealed_bytes =
                    bn_crypto::crypto_abi::bytes(sealed_handle).ok_or_else(|| {
                        runtime_error(
                            bn_diag::DiagId::USE_AFTER_RELEASE,
                            "BNCrypto.Bytes is invalid",
                            span,
                        )
                    })?;
                match bn_crypto::crypto::bn_decrypt_envelope(&entry.material, &sealed_bytes) {
                    Ok(plain) => Ok(insert_crypto_bytes(plain)),
                    Err(f) => failure(&f),
                }
            }
            "EncryptText" => {
                require_arity(member, arguments, 2, span)?;
                let Some(key_handle) = crypto_id(&arguments[0], KIND_SECRET_KEY) else {
                    return Err(type_mismatch(
                        "Crypto.SecretKey",
                        "non-SecretKey value",
                        member,
                        span,
                    ));
                };
                let Value::String(text) = &arguments[1] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let entry = self.secret_keys.get(&key_handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.SecretKey is invalid",
                        span,
                    )
                })?;
                if entry.zeroized {
                    return failure(&bn_crypto::crypto_error::CryptoFailure::ZeroizedKey);
                }
                match bn_crypto::crypto::bn_encrypt_envelope(&entry.material, text.as_bytes()) {
                    Ok(sealed) => {
                        let token = bn_crypto::crypto::encode_base64url_unpadded(&sealed);
                        Ok(Value::String(shared_string(token.as_str())))
                    }
                    Err(f) => failure(&f),
                }
            }
            "DecryptText" => {
                require_arity(member, arguments, 2, span)?;
                let Some(key_handle) = crypto_id(&arguments[0], KIND_SECRET_KEY) else {
                    return Err(type_mismatch(
                        "Crypto.SecretKey",
                        "non-SecretKey value",
                        member,
                        span,
                    ));
                };
                let Value::String(token) = &arguments[1] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let entry = self.secret_keys.get(&key_handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.SecretKey is invalid",
                        span,
                    )
                })?;
                if entry.zeroized {
                    return failure(&bn_crypto::crypto_error::CryptoFailure::ZeroizedKey);
                }
                let Some(sealed_bytes) = bn_crypto::crypto::decode_base64url(token) else {
                    return failure(&bn_crypto::crypto_error::CryptoFailure::EnvelopeFormat);
                };
                match bn_crypto::crypto::bn_decrypt_envelope(&entry.material, &sealed_bytes) {
                    Ok(plain) => match String::from_utf8(plain) {
                        Ok(recovered) => Ok(Value::String(shared_string(recovered.as_str()))),
                        Err(_) => failure(&bn_crypto::crypto_error::CryptoFailure::EnvelopeFormat),
                    },
                    Err(f) => failure(&f),
                }
            }
            "EncryptFile" => {
                require_arity(member, arguments, 3, span)?;
                let Some(key_handle) = crypto_id(&arguments[0], KIND_SECRET_KEY) else {
                    return Err(type_mismatch(
                        "Crypto.SecretKey",
                        "non-SecretKey value",
                        member,
                        span,
                    ));
                };
                let Value::String(in_path) = &arguments[1] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let Value::String(out_path) = &arguments[2] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let entry = self.secret_keys.get(&key_handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.SecretKey is invalid",
                        span,
                    )
                })?;
                if entry.zeroized {
                    return failure(&bn_crypto::crypto_error::CryptoFailure::ZeroizedKey);
                }
                match bn_crypto::crypto::bn_encrypt_file(
                    fs,
                    &entry.material,
                    std::path::Path::new(in_path.as_ref()),
                    std::path::Path::new(out_path.as_ref()),
                ) {
                    Ok(()) => Ok(Value::Null),
                    Err(f) => failure(&f),
                }
            }
            "DecryptFile" => {
                require_arity(member, arguments, 3, span)?;
                let Some(key_handle) = crypto_id(&arguments[0], KIND_SECRET_KEY) else {
                    return Err(type_mismatch(
                        "Crypto.SecretKey",
                        "non-SecretKey value",
                        member,
                        span,
                    ));
                };
                let Value::String(in_path) = &arguments[1] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let Value::String(out_path) = &arguments[2] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let entry = self.secret_keys.get(&key_handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.SecretKey is invalid",
                        span,
                    )
                })?;
                if entry.zeroized {
                    return failure(&bn_crypto::crypto_error::CryptoFailure::ZeroizedKey);
                }
                match bn_crypto::crypto::bn_decrypt_file(
                    fs,
                    &entry.material,
                    std::path::Path::new(in_path.as_ref()),
                    std::path::Path::new(out_path.as_ref()),
                ) {
                    Ok(()) => Ok(Value::Null),
                    Err(f) => failure(&f),
                }
            }
            _ => Err(name_not_found(method, "BNCrypto SecretKey method", span)),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn hash_op(
        &mut self,
        core: &mut dyn CoreContext,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "Hash" => {
                require_arity(member, arguments, 1, span)?;
                let data = Self::bytes_at(arguments, 0, member, span)?;
                match bn_crypto::crypto::bn_hash(&data, bn_crypto::crypto::HASH_SHA256) {
                    Ok(digest) => Ok(insert_crypto_bytes(digest)),
                    Err(err) => failure(&err),
                }
            }
            "HashText" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(text) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let hex = bn_crypto::crypto::sha256_hex(text.as_bytes());
                Ok(Value::String(shared_string(hex.as_str())))
            }
            "HashFile" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(path) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                match bn_crypto::crypto::bn_hash_file(
                    core.host().filesystem(),
                    std::path::Path::new(path.as_ref()),
                    bn_crypto::crypto::HASH_SHA256,
                ) {
                    Ok(digest) => Ok(insert_crypto_bytes(digest)),
                    Err(err) => failure(&err),
                }
            }
            "HashWith" => {
                require_arity(member, arguments, 2, span)?;
                let data = Self::bytes_at(arguments, 0, member, span)?;
                let record = options_record(arguments, 1, "BNCrypto.HashOptions", member, span)?;
                let alg = options_alg(record, member, span)?;
                if let Err(err) = options_policy(record, HASH_OPTS_POLICY_FIELD).admits_hash(alg) {
                    return failure(&err);
                }
                match bn_crypto::crypto::bn_hash(&data, alg) {
                    Ok(digest) => Ok(insert_crypto_bytes(digest)),
                    Err(err) => failure(&err),
                }
            }
            "New" | "NewWith" if member.contains("Hasher") => {
                require_arity(member, arguments, 1, span)?;
                let alg = if method == "NewWith" {
                    // `Hasher.NewWith(opts)`: algorithm and policy from `HashOptions`.
                    let record =
                        options_record(arguments, 0, "BNCrypto.HashOptions", member, span)?;
                    let alg = options_alg(record, member, span)?;
                    if let Err(err) =
                        options_policy(record, HASH_OPTS_POLICY_FIELD).admits_hash(alg)
                    {
                        return failure(&err);
                    }
                    alg
                } else {
                    let Value::Integer(alg_val, _) = &arguments[0] else {
                        return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
                    };
                    i32::try_from(*alg_val).map_err(|_| {
                        type_mismatch(
                            "an INTEGER algorithm code",
                            "out-of-range value",
                            member,
                            span,
                        )
                    })?
                };
                match bn_crypto::crypto::Hasher::new(alg) {
                    Ok(hasher) => {
                        let hasher_id = bn_crypto::crypto::insert_hasher(hasher);
                        let object = core.allocate_object("BNCrypto.Hasher", span)?;
                        let Value::Object { handle, .. } = object else {
                            unreachable!("allocate_object returns object");
                        };
                        self.hashers.insert(handle, hasher_id);
                        Ok(object)
                    }
                    Err(err) => failure(&err),
                }
            }
            "Update" => {
                require_arity(member, arguments, 2, span)?;
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(type_mismatch(
                        "BNCrypto.Hasher or BNCrypto.MacStream",
                        "non-object receiver",
                        member,
                        span,
                    ));
                };
                if let Some(&stream_id) = self.mac_streams.get(handle) {
                    let data = Self::bytes_at(arguments, 1, member, span)?;
                    return match bn_crypto::crypto::update_mac_stream(stream_id, &data) {
                        Ok(()) => Ok(Value::Null),
                        Err(err) => failure(&err),
                    };
                }
                let Some(&hasher_id) = self.hashers.get(handle) else {
                    return Err(runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "streaming receiver is invalid",
                        span,
                    ));
                };
                let data = Self::bytes_at(arguments, 1, member, span)?;
                match bn_crypto::crypto::update_hasher(hasher_id, &data) {
                    Ok(()) => Ok(Value::Null),
                    Err(err) => failure(&err),
                }
            }
            "Finish" => {
                require_arity(member, arguments, 1, span)?;
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(type_mismatch(
                        "BNCrypto.Hasher or BNCrypto.MacStream",
                        "non-object receiver",
                        member,
                        span,
                    ));
                };
                if let Some(stream_id) = self.mac_streams.remove(handle) {
                    return match bn_crypto::crypto::finish_mac_stream(stream_id) {
                        Ok(tag) => Ok(insert_crypto_bytes(tag)),
                        Err(err) => failure(&err),
                    };
                }
                let Some(hasher_id) = self.hashers.remove(handle) else {
                    return Err(runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "streaming receiver is invalid",
                        span,
                    ));
                };
                match bn_crypto::crypto::finish_hasher(hasher_id) {
                    Ok(digest) => Ok(insert_crypto_bytes(digest)),
                    Err(err) => failure(&err),
                }
            }
            "Verify" => {
                require_arity(member, arguments, 2, span)?;
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(type_mismatch(
                        "BNCrypto.MacStream",
                        "non-object receiver",
                        member,
                        span,
                    ));
                };
                let Some(stream_id) = self.mac_streams.remove(handle) else {
                    return Err(runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.MacStream is invalid",
                        span,
                    ));
                };
                let tag = Self::bytes_at(arguments, 1, member, span)?;
                let matches = bn_crypto::crypto::verify_mac_stream(stream_id, &tag);
                Ok(Value::Boolean(matches))
            }
            _ => Err(name_not_found(method, "BNCrypto hash method", span)),
        }
    }

    /// The material of the `SecretKey` or `Key` operand at `index`. A released
    /// key or another operand is a diagnostic; a zeroized key is the
    /// `INVALID_ARGUMENT` failure of `bncrypto.md`, which each caller turns
    /// into its result (an `Error`, or FALSE for `VerifyMac`).
    fn key_bytes_at(
        &self,
        arguments: &[Value],
        index: usize,
        member: &str,
        span: Span,
    ) -> Result<Result<zeroize::Zeroizing<Vec<u8>>, CryptoFailure>, Diagnostic> {
        match arguments.get(index) {
            Some(v) if crypto_id(v, KIND_SECRET_KEY).is_some() => {
                let handle = crypto_id(v, KIND_SECRET_KEY).unwrap_or_default();
                let entry = self.secret_keys.get(&handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.SecretKey is invalid",
                        span,
                    )
                })?;
                if entry.zeroized {
                    return Ok(Err(CryptoFailure::ZeroizedKey));
                }
                Ok(Ok(entry.material.clone()))
            }
            Some(v) if crypto_id(v, KIND_KEY).is_some() => {
                let handle = crypto_id(v, KIND_KEY).unwrap_or_default();
                let entry = self.keys.get(&handle).ok_or_else(|| {
                    runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        "BNCrypto.Key is invalid",
                        span,
                    )
                })?;
                if entry.zeroized {
                    return Ok(Err(CryptoFailure::ZeroizedKey));
                }
                Ok(Ok(entry.material.clone()))
            }
            _ => Err(type_mismatch(
                "BNCrypto.SecretKey",
                "non-SecretKey value",
                member,
                span,
            )),
        }
    }

    fn mac_op(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "Mac" => {
                require_arity(member, arguments, 2, span)?;
                let key = match self.key_bytes_at(arguments, 0, member, span)? {
                    Ok(key) => key,
                    Err(err) => return failure(&err),
                };
                let data = Self::bytes_at(arguments, 1, member, span)?;
                match bn_crypto::crypto::bn_mac(&key, &data, bn_crypto::crypto::MAC_HMAC_SHA256) {
                    Ok(tag) => Ok(insert_crypto_bytes(tag)),
                    Err(err) => failure(&err),
                }
            }
            "VerifyMac" => {
                require_arity(member, arguments, 3, span)?;
                let Ok(key) = self.key_bytes_at(arguments, 0, member, span)? else {
                    // A zeroized key authenticates nothing (fail-closed).
                    return Ok(Value::Boolean(false));
                };
                let data = Self::bytes_at(arguments, 1, member, span)?;
                let tag = Self::bytes_at(arguments, 2, member, span)?;
                let matches = bn_crypto::crypto::bn_mac_verify(
                    &key,
                    &data,
                    &tag,
                    bn_crypto::crypto::MAC_HMAC_SHA256,
                );
                Ok(Value::Boolean(matches))
            }
            "MacWith" => {
                require_arity(member, arguments, 3, span)?;
                let key = match self.key_bytes_at(arguments, 0, member, span)? {
                    Ok(key) => key,
                    Err(err) => return failure(&err),
                };
                let data = Self::bytes_at(arguments, 1, member, span)?;
                let (alg, policy) = mac_alg_and_policy(arguments.get(2), member, span)?;
                if let Err(err) = policy.admits_mac(alg) {
                    return failure(&err);
                }
                match bn_crypto::crypto::bn_mac(&key, &data, alg) {
                    Ok(tag) => Ok(insert_crypto_bytes(tag)),
                    Err(err) => failure(&err),
                }
            }
            _ => Err(name_not_found(method, "BNCrypto MAC method", span)),
        }
    }
}
