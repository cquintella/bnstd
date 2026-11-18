fn csprng_dispatch(
    method: &str,
    member: &str,
    arguments: &[Value],
    span: Span,
) -> Result<Value, Diagnostic> {
    match method {
        "RandomInt" => {
            require_arity(member, arguments, 2, span)?;
            let Value::Integer(min, _) = &arguments[0] else {
                return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
            };
            let Value::Integer(max, _) = &arguments[1] else {
                return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
            };
            let Ok(min_i64) = i64::try_from(*min) else {
                return Err(type_mismatch("INTEGER", "out-of-range value", member, span));
            };
            let Ok(max_i64) = i64::try_from(*max) else {
                return Err(type_mismatch("INTEGER", "out-of-range value", member, span));
            };
            match bn_crypto::crypto::random_int(min_i64, max_i64) {
                Ok(val) => Ok(Value::Integer(i128::from(val), IntegerType::Int64)),
                Err(err) => failure(&err),
            }
        }
        "RandomToken" => {
            require_arity(member, arguments, 1, span)?;
            let Value::Integer(n_bytes, _) = &arguments[0] else {
                return Err(type_mismatch("INTEGER", "non-INTEGER value", member, span));
            };
            let Ok(n_bytes_i64) = i64::try_from(*n_bytes) else {
                return Err(type_mismatch("INTEGER", "out-of-range value", member, span));
            };
            match bn_crypto::crypto::random_token(n_bytes_i64) {
                Ok(token) => Ok(Value::String(shared_string(token))),
                Err(err) => failure(&err),
            }
        }
        "RandomUuidV4" => {
            require_arity(member, arguments, 0, span)?;
            Ok(Value::String(shared_string(
                bn_crypto::crypto::random_uuid_v4(),
            )))
        }
        "UuidV7" => {
            require_arity(member, arguments, 0, span)?;
            Ok(Value::String(shared_string(bn_crypto::crypto::uuid_v7())))
        }
        "RandomPassword" => {
            require_arity(member, arguments, 1, span)?;
            let Value::Record { record } = &arguments[0] else {
                return Err(type_mismatch(
                    "Crypto.PasswordGenOptions",
                    "non-record value",
                    member,
                    span,
                ));
            };
            let length = match record.get(0) {
                Some(Value::Integer(len, _)) => usize::try_from(*len).unwrap_or(0),
                _ => 20,
            };
            let upper = match record.get(1) {
                Some(Value::Boolean(b)) => *b,
                _ => true,
            };
            let lower = match record.get(2) {
                Some(Value::Boolean(b)) => *b,
                _ => true,
            };
            let digits = match record.get(3) {
                Some(Value::Boolean(b)) => *b,
                _ => true,
            };
            let symbols = match record.get(4) {
                Some(Value::Boolean(b)) => *b,
                _ => true,
            };
            let opts = bn_crypto::crypto::PasswordGenOptions {
                length,
                include_uppercase: upper,
                include_lowercase: lower,
                include_digits: digits,
                include_symbols: symbols,
            };
            match bn_crypto::crypto::random_password(opts) {
                Ok(pwd) => Ok(Value::String(shared_string(pwd))),
                Err(err) => failure(&err),
            }
        }
        "RandomPasswordFields" => {
            require_arity(member, arguments, 5, span)?;
            let length = match arguments[0] {
                Value::Integer(len, _) => usize::try_from(len).unwrap_or(0),
                _ => 20,
            };
            let upper = match arguments[1] {
                Value::Boolean(b) => b,
                _ => true,
            };
            let lower = match arguments[2] {
                Value::Boolean(b) => b,
                _ => true,
            };
            let digits = match arguments[3] {
                Value::Boolean(b) => b,
                _ => true,
            };
            let symbols = match arguments[4] {
                Value::Boolean(b) => b,
                _ => true,
            };
            let opts = bn_crypto::crypto::PasswordGenOptions {
                length,
                include_uppercase: upper,
                include_lowercase: lower,
                include_digits: digits,
                include_symbols: symbols,
            };
            match bn_crypto::crypto::random_password(opts) {
                Ok(pwd) => Ok(Value::String(shared_string(pwd))),
                Err(err) => failure(&err),
            }
        }
        _ => Err(name_not_found(method, "BNCrypto CSPRNG function", span)),
    }
}

/// Field index of `policy` in each options record (`modules/bn/BNCrypto.bn`).
const HASH_OPTS_POLICY_FIELD: usize = 1;
const MAC_OPTS_POLICY_FIELD: usize = 1;
const KEY_PAIR_OPTS_POLICY_FIELD: usize = 1;
/// `AeadOptions` fields after `alg` (index 0), in declaration order.
const AEAD_OPTS_AAD_FIELD: usize = 1;
const AEAD_OPTS_INCLUDE_KEY_ID_FIELD: usize = 2;
/// `PasswordOptions` fields, in declaration order.
const PASSWORD_OPTS_MEMORY_FIELD: usize = 0;
const PASSWORD_OPTS_ITERATIONS_FIELD: usize = 1;
const PASSWORD_OPTS_PARALLELISM_FIELD: usize = 2;

