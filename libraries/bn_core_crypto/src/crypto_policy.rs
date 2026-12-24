// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNCrypto.Policy`: the per-call policy an options record carries
//! (`language/0.7/bncrypto.md`, "Per-Call Cryptographic Policy"): one decision
//! per algorithm family.

use crate::catalog::generated::crypto as txt;
use crate::crypto_asymmetric::KEY_ALG_X25519;
use crate::crypto_error::CryptoFailure;
use crate::crypto_hash::{HASH_BLAKE2B, HASH_BLAKE3};
use crate::crypto_mac::MAC_BLAKE3_KEYED;

/// The policy of one call. `allow_legacy` is reserved: no legacy algorithm is
/// available in this version, so it changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CryptoPolicy {
    pub allow_legacy: bool,
    pub fips_only: bool,
}

/// Hash algorithms that are not FIPS-approved (FIPS 180-4 and 202 list SHA-2
/// and SHA-3 only).
const NON_FIPS_HASHES: [i32; 2] = [HASH_BLAKE2B, HASH_BLAKE3];
/// MAC algorithms that are not FIPS-approved (HMAC with SHA-2 is).
const NON_FIPS_MACS: [i32; 1] = [MAC_BLAKE3_KEYED];
/// Key-pair algorithms that are not FIPS-approved (Ed25519 and P-256 are,
/// FIPS 186-5; X25519 key agreement is not in SP 800-56A Rev. 3).
const NON_FIPS_KEY_PAIRS: [i32; 1] = [KEY_ALG_X25519];

impl CryptoPolicy {
    fn admits(
        self,
        alg: i32,
        refused: &[i32],
        operation: &'static str,
    ) -> Result<(), CryptoFailure> {
        if self.fips_only && refused.contains(&alg) {
            return Err(CryptoFailure::UnsupportedAlgorithm { operation });
        }
        Ok(())
    }

    /// `HashWith`, `Hasher.NewWith`: `fipsOnly` refuses `BLAKE2b` and `BLAKE3`.
    ///
    /// # Errors
    /// `UNSUPPORTED_ALGORITHM` when the policy refuses `alg`.
    pub fn admits_hash(self, alg: i32) -> Result<(), CryptoFailure> {
        self.admits(alg, &NON_FIPS_HASHES, txt::OP_HASH_WITH)
    }

    /// `MacWith`, `MacStream.NewWith`: `fipsOnly` refuses keyed `BLAKE3`.
    ///
    /// # Errors
    /// `UNSUPPORTED_ALGORITHM` when the policy refuses `alg`.
    pub fn admits_mac(self, alg: i32) -> Result<(), CryptoFailure> {
        self.admits(alg, &NON_FIPS_MACS, txt::OP_MAC_WITH)
    }

    /// `NewKeyPairWith`: `fipsOnly` refuses X25519.
    ///
    /// # Errors
    /// `UNSUPPORTED_ALGORITHM` when the policy refuses `alg`.
    pub fn admits_key_pair(self, alg: i32) -> Result<(), CryptoFailure> {
        self.admits(alg, &NON_FIPS_KEY_PAIRS, txt::OP_NEW_KEY_PAIR_WITH)
    }
}
