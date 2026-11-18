#[cfg(test)]
mod tests {
    /// `Crypto.*` codes in `modules/bn/BNCrypto.bn` are the ones both
    /// backends put in `Error.Code`.
    #[test]
    fn module_constants_match_the_runtime_codes() {
        use super::{CryptoProvider, insert_crypto_bytes};
        use bn_interp::provider::Provider;
        use bn_source::{Position, Revision, SourceId, Span};
        use bn_crypto::codes as crypto;
        use bn_value::Value;

        const POS: Position = Position {
            source_id: SourceId::UNKNOWN,
            revision: Revision::UNKNOWN,
            offset: 0,
            line: 0,
            column: 0,
        };
        const SPAN: Span = Span {
            start: POS,
            end: POS,
        };

        let module = include_str!("../../../modules/bn/BNCrypto.bn");
        let codes = [
            ("INVALID_ARGUMENT", crypto::INVALID_ARGUMENT),
            ("AUTHENTICATION_FAILED", crypto::AUTHENTICATION_FAILED),
            ("UNAVAILABLE", crypto::UNAVAILABLE),
            ("UNSUPPORTED_ALGORITHM", crypto::UNSUPPORTED_ALGORITHM),
            ("LEGACY_DISABLED", crypto::LEGACY_DISABLED),
            ("PARSE_ERROR", crypto::PARSE_ERROR),
            ("WRONG_KEY_TYPE", crypto::WRONG_KEY_TYPE),
            ("IO_ERROR", crypto::IO_ERROR),
            ("WRONG_PASSWORD", crypto::WRONG_PASSWORD),
        ];
        for (name, value) in codes {
            let line = format!("EXPORT CONST {name} AS INTEGER = {value}");
            assert!(module.contains(&line), "BNCrypto.bn lacks `{line}`");
        }

        let val = insert_crypto_bytes(b"hello".to_vec());
        assert!(super::crypto_id(&val, super::KIND_BYTES).is_some(), "expected CryptoBytes");

        let mut provider = CryptoProvider::default();
        let len_val = provider
            .length_of(std::slice::from_ref(&val), "Length", SPAN)
            .expect("length");
        match len_val {
            Value::Integer(5, _) => {}
            other => panic!("expected 5, got {other:?}"),
        }

        let eq_val = provider
            .constant_time_equals(&[val.clone(), val.clone()], "ConstantTimeEquals", SPAN)
            .expect("constant time equals");
        assert!(matches!(eq_val, Value::Boolean(true)));

        assert!(provider.retain(&val, SPAN).unwrap().is_ok());
        assert!(provider.release(&val, SPAN).unwrap().is_ok());
        assert!(provider.release(&val, SPAN).unwrap().is_ok());
    }
}
