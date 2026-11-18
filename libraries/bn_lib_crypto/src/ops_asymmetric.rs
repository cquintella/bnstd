impl CryptoProvider {
    fn password_op(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "HashPassword" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(pw) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                match bn_crypto::crypto::bn_hash_password(pw.as_ref()) {
                    Ok(phc) => Ok(Value::String(shared_string(phc.as_str()))),
                    Err(err) => failure(&err),
                }
            }
            "VerifyPassword" => {
                require_arity(member, arguments, 2, span)?;
                let Value::String(pw) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let Value::String(phc) = &arguments[1] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let ok = bn_crypto::crypto::bn_verify_password(pw.as_ref(), phc.as_ref());
                Ok(Value::Boolean(ok))
            }
            "Hkdf" => {
                require_arity(member, arguments, 4, span)?;
                let ikm = match self.key_bytes_at(arguments, 0, member, span)? {
                    Ok(key) => key,
                    Err(err) => return failure(&err),
                };
                let salt = Self::bytes_at(arguments, 1, member, span)?;
                let info = Self::bytes_at(arguments, 2, member, span)?;
                let Value::Integer(len_val, _) = &arguments[3] else {
                    return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
                };
                let Ok(len) = usize::try_from(*len_val) else {
                    return failure(&CryptoFailure::HkdfLength {
                        operation: bn_crypto::catalog::text("op.hkdf"),
                    });
                };
                match bn_crypto::crypto::bn_hkdf_sha256(&ikm, &salt, &info, len) {
                    Ok(derived) => Ok(self.insert_secret_key(SecretKeyEntry {
                        material: zeroize::Zeroizing::new(derived),
                        bits: len * 8,
                        purpose: "DERIVED".into(),
                        alg: "HKDF".into(),
                        zeroized: false,
                    })),
                    Err(err) => failure(&err),
                }
            }
            _ => Err(name_not_found(method, "BNCrypto password/KDF method", span)),
        }
    }

    fn mac_stream_new(
        &mut self,
        core: &mut dyn CoreContext,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        let key = match self.key_bytes_at(arguments, 0, member, span)? {
            Ok(key) => key,
            Err(err) => return failure(&err),
        };
        let (alg, policy) = mac_alg_and_policy(arguments.get(1), member, span)?;
        if let Err(err) = policy.admits_mac(alg) {
            return failure(&err);
        }
        match bn_crypto::crypto::MacStream::new(&key, alg) {
            Ok(stream) => {
                let stream_id = bn_crypto::crypto::insert_mac_stream(stream);
                let object = core.allocate_object("BNCrypto.MacStream", span)?;
                let Value::Object { handle, .. } = object else {
                    unreachable!("allocate_object returns object");
                };
                self.mac_streams.insert(handle, stream_id);
                Ok(object)
            }
            Err(err) => failure(&err),
        }
    }

    fn encoding_op(
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "ToText" => {
                require_arity(member, arguments, 1, span)?;
                let bytes = Self::bytes_at(arguments, 0, member, span)?;
                match bn_crypto::crypto::bn_bytes_to_text(&bytes) {
                    Ok(s) => Ok(Value::String(shared_string(s.as_str()))),
                    Err(err) => failure(&err),
                }
            }
            "ToBase64" => {
                require_arity(member, arguments, 1, span)?;
                let bytes = Self::bytes_at(arguments, 0, member, span)?;
                let s = bn_crypto::crypto::bn_base64_encode(&bytes);
                Ok(Value::String(shared_string(s.as_str())))
            }
            "FromBase64" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(text) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                match bn_crypto::crypto::bn_base64_decode(text.as_ref()) {
                    Ok(bytes) => Ok(insert_crypto_bytes(bytes)),
                    Err(err) => failure(&err),
                }
            }
            "ToBase64Url" => {
                require_arity(member, arguments, 1, span)?;
                let bytes = Self::bytes_at(arguments, 0, member, span)?;
                let s = bn_crypto::crypto::bn_base64url_encode(&bytes);
                Ok(Value::String(shared_string(s.as_str())))
            }
            "FromBase64Url" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(text) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                match bn_crypto::crypto::bn_base64url_decode(text.as_ref()) {
                    Ok(bytes) => Ok(insert_crypto_bytes(bytes)),
                    Err(err) => failure(&err),
                }
            }
            "Concat" => {
                require_arity(member, arguments, 2, span)?;
                let a = Self::bytes_at(arguments, 0, member, span)?;
                let b = Self::bytes_at(arguments, 1, member, span)?;
                let combined = bn_crypto::crypto::bn_bytes_concat(&a, &b);
                Ok(insert_crypto_bytes(combined))
            }
            "ToPem" => {
                require_arity(member, arguments, 2, span)?;
                let Value::String(label) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let der = Self::bytes_at(arguments, 1, member, span)?;
                let s = bn_crypto::crypto::bn_pem_encode(label.as_ref(), &der);
                Ok(Value::String(shared_string(s.as_str())))
            }
            "FromPem" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(pem) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                match bn_crypto::crypto::bn_pem_decode(pem.as_ref()) {
                    Ok(bytes) => Ok(insert_crypto_bytes(bytes)),
                    Err(err) => failure(&err),
                }
            }
            _ => Err(name_not_found(method, "BNCrypto function", span)),
        }
    }

    fn checksum_op(
        fs: &bn_rt::FsPolicy,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "Crc32" => {
                require_arity(member, arguments, 1, span)?;
                let bytes = Self::bytes_at(arguments, 0, member, span)?;
                let val = bn_crypto::crypto::bn_crc32(&bytes);
                Ok(Value::Integer(i128::from(val), IntegerType::Int64))
            }
            "Crc32c" => {
                require_arity(member, arguments, 1, span)?;
                let bytes = Self::bytes_at(arguments, 0, member, span)?;
                let val = bn_crypto::crypto::bn_crc32c(&bytes);
                Ok(Value::Integer(i128::from(val), IntegerType::Int64))
            }
            "Adler32" => {
                require_arity(member, arguments, 1, span)?;
                let bytes = Self::bytes_at(arguments, 0, member, span)?;
                let val = bn_crypto::crypto::bn_adler32(&bytes);
                Ok(Value::Integer(i128::from(val), IntegerType::Int64))
            }
            "XxHash64" => {
                require_arity(member, arguments, 1, span)?;
                let bytes = Self::bytes_at(arguments, 0, member, span)?;
                let val = bn_crypto::crypto::bn_xxhash64(&bytes);
                Ok(Value::Integer(
                    i128::from(val.cast_signed()),
                    IntegerType::Int64,
                ))
            }
            "VerifyFileChecksum" => {
                require_arity(member, arguments, 2, span)?;
                let Value::String(path) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let Value::String(expected) = &arguments[1] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let ok = bn_crypto::crypto::bn_verify_file_checksum(
                    fs,
                    path.as_ref(),
                    expected.as_ref(),
                );
                Ok(Value::Boolean(ok))
            }
            _ => Err(name_not_found(method, "BNCrypto function", span)),
        }
    }

    fn op_new_keypair_internal(&mut self, alg: i32) -> Result<Value, Diagnostic> {
        match bn_crypto::crypto::bn_keypair_generate_internal(alg) {
            Ok((pub_h, priv_h)) => {
                let pub_entry =
                    bn_crypto::crypto::with_public_keys(|keys| keys.get(&pub_h).cloned());
                let priv_entry = bn_crypto::crypto::with_private_keys(|keys| {
                    keys.get(&priv_h).map(|e| PrivateKeyEntry {
                        seed: e.seed.clone(),
                        spki: e.spki.clone(),
                        raw_public: e.raw_public.clone(),
                        algorithm: e.algorithm,
                        key_id: e.key_id.clone(),
                        zeroized: e.zeroized,
                    })
                });
                if let (Some(pub_e), Some(priv_e)) = (pub_entry, priv_entry) {
                    let pub_val = self.insert_public_key(pub_e);
                    let priv_val = self.insert_private_key(priv_e);
                    bn_crypto::crypto_abi::bn_rt_crypto_public_key_release(pub_h);
                    bn_crypto::crypto_abi::bn_rt_crypto_private_key_release(priv_h);
                    Ok(Value::Record {
                        record: RecordValue::new("KeyPair", vec![pub_val, priv_val]),
                    })
                } else {
                    failure(&CryptoFailure::Random("NewKeyPair"))
                }
            }
            Err(f) => failure(&f),
        }
    }

    fn op_new_keypair(
        &mut self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 0, span)?;
        self.op_new_keypair_internal(30)
    }

    fn op_new_keypair_for(
        &mut self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        let alg = match arguments.first() {
            Some(Value::Integer(val, _)) => i32::try_from(*val).unwrap_or(0),
            _ => return Err(type_mismatch("INTEGER", "non-integer value", member, span)),
        };
        self.op_new_keypair_internal(alg)
    }

    fn op_public_key(
        &mut self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        let Some(handle) = arguments.first().and_then(|v| crypto_id(v, KIND_PRIVATE_KEY)) else {
            return Err(type_mismatch(
                "BNCrypto.PrivateKey",
                "non-PrivateKey value",
                member,
                span,
            ));
        };
        let entry = self.private_keys.get(&handle).ok_or_else(|| {
            runtime_error(
                bn_diag::DiagId::USE_AFTER_RELEASE,
                "BNCrypto.PrivateKey was already released",
                span,
            )
        })?;
        // Zeroize wipes the seed only; the public key holds no secret and stays
        // derivable (bncrypto.md, `Crypto.PrivateKey`).
        let pub_entry = entry.to_public_entry();
        Ok(self.insert_public_key(pub_entry))
    }

    fn op_key_id(
        &self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        let Some(handle) = arguments.first().and_then(crypto_any_key_id) else {
            return Err(type_mismatch("BNCrypto.Key", "non-Key value", member, span));
        };
        if let Some(entry) = self.public_keys.get(&handle) {
            return Ok(Value::String(shared_string(entry.key_id.as_str())));
        }
        if let Some(entry) = self.private_keys.get(&handle) {
            return Ok(Value::String(shared_string(entry.key_id.as_str())));
        }
        Err(runtime_error(
            bn_diag::DiagId::USE_AFTER_RELEASE,
            "Key was already released",
            span,
        ))
    }

    fn op_key_algorithm(
        &self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        let Some(handle) = arguments.first().and_then(crypto_any_key_id) else {
            return Err(type_mismatch("BNCrypto.Key", "non-Key value", member, span));
        };
        if let Some(entry) = self.public_keys.get(&handle) {
            return Ok(Value::Integer(
                i128::from(entry.algorithm),
                IntegerType::Int32,
            ));
        }
        if let Some(entry) = self.private_keys.get(&handle) {
            return Ok(Value::Integer(
                i128::from(entry.algorithm),
                IntegerType::Int32,
            ));
        }
        Err(runtime_error(
            bn_diag::DiagId::USE_AFTER_RELEASE,
            "Key was already released",
            span,
        ))
    }

    fn op_key_zeroize(
        &mut self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        let Some(handle) = arguments.first().and_then(|v| crypto_id(v, KIND_PRIVATE_KEY)) else {
            return Err(type_mismatch("BNCrypto.Key", "non-Key value", member, span));
        };
        if let Some(entry) = self.private_keys.get_mut(&handle) {
            entry.seed.as_mut_slice().zeroize();
            entry.zeroized = true;
            return Ok(Value::Null);
        }
        Err(runtime_error(
            bn_diag::DiagId::USE_AFTER_RELEASE,
            "Key was already released",
            span,
        ))
    }

    /// A private key's seed (wiped when dropped) and its algorithm.
    fn private_material(
        &self,
        arguments: &[Value],
        index: usize,
        member: &str,
        span: Span,
    ) -> Result<Result<PrivateMaterial, CryptoFailure>, Diagnostic> {
        let Some(handle) = arguments.get(index).and_then(|v| crypto_id(v, KIND_PRIVATE_KEY)) else {
            return Err(type_mismatch(
                "BNCrypto.PrivateKey",
                "non-PrivateKey value",
                member,
                span,
            ));
        };
        let Some(entry) = self.private_keys.get(&handle) else {
            return Err(runtime_error(
                bn_diag::DiagId::USE_AFTER_RELEASE,
                bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                span,
            ));
        };
        if entry.zeroized {
            return Ok(Err(CryptoFailure::ZeroizedKey));
        }
        Ok(Ok((
            zeroize::Zeroizing::new(entry.seed.to_vec()),
            entry.algorithm,
        )))
    }

    fn op_new_keypair_with(
        &mut self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        // `alg` and `policy`; the default `alg` (`Alg.ED25519`) is the record's.
        let record = options_record(arguments, 0, "BNCrypto.KeyPairOptions", member, span)?;
        let alg = options_alg(record, member, span)?;
        if let Err(err) = options_policy(record, KEY_PAIR_OPTS_POLICY_FIELD).admits_key_pair(alg) {
            return failure(&err);
        }
        self.op_new_keypair_internal(alg)
    }

    fn op_sign(
        &mut self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 2, span)?;
        let (seed, algorithm) = match self.private_material(arguments, 0, member, span)? {
            Ok(material) => material,
            Err(err) => return failure(&err),
        };
        let message = Self::bytes_at(arguments, 1, member, span)?;
        match bn_crypto::crypto::bn_sign(&seed, algorithm, &message) {
            Ok(signature) => Ok(insert_crypto_bytes(signature)),
            Err(err) => failure(&err),
        }
    }

    fn op_verify(
        &self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 3, span)?;
        let Some(handle) = arguments.first().and_then(|v| crypto_id(v, KIND_PUBLIC_KEY)) else {
            return Err(type_mismatch(
                "BNCrypto.PublicKey",
                "non-PublicKey value",
                member,
                span,
            ));
        };
        let Some(entry) = self.public_keys.get(&handle) else {
            return Err(runtime_error(
                bn_diag::DiagId::USE_AFTER_RELEASE,
                bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                span,
            ));
        };
        let message = Self::bytes_at(arguments, 1, member, span)?;
        let signature = Self::bytes_at(arguments, 2, member, span)?;
        Ok(Value::Boolean(bn_crypto::crypto::bn_verify(
            &entry.raw,
            entry.algorithm,
            &message,
            &signature,
        )))
    }

    fn op_sign_file(
        &mut self,
        fs: &bn_rt::FsPolicy,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 2, span)?;
        let (seed, algorithm) = match self.private_material(arguments, 0, member, span)? {
            Ok(material) => material,
            Err(err) => return failure(&err),
        };
        let Value::String(path) = &arguments[1] else {
            return Err(type_mismatch("STRING", "non-STRING value", member, span));
        };
        match bn_crypto::crypto::bn_sign_file(fs, &seed, algorithm, path.as_ref()) {
            Ok(signature) => Ok(insert_crypto_bytes(signature)),
            Err(err) => failure(&err),
        }
    }

    fn op_verify_file(
        &self,
        fs: &bn_rt::FsPolicy,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 3, span)?;
        let Some(handle) = arguments.first().and_then(|v| crypto_id(v, KIND_PUBLIC_KEY)) else {
            return Err(type_mismatch(
                "BNCrypto.PublicKey",
                "non-PublicKey value",
                member,
                span,
            ));
        };
        let Some(entry) = self.public_keys.get(&handle) else {
            return Err(runtime_error(
                bn_diag::DiagId::USE_AFTER_RELEASE,
                bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                span,
            ));
        };
        let Value::String(path) = &arguments[1] else {
            return Err(type_mismatch("STRING", "non-STRING value", member, span));
        };
        let signature = Self::bytes_at(arguments, 2, member, span)?;
        Ok(Value::Boolean(bn_crypto::crypto::bn_verify_file(
            fs,
            &entry.raw,
            entry.algorithm,
            path.as_ref(),
            &signature,
        )))
    }

    fn op_export_pem(
        &self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        if arguments.len() == 1 {
            let Some(handle) = arguments.first().and_then(|v| crypto_id(v, KIND_PUBLIC_KEY)) else {
                return Err(type_mismatch(
                    "BNCrypto.PublicKey",
                    "non-PublicKey value",
                    member,
                    span,
                ));
            };
            let Some(entry) = self.public_keys.get(&handle) else {
                return Err(runtime_error(
                    bn_diag::DiagId::USE_AFTER_RELEASE,
                    bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                    span,
                ));
            };
            return Ok(Value::String(shared_string(
                bn_crypto::crypto::bn_export_public_pem(&entry.spki).as_str(),
            )));
        }
        require_arity(member, arguments, 3, span)?;
        let (seed, algorithm) = match self.private_material(arguments, 0, member, span)? {
            Ok(material) => material,
            Err(err) => return failure(&err),
        };
        let Value::Integer(format, _) = &arguments[1] else {
            return Err(type_mismatch("INT32", "non-INT32 value", member, span));
        };
        let Ok(format) = i32::try_from(*format) else {
            return failure(&bn_crypto::crypto_error::CryptoFailure::Format {
                operation: bn_crypto::crypto_sign::EXPORT,
            });
        };
        let Value::String(password) = &arguments[2] else {
            return Err(type_mismatch("STRING", "non-STRING value", member, span));
        };
        match bn_crypto::crypto::bn_export_private_pem(&seed, algorithm, format, password.as_ref())
        {
            Ok(pem) => Ok(Value::String(shared_string(pem.as_str()))),
            Err(err) => failure(&err),
        }
    }

    fn op_fingerprint(
        &self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 2, span)?;
        let Some(handle) = arguments.first().and_then(|v| crypto_id(v, KIND_PUBLIC_KEY)) else {
            return Err(type_mismatch(
                bn_crypto::catalog::text("type.public_key.expected"),
                bn_crypto::catalog::text("type.public_key.found"),
                member,
                span,
            ));
        };
        let Some(entry) = self.public_keys.get(&handle) else {
            return Err(runtime_error(
                bn_diag::DiagId::USE_AFTER_RELEASE,
                bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                span,
            ));
        };
        let Value::Integer(alg, _) = &arguments[1] else {
            return Err(type_mismatch(
                bn_crypto::catalog::text("type.integer.expected"),
                bn_crypto::catalog::text("type.integer.found"),
                member,
                span,
            ));
        };
        // The type checker bounds the argument to INT32; an id that still does not
        // fit names no algorithm and takes the same failure as an unknown id.
        let alg = i32::try_from(*alg).unwrap_or(i32::MIN);
        match bn_crypto::crypto_asymmetric::bn_spki_fingerprint(&entry.spki, alg) {
            Ok(text) => Ok(Value::String(shared_string(text.as_str()))),
            Err(err) => failure(&err),
        }
    }

    fn op_export_pem_plain(
        &self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 2, span)?;
        let (seed, algorithm) = match self.private_material(arguments, 0, member, span)? {
            Ok(material) => material,
            Err(err) => return failure(&err),
        };
        let Value::Integer(format, _) = &arguments[1] else {
            return Err(type_mismatch("INT32", "non-INT32 value", member, span));
        };
        let Ok(format) = i32::try_from(*format) else {
            return failure(&bn_crypto::crypto_error::CryptoFailure::Format {
                operation: bn_crypto::crypto_sign::EXPORT_PLAIN,
            });
        };
        match bn_crypto::crypto::bn_export_private_pem_unencrypted(&seed, algorithm, format) {
            Ok(pem) => Ok(Value::String(shared_string(pem.as_str()))),
            Err(err) => failure(&err),
        }
    }

    fn op_load_private(
        &mut self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 2, span)?;
        let Value::String(pem) = &arguments[0] else {
            return Err(type_mismatch("STRING", "non-STRING value", member, span));
        };
        let password = match &arguments[1] {
            Value::Null => None,
            Value::String(text) => Some(text.as_ref()),
            _ => {
                return Err(type_mismatch(
                    "STRING OR NULL",
                    "non-STRING value",
                    member,
                    span,
                ));
            }
        };
        match bn_crypto::crypto::bn_load_private_pem(pem.as_ref(), password) {
            Ok(entry) => Ok(self.insert_private_key(entry)),
            Err(err) => failure(&err),
        }
    }

    fn op_load_public(
        &mut self,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        let Value::String(pem) = &arguments[0] else {
            return Err(type_mismatch("STRING", "non-STRING value", member, span));
        };
        match bn_crypto::crypto::bn_load_public_pem(pem.as_ref()) {
            Ok(entry) => Ok(self.insert_public_key(entry)),
            Err(err) => failure(&err),
        }
    }

    fn asymmetric_op(
        &mut self,
        fs: &bn_rt::FsPolicy,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "NewKeyPair" => self.op_new_keypair(member, arguments, span),
            "NewKeyPairFor" => self.op_new_keypair_for(member, arguments, span),
            "NewKeyPairWith" => self.op_new_keypair_with(member, arguments, span),
            "PublicKey" => self.op_public_key(member, arguments, span),
            "Sign" => self.op_sign(member, arguments, span),
            "SignFile" => self.op_sign_file(fs, member, arguments, span),
            "Verify" => self.op_verify(member, arguments, span),
            "VerifyFile" => self.op_verify_file(fs, member, arguments, span),
            "ExportPem" => self.op_export_pem(member, arguments, span),
            "ExportPemUnencrypted" => self.op_export_pem_plain(member, arguments, span),
            "Fingerprint" => self.op_fingerprint(member, arguments, span),
            "LoadPrivateKey" => self.op_load_private(member, arguments, span),
            "LoadPublicKey" => self.op_load_public(member, arguments, span),
            "Id" => self.op_key_id(member, arguments, span),
            "Algorithm" => self.op_key_algorithm(member, arguments, span),
            "Zeroize" => self.op_key_zeroize(member, arguments, span),
            _ => Err(name_not_found(method, "BNCrypto function", span)),
        }
    }

    fn release_crypto_key(&mut self, handle: u64, span: Span) -> Result<(), Diagnostic> {
        if let Some(holders) = self.key_holders.get_mut(&handle) {
            *holders -= 1;
            if *holders == 0 {
                self.key_holders.remove(&handle);
                if let Some(mut entry) = self.keys.remove(&handle) {
                    entry.material.zeroize();
                }
            }
            Ok(())
        } else if let Some(holders) = self.public_key_holders.get_mut(&handle) {
            *holders -= 1;
            if *holders == 0 {
                self.public_key_holders.remove(&handle);
                self.public_keys.remove(&handle);
            }
            Ok(())
        } else if let Some(holders) = self.private_key_holders.get_mut(&handle) {
            *holders -= 1;
            if *holders == 0 {
                self.private_key_holders.remove(&handle);
                if let Some(mut entry) = self.private_keys.remove(&handle) {
                    entry.seed.as_mut_slice().zeroize();
                }
            }
            Ok(())
        } else {
            Err(runtime_error(
                bn_diag::DiagId::USE_AFTER_RELEASE,
                bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                span,
            ))
        }
    }
}