/// The options record at `index`, or a type mismatch naming `expected`.
fn options_record<'a>(
    arguments: &'a [Value],
    index: usize,
    expected: &str,
    member: &str,
    span: Span,
) -> Result<&'a RecordValue, Diagnostic> {
    match arguments.get(index) {
        Some(Value::Record { record }) => Ok(record),
        _ => Err(type_mismatch(expected, "non-record value", member, span)),
    }
}

/// The `alg` field (index 0) of an options record. Its default is the
/// record's; a value out of `INT32` range is a type mismatch, never replaced.
fn options_alg(record: &RecordValue, member: &str, span: Span) -> Result<i32, Diagnostic> {
    match record.get(0) {
        Some(Value::Integer(value, _)) => i32::try_from(*value)
            .map_err(|_| type_mismatch("INT32", "out-of-range alg value", member, span)),
        _ => Err(type_mismatch(
            "INTEGER",
            "non-integer alg field",
            member,
            span,
        )),
    }
}

/// The `policy` field of an options record (`Policy { allowLegacy, fipsOnly }`).
fn options_policy(record: &RecordValue, field: usize) -> CryptoPolicy {
    let Some(Value::Record { record: policy }) = record.get(field) else {
        return CryptoPolicy::default();
    };
    CryptoPolicy {
        allow_legacy: matches!(policy.get(0), Some(Value::Boolean(true))),
        fips_only: matches!(policy.get(1), Some(Value::Boolean(true))),
    }
}

/// `MacWith` and `MacStream.New`/`NewWith`: a `MacOptions` record gives the
/// algorithm and the policy, an INTEGER gives the algorithm, no argument is
/// HMAC-SHA256 with the default policy.
fn mac_alg_and_policy(
    argument: Option<&Value>,
    member: &str,
    span: Span,
) -> Result<(i32, CryptoPolicy), Diagnostic> {
    match argument {
        Some(Value::Record { record }) => Ok((
            options_alg(record, member, span)?,
            options_policy(record, MAC_OPTS_POLICY_FIELD),
        )),
        Some(Value::Integer(value, _)) => Ok((
            i32::try_from(*value)
                .map_err(|_| type_mismatch("INT32", "out-of-range alg value", member, span))?,
            CryptoPolicy::default(),
        )),
        None => Ok((bn_crypto::crypto::MAC_HMAC_SHA256, CryptoPolicy::default())),
        Some(_) => Err(type_mismatch(
            "BNCrypto.MacOptions",
            "non-record value",
            member,
            span,
        )),
    }
}

/// A private key's seed (wiped when dropped) and its `Alg` selector.
type PrivateMaterial = (zeroize::Zeroizing<Vec<u8>>, i32);

/// `EncryptFileWithPassword(inPath, outPath, password)` and
/// `DecryptFileWithPassword(...)`: `VOID OR Error`, under the file policy.
fn password_file_op(
    fs: &bn_rt::FsPolicy,
    method: &str,
    member: &str,
    arguments: &[Value],
    span: Span,
) -> Result<Value, Diagnostic> {
    require_arity(member, arguments, 3, span)?;
    let text_at = |index: usize| match arguments.get(index) {
        Some(Value::String(text)) => Ok(text.to_string()),
        _ => Err(type_mismatch(
            bn_crypto::catalog::text("type.string.expected"),
            bn_crypto::catalog::text("type.string.found"),
            member,
            span,
        )),
    };
    let (input, output, password) = (text_at(0)?, text_at(1)?, text_at(2)?);
    let (input, output) = (std::path::Path::new(&input), std::path::Path::new(&output));
    let result = if method == "EncryptFileWithPassword" {
        bn_crypto::crypto_file::bn_encrypt_file_with_password(fs, &password, input, output)
    } else {
        bn_crypto::crypto_file::bn_decrypt_file_with_password(fs, &password, input, output)
    };
    match result {
        Ok(()) => Ok(Value::Null),
        Err(err) => failure(&err),
    }
}

/// The bytes behind a `BNCrypto.Bytes` handle, from the one shared store.
fn buffer_vec(handle: u64, span: Span) -> Result<Vec<u8>, Diagnostic> {
    bn_crypto::crypto_abi::bytes(handle).ok_or_else(|| released_bytes(span))
}

/// The length of a `BNCrypto.Bytes`, from the one shared store.
fn buffer_len(handle: u64, span: Span) -> Result<usize, Diagnostic> {
    bn_crypto::crypto_abi::bytes_len(handle).ok_or_else(|| released_bytes(span))
}

fn released_bytes(span: Span) -> Diagnostic {
    runtime_error(
        bn_diag::DiagId::USE_AFTER_RELEASE,
        bn_crypto::catalog::text("msg.bncrypto_bytes_was_already_released"),
        span,
    )
}
