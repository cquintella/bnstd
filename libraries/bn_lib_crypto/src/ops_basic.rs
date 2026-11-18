impl CryptoProvider {
    fn insert_secret(&mut self, bytes: Vec<u8>) -> Value {
        self.next += 1;
        let handle = self.next;
        self.secrets.insert(handle, zeroize::Zeroizing::new(bytes));
        self.secret_holders.insert(handle, 1);
        crypto_handle(KIND_SECRET, handle)
    }

    fn insert_secret_key(&mut self, entry: SecretKeyEntry) -> Value {
        self.next += 1;
        let handle = self.next;
        self.secret_keys.insert(handle, entry);
        self.secret_key_holders.insert(handle, 1);
        crypto_handle(KIND_SECRET_KEY, handle)
    }

    fn insert_public_key(&mut self, entry: PublicKeyEntry) -> Value {
        self.next += 1;
        let handle = self.next;
        self.public_keys.insert(handle, entry);
        self.public_key_holders.insert(handle, 1);
        crypto_handle(KIND_PUBLIC_KEY, handle)
    }

    fn insert_private_key(&mut self, entry: PrivateKeyEntry) -> Value {
        self.next += 1;
        let handle = self.next;
        self.private_keys.insert(handle, entry);
        self.private_key_holders.insert(handle, 1);
        crypto_handle(KIND_PRIVATE_KEY, handle)
    }

    fn insert_key(&mut self, algorithm: i32, material: zeroize::Zeroizing<Vec<u8>>) -> Value {
        self.next += 1;
        let handle = self.next;
        self.keys.insert(handle, KeyEntry::new(algorithm, material));
        self.key_holders.insert(handle, 1);
        crypto_handle(KIND_KEY, handle)
    }

    /// Reads the `Key` operand at `index`. A released key or a non-`Key`
    /// operand is a diagnostic; a key erased with `Zeroize()` is the
    /// `INVALID_ARGUMENT` failure of `bncrypto.md`, returned as an `Error`.
    fn key_at(
        &self,
        arguments: &[Value],
        index: usize,
        member: &str,
        span: Span,
    ) -> Result<Result<zeroize::Zeroizing<Vec<u8>>, CryptoFailure>, Diagnostic> {
        match arguments.get(index).and_then(|v| crypto_id(v, KIND_KEY)) {
            Some(handle) => {
                let Some(entry) = self.keys.get(&handle) else {
                    return Err(runtime_error(
                        bn_diag::DiagId::USE_AFTER_RELEASE,
                        bn_crypto::catalog::text("msg.bncrypto_key_was_already_released"),
                        span,
                    ));
                };
                if entry.zeroized {
                    return Ok(Err(CryptoFailure::ZeroizedKey));
                }
                Ok(Ok(entry.material.clone()))
            }
            _ => Err(type_mismatch(
                "BNCrypto.Key",
                "non-BNCrypto.Key value",
                member,
                span,
            )),
        }
    }

    /// Reads the `Bytes` operand at `index`, or reports the type mismatch.
    fn bytes_at(
        arguments: &[Value],
        index: usize,
        member: &str,
        span: Span,
    ) -> Result<Vec<u8>, Diagnostic> {
        let Some(handle) = arguments.get(index).and_then(|v| crypto_id(v, KIND_BYTES)) else {
            return Err(type_mismatch(
                "BNCrypto.Bytes",
                "non-BNCrypto.Bytes value",
                member,
                span,
            ));
        };
        buffer_vec(handle, span)
    }

    /// ML-KEM-768 and ML-DSA-65 (FIPS 203 / FIPS 204). Key generation is
    /// deterministic from a seed; encapsulation deliberately is not, because
    /// reusing its randomness is a catastrophic failure.
    ///
    /// Members that produce two values concatenate them, since BN has no tuple:
    /// `public || private` for key generation and `ciphertext || sharedSecret`
    /// for encapsulation. Both parts have sizes fixed by the standard, so
    /// `Slice` splits them unambiguously.
    fn post_quantum(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "MlKemKeypair" | "MlDsaKeypair" => {
                require_arity(member, arguments, 1, span)?;
                let seed = match self.key_at(arguments, 0, member, span)? {
                    Ok(material) => material,
                    Err(failed) => return failure(&failed),
                };
                let pair = if method.starts_with("MlKem") {
                    bn_crypto::crypto::ml_kem_keypair(&seed)
                } else {
                    bn_crypto::crypto::ml_dsa_keypair(&seed)
                };
                match pair {
                    Some((mut public_key, private_key)) => {
                        public_key.extend_from_slice(&private_key);
                        Ok(insert_crypto_bytes(public_key))
                    }
                    None => failure(&CryptoFailure::Seed(if method.starts_with("MlKem") {
                        "BNCrypto.MlKemKeypair"
                    } else {
                        "BNCrypto.MlDsaKeypair"
                    })),
                }
            }
            "MlKemEncapsulate" => {
                require_arity(member, arguments, 1, span)?;
                let public_key = Self::bytes_at(arguments, 0, member, span)?;
                match bn_crypto::crypto::ml_kem_encapsulate(&public_key) {
                    Some((mut ciphertext, secret)) => {
                        ciphertext.extend_from_slice(&secret);
                        Ok(insert_crypto_bytes(ciphertext))
                    }
                    None => failure(&CryptoFailure::EncapsulationKey),
                }
            }
            _ => self.post_quantum_use(method, member, arguments, span),
        }
    }

    /// The post-quantum members that consume an existing key: decapsulation,
    /// signing and verification.
    fn post_quantum_use(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        if method == "MlDsaVerify" {
            require_arity(member, arguments, 3, span)?;
            let public_key = Self::bytes_at(arguments, 0, member, span)?;
            let message = Self::bytes_at(arguments, 1, member, span)?;
            let signature = Self::bytes_at(arguments, 2, member, span)?;
            return Ok(Value::Boolean(bn_crypto::crypto::ml_dsa_verify(
                &public_key,
                &message,
                &signature,
            )));
        }
        require_arity(member, arguments, 2, span)?;
        let key = match self.key_at(arguments, 0, member, span)? {
            Ok(material) => material,
            Err(failed) => return failure(&failed),
        };
        let payload = Self::bytes_at(arguments, 1, member, span)?;
        let (produced, rejected) = if method == "MlKemDecapsulate" {
            (
                bn_crypto::crypto::ml_kem_decapsulate(&key, &payload),
                CryptoFailure::Decapsulate,
            )
        } else {
            (
                bn_crypto::crypto::ml_dsa_sign(&key, &payload),
                CryptoFailure::SigningKey,
            )
        };
        match produced {
            Some(bytes) => Ok(insert_crypto_bytes(bytes)),
            None => failure(&rejected),
        }
    }

    /// Ed25519 and ECDSA P-256. Both are deterministic, so a signature is a
    /// function of the key and message alone. Verification returns a plain
    /// `BOOLEAN`: an invalid signature is an answer, not a failure.
    fn signature(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        let ed25519 = method.starts_with("Ed25519");
        if method.ends_with("Verify") {
            require_arity(member, arguments, 3, span)?;
            let public_key = Self::bytes_at(arguments, 0, member, span)?;
            let message = Self::bytes_at(arguments, 1, member, span)?;
            let signature = Self::bytes_at(arguments, 2, member, span)?;
            return Ok(Value::Boolean(if ed25519 {
                bn_crypto::crypto::ed25519_verify(&public_key, &message, &signature)
            } else {
                bn_crypto::crypto::p256_verify(&public_key, &message, &signature)
            }));
        }
        let key = match self.key_at(arguments, 0, member, span)? {
            Ok(material) => material,
            Err(failed) => return failure(&failed),
        };
        let produced = if method.ends_with("PublicKey") {
            require_arity(member, arguments, 1, span)?;
            if ed25519 {
                bn_crypto::crypto::ed25519_public_key(&key)
            } else {
                bn_crypto::crypto::p256_public_key(&key)
            }
        } else {
            require_arity(member, arguments, 2, span)?;
            let message = Self::bytes_at(arguments, 1, member, span)?;
            if ed25519 {
                bn_crypto::crypto::ed25519_sign(&key, &message)
            } else {
                bn_crypto::crypto::p256_sign(&key, &message)
            }
        };
        match produced {
            Some(bytes) => Ok(insert_crypto_bytes(bytes)),
            None => failure(&CryptoFailure::Key(
                match (ed25519, method.ends_with("Sign")) {
                    (true, true) => "BNCrypto.Ed25519Sign",
                    (true, false) => "BNCrypto.Ed25519PublicKey",
                    (false, true) => "BNCrypto.EcdsaP256Sign",
                    (false, false) => "BNCrypto.EcdsaP256PublicKey",
                },
            )),
        }
    }

    /// HMAC-SHA-256 and Argon2id. Verification is constant-time; Argon2id
    /// rejects out-of-range parameters rather than weakening them.
    fn mac_or_kdf(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "HmacSha256" => {
                require_arity(member, arguments, 2, span)?;
                let key = match self.key_at(arguments, 0, member, span)? {
                    Ok(material) => material,
                    Err(failed) => return failure(&failed),
                };
                let data = Self::bytes_at(arguments, 1, member, span)?;
                Ok(insert_crypto_bytes(bn_crypto::crypto::hmac_sha256(
                    &key, &data,
                )))
            }
            "VerifyHmacSha256" => {
                require_arity(member, arguments, 3, span)?;
                let key = match self.key_at(arguments, 0, member, span)? {
                    Ok(material) => material,
                    Err(failed) => return failure(&failed),
                };
                let data = Self::bytes_at(arguments, 1, member, span)?;
                let tag = Self::bytes_at(arguments, 2, member, span)?;
                Ok(Value::Boolean(bn_crypto::crypto::hmac_verify(
                    &key, &data, &tag,
                )))
            }
            _ => {
                require_arity(member, arguments, 5, span)?;
                let password = zeroize::Zeroizing::new(Self::bytes_at(arguments, 0, member, span)?);
                let salt = Self::bytes_at(arguments, 1, member, span)?;
                let mut costs = [0_u32; 3];
                for (slot, argument) in costs.iter_mut().zip(&arguments[2..5]) {
                    let Value::Integer(value, _) = argument else {
                        return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
                    };
                    let Ok(value) = u32::try_from(*value) else {
                        return Err(type_mismatch(
                            "a non-negative INTEGER",
                            "out-of-range value",
                            member,
                            span,
                        ));
                    };
                    *slot = value;
                }
                match bn_crypto::crypto::argon2id(
                    &password,
                    &salt,
                    bn_crypto::crypto::Argon2Params {
                        secret: &[],
                        associated_data: &[],
                        memory_kib: costs[0],
                        iterations: costs[1],
                        parallelism: costs[2],
                        tag_length: 32,
                    },
                ) {
                    Some(tag) => Ok(insert_crypto_bytes(tag)),
                    None => failure(&CryptoFailure::Argon2id),
                }
            }
        }
    }

    /// Digests, buffer construction and buffer inspection — the members that do
    /// not involve a key.
    fn digest_or_buffer(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "SHA256" | "SHA512" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(data) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                let digest = if method == "SHA256" {
                    bn_crypto::crypto::sha256_hex(data.as_bytes())
                } else {
                    bn_crypto::crypto::sha512_hex(data.as_bytes())
                };
                Ok(Value::String(shared_string(digest.as_str())))
            }
            "FromText" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(text) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                Ok(insert_crypto_bytes(text.as_bytes().to_vec()))
            }
            "FromHex" => {
                require_arity(member, arguments, 1, span)?;
                let Value::String(text) = &arguments[0] else {
                    return Err(type_mismatch("STRING", "non-STRING value", member, span));
                };
                match bn_crypto::crypto::decode_hex(text.as_ref()) {
                    Some(bytes) => Ok(insert_crypto_bytes(bytes)),
                    None => failure(&CryptoFailure::Hex(text.to_string())),
                }
            }
            "Length" => self.length_of(arguments, member, span),
            "ToHex" => {
                require_arity(member, arguments, 1, span)?;
                let Some(handle) = crypto_id(&arguments[0], KIND_BYTES) else {
                    return Err(type_mismatch(
                        "BNCrypto.Bytes",
                        "non-BNCrypto.Bytes value",
                        member,
                        span,
                    ));
                };
                let hex = bn_crypto::crypto::encode_hex(&buffer_vec(handle, span)?);
                Ok(Value::String(shared_string(hex.as_str())))
            }
            "ToBytes" => {
                require_arity(member, arguments, 1, span)?;
                let bytes = self.secret_at(arguments, 0, member, span)?;
                Ok(insert_crypto_bytes(bytes))
            }
            "ConstantTimeEquals" => self.constant_time_equals(arguments, member, span),
            "NewSecret" | "SecretFromText" => self.new_secret_from_text(arguments, member, span),
            _ => Self::slice(member, arguments, span),
        }
    }

    fn length_of(
        &self,
        arguments: &[Value],
        member: &str,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        match &arguments[0] {
            Value::LibraryHandle { provider, kind, id } if provider.as_ref() == NAME => {
                match kind.as_ref() {
                    KIND_BYTES => {
                        let length = buffer_len(*id, span)?;
                        Ok(Value::Integer(
                            i128::try_from(length).unwrap_or(i128::MAX),
                            IntegerType::Int32,
                        ))
                    }
                    KIND_SECRET => {
                        let length = self.secret(*id, span)?.len();
                        Ok(Value::Integer(
                            i128::try_from(length).unwrap_or(i128::MAX),
                            IntegerType::Int32,
                        ))
                    }
                    KIND_KEY => {
                        let entry = self.keys.get(id).ok_or_else(|| {
                            runtime_error(
                                bn_diag::DiagId::USE_AFTER_RELEASE,
                                "BNCrypto.Key is invalid",
                                span,
                            )
                        })?;
                        let length = if entry.zeroized {
                            0
                        } else {
                            entry.material.len()
                        };
                        Ok(Value::Integer(
                            i128::try_from(length).unwrap_or(i128::MAX),
                            IntegerType::Int32,
                        ))
                    }
                    KIND_SECRET_KEY => {
                        let entry = self.secret_keys.get(id).ok_or_else(|| {
                            runtime_error(
                                bn_diag::DiagId::USE_AFTER_RELEASE,
                                "BNCrypto.SecretKey is invalid",
                                span,
                            )
                        })?;
                        let length = if entry.zeroized {
                            0
                        } else {
                            entry.material.len()
                        };
                        Ok(Value::Integer(
                            i128::try_from(length).unwrap_or(i128::MAX),
                            IntegerType::Int32,
                        ))
                    }
                    _ => Err(type_mismatch(
                        "BNCrypto.Bytes, BNCrypto.Secret, BNCrypto.Key or BNCrypto.SecretKey",
                        "non-crypto value",
                        member,
                        span,
                    )),
                }
            }
            _ => Err(type_mismatch(
                "BNCrypto.Bytes, BNCrypto.Secret, BNCrypto.Key or BNCrypto.SecretKey",
                "non-crypto value",
                member,
                span,
            )),
        }
    }

    fn constant_time_equals(
        &self,
        arguments: &[Value],
        member: &str,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 2, span)?;
        let a = match &arguments[0] {
            Value::LibraryHandle { provider, kind, id }
                if provider.as_ref() == NAME && kind.as_ref() == KIND_BYTES =>
            {
                buffer_vec(*id, span)?
            }
            Value::LibraryHandle { provider, kind, id }
                if provider.as_ref() == NAME && kind.as_ref() == KIND_SECRET =>
            {
                self.secret(*id, span)?.to_vec()
            }
            _ => {
                return Err(type_mismatch(
                    "BNCrypto.Bytes or BNCrypto.Secret",
                    "non-crypto value",
                    member,
                    span,
                ));
            }
        };
        let b = match &arguments[1] {
            Value::LibraryHandle { provider, kind, id }
                if provider.as_ref() == NAME && kind.as_ref() == KIND_BYTES =>
            {
                buffer_vec(*id, span)?
            }
            Value::LibraryHandle { provider, kind, id }
                if provider.as_ref() == NAME && kind.as_ref() == KIND_SECRET =>
            {
                self.secret(*id, span)?.to_vec()
            }
            _ => {
                return Err(type_mismatch(
                    "BNCrypto.Bytes or BNCrypto.Secret",
                    "non-crypto value",
                    member,
                    span,
                ));
            }
        };
        Ok(Value::Boolean(bn_crypto::crypto::constant_time_equals(
            &a, &b,
        )))
    }

    fn new_secret_from_text(
        &mut self,
        arguments: &[Value],
        member: &str,
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 1, span)?;
        let Value::String(text) = &arguments[0] else {
            return Err(type_mismatch("STRING", "non-STRING value", member, span));
        };
        Ok(self.insert_secret(text.as_bytes().to_vec()))
    }

    /// `Slice(start, length)` of a `Bytes`; out of range is an `Error`.
    fn slice(member: &str, arguments: &[Value], span: Span) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 3, span)?;
        let bytes = Self::bytes_at(arguments, 0, member, span)?;
        let mut bounds = [0_i64; 2];
        for (slot, argument) in bounds.iter_mut().zip(&arguments[1..3]) {
            let Value::Integer(value, _) = argument else {
                return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
            };
            *slot = i64::try_from(*value).unwrap_or(if *value < 0 { i64::MIN } else { i64::MAX });
        }
        let [start, length] = bounds;
        let range = usize::try_from(start)
            .ok()
            .zip(usize::try_from(length).ok())
            .and_then(|(from, count)| Some((from, from.checked_add(count)?)))
            .filter(|(_, end)| *end <= bytes.len());
        match range {
            Some((from, end)) => Ok(insert_crypto_bytes(bytes[from..end].to_vec())),
            // Out of range is an Error, never a short buffer that could
            // pass for a key.
            None => failure(&CryptoFailure::Slice {
                start,
                length,
                size: bytes.len(),
            }),
        }
    }

    /// Seals or opens under one of the two AEAD algorithms. Every operand is a
    /// `Bytes` handle; a rejected key, nonce or tag becomes an `Error` value the
    /// caller must handle, never a partial or unauthenticated buffer.
    fn aead(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        require_arity(member, arguments, 4, span)?;
        let key = match self.key_at(arguments, 0, member, span)? {
            Ok(material) => material,
            Err(failed) => return failure(&failed),
        };
        let nonce = zeroize::Zeroizing::new(Self::bytes_at(arguments, 1, member, span)?);
        let data = zeroize::Zeroizing::new(Self::bytes_at(arguments, 2, member, span)?);
        let aad = Self::bytes_at(arguments, 3, member, span)?;
        let algorithm = if method.ends_with("AesGcm") {
            bn_crypto::crypto::Aead::Aes256Gcm
        } else {
            bn_crypto::crypto::Aead::ChaCha20Poly1305
        };
        let sealing = method.starts_with("Seal");
        let result = if sealing {
            bn_crypto::crypto::seal(algorithm, &key, &nonce, &data, &aad)
        } else {
            bn_crypto::crypto::open(algorithm, &key, &nonce, &data, &aad)
        };
        match result {
            Some(bytes) => Ok(insert_crypto_bytes(bytes)),
            None => failure(&if sealing {
                CryptoFailure::Seal(algorithm)
            } else {
                CryptoFailure::Open(algorithm)
            }),
        }
    }

    /// Entropy and key creation: `RandomBytes`, `GenerateNonce`, `GenerateKey`, `ImportKey`.
    fn key_or_entropy(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "RandomBytes" => {
                require_arity(member, arguments, 1, span)?;
                let Value::Integer(length, _) = &arguments[0] else {
                    return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
                };
                match bn_crypto::crypto::random_bytes(*length) {
                    Ok(bytes) => Ok(insert_crypto_bytes(bytes)),
                    Err(err) => failure(&err),
                }
            }
            "GenerateNonce" => {
                require_arity(member, arguments, 1, span)?;
                let Value::Integer(algorithm, _) = &arguments[0] else {
                    return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
                };
                let Ok(alg) = i32::try_from(*algorithm) else {
                    return Err(type_mismatch(
                        "an INTEGER algorithm code",
                        "out-of-range value",
                        member,
                        span,
                    ));
                };
                match bn_crypto::crypto::generate_nonce(alg) {
                    Ok(nonce) => Ok(insert_crypto_bytes(nonce)),
                    Err(err) => failure(&err),
                }
            }
            "GenerateKey" => {
                require_arity(member, arguments, 1, span)?;
                let Value::Integer(algorithm, _) = &arguments[0] else {
                    return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
                };
                let Ok(alg) = i32::try_from(*algorithm) else {
                    return Err(type_mismatch(
                        "an INTEGER algorithm code",
                        "out-of-range value",
                        member,
                        span,
                    ));
                };
                match bn_crypto::crypto::generate_key_material(alg) {
                    Ok(material) => Ok(self.insert_key(alg, material)),
                    Err(err) => failure(&err),
                }
            }
            "ImportKey" => {
                require_arity(member, arguments, 2, span)?;
                let raw_bytes = Self::bytes_at(arguments, 0, member, span)?;
                let Value::Integer(algorithm, _) = &arguments[1] else {
                    return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
                };
                let Ok(alg) = i32::try_from(*algorithm) else {
                    return Err(type_mismatch(
                        "an INTEGER algorithm code",
                        "out-of-range value",
                        member,
                        span,
                    ));
                };
                let Some(expected_len) = bn_crypto::crypto::required_key_length(alg) else {
                    return failure(&CryptoFailure::Algorithm(alg));
                };
                if raw_bytes.len() != expected_len {
                    return failure(&CryptoFailure::KeyLength {
                        expected: expected_len,
                        actual: raw_bytes.len(),
                    });
                }
                let material = zeroize::Zeroizing::new(raw_bytes);
                Ok(self.insert_key(alg, material))
            }
            _ => self.key_inspection(method, member, arguments, span),
        }
    }

    /// `Key` inspection and erasure: `Algorithm` and `Zeroize`.
    fn key_inspection(
        &mut self,
        method: &str,
        member: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "Algorithm" => {
                require_arity(member, arguments, 1, span)?;
                match &arguments[0] {
                    Value::LibraryHandle { provider, kind, id }
                        if provider.as_ref() == NAME && kind.as_ref() == KIND_KEY =>
                    {
                        let entry = self.keys.get(id).ok_or_else(|| {
                            runtime_error(
                                bn_diag::DiagId::USE_AFTER_RELEASE,
                                "BNCrypto.Key is invalid",
                                span,
                            )
                        })?;
                        Ok(Value::Integer(
                            i128::from(entry.algorithm),
                            IntegerType::Int32,
                        ))
                    }
                    Value::LibraryHandle { provider, kind, id }
                        if provider.as_ref() == NAME && kind.as_ref() == KIND_SECRET_KEY =>
                    {
                        let entry = self.secret_keys.get(id).ok_or_else(|| {
                            runtime_error(
                                bn_diag::DiagId::USE_AFTER_RELEASE,
                                "BNCrypto.SecretKey is invalid",
                                span,
                            )
                        })?;
                        Ok(Value::String(shared_string(entry.alg.as_str())))
                    }
                    _ => Err(type_mismatch(
                        "BNCrypto.Key or BNCrypto.SecretKey",
                        "non-key value",
                        member,
                        span,
                    )),
                }
            }
            "Zeroize" => {
                require_arity(member, arguments, 1, span)?;
                match &arguments[0] {
                    Value::LibraryHandle { provider, kind, id } if provider.as_ref() == NAME => {
                        match kind.as_ref() {
                            KIND_KEY => {
                                let entry = self.keys.get_mut(id).ok_or_else(|| {
                                    runtime_error(
                                        bn_diag::DiagId::USE_AFTER_RELEASE,
                                        "BNCrypto.Key is invalid",
                                        span,
                                    )
                                })?;
                                entry.material.zeroize();
                                entry.zeroized = true;
                                Ok(Value::Null)
                            }
                            KIND_BYTES => {
                                if bn_crypto::crypto_abi::zeroize_bytes(*id) {
                                    Ok(Value::Null)
                                } else {
                                    Err(runtime_error(
                                        bn_diag::DiagId::USE_AFTER_RELEASE,
                                        "BNCrypto.Bytes is invalid",
                                        span,
                                    ))
                                }
                            }
                            KIND_SECRET => {
                                let buf = self.secrets.get_mut(id).ok_or_else(|| {
                                    runtime_error(
                                        bn_diag::DiagId::USE_AFTER_RELEASE,
                                        "BNCrypto.Secret is invalid",
                                        span,
                                    )
                                })?;
                                buf.as_mut_slice().zeroize();
                                Ok(Value::Null)
                            }
                            KIND_SECRET_KEY => {
                                let entry = self.secret_keys.get_mut(id).ok_or_else(|| {
                                    runtime_error(
                                        bn_diag::DiagId::USE_AFTER_RELEASE,
                                        "BNCrypto.SecretKey is invalid",
                                        span,
                                    )
                                })?;
                                entry.material.as_mut_slice().zeroize();
                                entry.zeroized = true;
                                Ok(Value::Null)
                            }
                            _ => Err(type_mismatch(
                                "BNCrypto.Key, BNCrypto.SecretKey, BNCrypto.Bytes or BNCrypto.Secret",
                                "non-key value",
                                member,
                                span,
                            )),
                        }
                    }
                    _ => Err(type_mismatch(
                        "BNCrypto.Bytes, BNCrypto.Key, BNCrypto.Secret or BNCrypto.SecretKey",
                        "non-crypto value",
                        member,
                        span,
                    )),
                }
            }
            _ => Err(name_not_found(method, "BNCrypto function", span)),
        }
    }
}
