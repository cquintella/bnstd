// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Known-answer tests for the classical signatures, copied from the RFCs:
//!
//! * Ed25519: RFC 8032 section 7.1, TEST 1, 2, 3 and SHA(abc)
//!   (<https://www.rfc-editor.org/rfc/rfc8032.txt>, SHA-256 of that text
//!   ed63657ff389301282b169b0abde9b5dd2c7e4d524fdfa5da6ff3094fc93c4c3).
//! * ECDSA P-256 with SHA-256: RFC 6979 appendix A.2.5, messages "sample" and
//!   "test" (<https://www.rfc-editor.org/rfc/rfc6979.txt>, SHA-256 of that text
//!   456e8f17558fdbd206f968b96fc6f1b4a71ea331ab30ad17f711ab3adaa7d701).
//!
//! Both algorithms sign deterministically (RFC 8032; RFC 6979 nonces), so the
//! signature bytes must match exactly, and each signature must verify.
//!
//! ECDSA signatures are low-S (BDFL decision, 2026-12-19): signing writes s as
//! min(s, n - s) and verification refuses s > n/2. RFC 6979 prints the s its
//! nonce gives, so where that s is high the expected signature is its low-S
//! form, computed by the ecdsa crate (`Signature::normalize_s`), and the
//! RFC's own high-S bytes must not verify.

use bn_core_crypto::crypto::{
    decode_hex, ed25519_public_key, ed25519_sign, ed25519_verify, p256_public_key, p256_sign,
    p256_verify,
};

fn bytes(hex: &str) -> Vec<u8> {
    let decoded = decode_hex(hex);
    assert!(decoded.is_some(), "test vector is not hex: {hex}");
    decoded.unwrap_or_default()
}

struct Ed25519Case {
    name: &'static str,
    secret: &'static str,
    public: &'static str,
    message: &'static str,
    signature: &'static str,
}

const ED25519_CASES: [Ed25519Case; 4] = [
    Ed25519Case {
        name: "TEST 1",
        secret: "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
        public: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
        message: "",
        signature: concat!(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155",
            "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        ),
    },
    Ed25519Case {
        name: "TEST 2",
        secret: "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
        public: "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
        message: "72",
        signature: concat!(
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da",
            "085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"
        ),
    },
    Ed25519Case {
        name: "TEST 3",
        secret: "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
        public: "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
        message: "af82",
        signature: concat!(
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac",
            "18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a"
        ),
    },
    Ed25519Case {
        name: "TEST SHA(abc)",
        secret: "833fe62409237b9d62ec77587520911e9a759cec1d19755b7da901b96dca3d42",
        public: "ec172b93ad5e563bf4932c70e1245034c35467ef2efd4d64ebf819683467e2bf",
        message: concat!(
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a",
            "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        ),
        signature: concat!(
            "dc2a4459e7369633a52b1bf277839a00201009a3efbf3ecb69bea2186c26b589",
            "09351fc9ac90b3ecfdfbc7c66431e0303dca179c138ac17ad9bef1177331a704"
        ),
    },
];

#[test]
fn ed25519_matches_the_rfc_8032_test_vectors() {
    for case in &ED25519_CASES {
        let secret = bytes(case.secret);
        let message = bytes(case.message);
        let public = bytes(case.public);
        let signature = bytes(case.signature);
        assert_eq!(
            ed25519_public_key(&secret),
            Some(public.clone()),
            "{} public key",
            case.name
        );
        assert_eq!(
            ed25519_sign(&secret, &message),
            Some(signature.clone()),
            "{} signature",
            case.name
        );
        assert!(
            ed25519_verify(&public, &message, &signature),
            "{} verifies",
            case.name
        );
    }
}

/// RFC 6979 A.2.5 key pair: private scalar x, public point (Ux, Uy).
const P256_PRIVATE: &str = "c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721";
const P256_PUBLIC_X: &str = "60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6";
const P256_PUBLIC_Y: &str = "7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299";

struct P256Case {
    message: &'static [u8],
    r: &'static str,
    s: &'static str,
}

const P256_SHA256_CASES: [P256Case; 2] = [
    P256Case {
        message: b"sample",
        r: "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716",
        s: "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8",
    },
    P256Case {
        message: b"test",
        r: "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367",
        s: "019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083",
    },
];

#[test]
fn ecdsa_p256_matches_the_rfc_6979_sha256_test_vectors_in_low_s_form() {
    let private = bytes(P256_PRIVATE);
    let mut public = vec![0x04];
    public.extend(bytes(P256_PUBLIC_X));
    public.extend(bytes(P256_PUBLIC_Y));
    assert_eq!(
        p256_public_key(&private),
        Some(public.clone()),
        "public key"
    );
    let mut high_s_cases = 0;
    for case in &P256_SHA256_CASES {
        let mut rfc = bytes(case.r);
        rfc.extend(bytes(case.s));
        let parsed = p256::ecdsa::Signature::from_slice(&rfc);
        assert!(parsed.is_ok(), "RFC signature parses");
        let low = parsed
            .map(|signature| signature.normalize_s().to_bytes().to_vec())
            .unwrap_or_default();
        let name = String::from_utf8_lossy(case.message);
        assert_eq!(low[..32], rfc[..32], "{name}: normalization keeps r");
        assert_eq!(
            p256_sign(&private, case.message),
            Some(low.clone()),
            "{name} signature"
        );
        assert!(
            p256_verify(&public, case.message, &low),
            "{name} low-S verifies"
        );
        if low != rfc {
            high_s_cases += 1;
            assert!(
                !p256_verify(&public, case.message, &rfc),
                "{name}: high-S is refused"
            );
        }
    }
    // "sample" has a high s in RFC 6979; "test" has a low one.
    assert_eq!(high_s_cases, 1);
}
