// Basic Next crypto encoding and checksum tests
// Checks Base64, Base64Url, PEM, strict UTF-8 text conversion, Concat,
// CRC32, CRC32c, Adler32, XxHash64, and file checksum verification.

#![allow(clippy::similar_names, reason = "paired encode and decode names")]
#![allow(
    clippy::panic,
    clippy::expect_used,
    clippy::string_slice,
    clippy::let_underscore_must_use,
    clippy::allow_attributes_without_reason,
    unreachable_pub,
    reason = "integration tests and test helpers"
)]

use bn_core_crypto::crypto_encoding::{
    bn_adler32, bn_base64_decode, bn_base64_encode, bn_base64url_decode, bn_base64url_encode,
    bn_bytes_concat, bn_bytes_to_text, bn_crc32, bn_crc32c, bn_pem_decode, bn_pem_encode,
    bn_verify_file_checksum, bn_xxhash64,
};
use std::fs;

#[test]
fn test_base64_and_base64url() {
    let vectors = [
        (b"".as_slice(), "", ""),
        (b"f".as_slice(), "Zg==", "Zg"),
        (b"fo".as_slice(), "Zm8=", "Zm8"),
        (b"foo".as_slice(), "Zm9v", "Zm9v"),
        (b"foob".as_slice(), "Zm9vYg==", "Zm9vYg"),
        (b"fooba".as_slice(), "Zm9vYmE=", "Zm9vYmE"),
        (b"foobar".as_slice(), "Zm9vYmFy", "Zm9vYmFy"),
    ];

    for (raw, b64_expected, b64url_expected) in vectors {
        let b64 = bn_base64_encode(raw);
        assert_eq!(b64, b64_expected);
        let dec_b64 = bn_base64_decode(&b64).expect("decode base64");
        assert_eq!(dec_b64, raw);

        let b64url = bn_base64url_encode(raw);
        assert_eq!(b64url, b64url_expected);
        let dec_b64url = bn_base64url_decode(&b64url).expect("decode base64url");
        assert_eq!(dec_b64url, raw);
    }

    // Invalid base64
    assert!(bn_base64_decode("!@#$%^").is_err());
    assert!(bn_base64url_decode("!@#$%^").is_err());
}

#[test]
fn test_pem_encoding_and_decoding() {
    let der = b"mock-der-payload-bytes";
    let pem = bn_pem_encode("CERTIFICATE", der);
    assert!(pem.starts_with("-----BEGIN CERTIFICATE-----\n"));
    assert!(pem.ends_with("-----END CERTIFICATE-----\n"));

    let decoded = bn_pem_decode(&pem).expect("decode valid pem");
    assert_eq!(decoded, der);

    // Malformed PEM
    assert!(bn_pem_decode("-----BEGIN CERTIFICATE-----\nZm9v\n").is_err());
    assert!(bn_pem_decode("not a pem").is_err());
}

#[test]
fn test_strict_utf8_to_text() {
    let valid = b"Hello Basic Next \xc3\xa9!";
    let text = bn_bytes_to_text(valid).expect("valid utf-8");
    assert_eq!(text, "Hello Basic Next é!");

    let invalid = [0xff, 0xfe, 0x12];
    assert!(bn_bytes_to_text(&invalid).is_err());
}

#[test]
fn test_bytes_concat() {
    let a = b"Part A ";
    let b = b"Part B";
    let combined = bn_bytes_concat(a, b);
    assert_eq!(combined, b"Part A Part B");
}

#[test]
fn test_non_cryptographic_checksums() {
    let input = b"123456789";

    // Standard known test vector values for "123456789"
    let crc = bn_crc32(input);
    assert_eq!(crc, 0xcbf4_3926);

    let crc_c = bn_crc32c(input);
    assert_eq!(crc_c, 0xe306_9283);

    let adler = bn_adler32(input);
    assert_eq!(adler, 0x091e_01de);

    let xx64_empty = bn_xxhash64(b"");
    assert_eq!(xx64_empty, 0xef46_db37_51d8_e999);

    let xx64_abc = bn_xxhash64(b"abc");
    assert_eq!(xx64_abc, 0x44bc_2cf5_ad77_0999);

    let xx64 = bn_xxhash64(input);
    assert_eq!(xx64, 0x8cb8_41db_40e6_ae83);
}

/// `expected` checked against the file at `path`.
fn verify(path: &str, expected: &str) -> bool {
    let mut file = fs::File::open(path).expect("open the checksum file");
    bn_verify_file_checksum(&mut file, expected)
}

#[test]
fn test_verify_file_checksum() {
    let path = "test_checksum_verify.tmp";
    fs::write(path, b"123456789").expect("write test file");

    // SHA-256 of "123456789" is 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225
    let sha256_spec = "sha256:15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225";
    assert!(verify(path, sha256_spec));

    // CRC-32 of "123456789" is cbf43926
    let crc32_spec = "crc32:cbf43926";
    assert!(verify(path, crc32_spec));

    // Mismatched checksum
    assert!(!verify(path, "crc32:00000000"));

    // Unknown scheme
    assert!(!verify(path, "unknown:cbf43926"));

    let _ = fs::remove_file(path);
}

/// A decode error names the rule, never the input: the text may be a secret.
#[test]
fn decode_errors_do_not_echo_the_input() {
    let secret = "c2VjcmV0LWtleQ==!";
    for failure in [
        bn_base64_decode(secret).expect_err("not base64"),
        bn_base64url_decode(secret).expect_err("not base64url"),
        bn_pem_decode(secret).expect_err("not PEM"),
    ] {
        assert!(
            !failure.message().contains("c2VjcmV0"),
            "{}",
            failure.message()
        );
        assert!(!failure.cause().contains("c2VjcmV0"), "{}", failure.cause());
    }
}

#[test]
fn malformed_pem_is_a_parse_error() {
    for pem in ["garbage", "-----BEGIN X-----\n!!!!\n-----END X-----\n"] {
        assert_eq!(
            bn_pem_decode(pem).expect_err("malformed PEM").code(),
            bn_core_crypto::codes::PARSE_ERROR
        );
    }
}

/// Standard Base64 is strict (RFC 4648 section 4): a length that cannot hold a
/// byte, non-zero trailing bits, and more than two padding characters are
/// refused. Unpadded text of a valid length and line breaks are accepted.
#[test]
fn base64_decoding_is_strict() {
    for invalid in ["A", "QR==", "QQ===", "QQ=", "Q==="] {
        assert!(bn_base64_decode(invalid).is_err(), "{invalid} was accepted");
    }
    assert_eq!(bn_base64_decode("QQ==").expect("padded"), b"A");
    assert_eq!(bn_base64_decode("QQ").expect("unpadded"), b"A");
    assert_eq!(
        bn_base64_decode("QUJD\nREVG").expect("with a line break"),
        b"ABCDEF"
    );
}
