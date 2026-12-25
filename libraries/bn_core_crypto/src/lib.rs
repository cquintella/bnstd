// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNCrypto` domain core: the cryptographic operations, encodings, policy
//! and failures of the library, with no host, ARC or C ABI code. The
//! `bn_crypto` provider turns these into the `BNCrypto.binding` exports.

// Carried over from the former bn_crypto crate root, which held this code.
#![allow(
    clippy::single_match_else,
    clippy::cast_precision_loss,
    clippy::missing_panics_doc,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    clippy::allow_attributes_without_reason,
    clippy::let_underscore_must_use,
    clippy::string_slice,
    clippy::expect_used,
    clippy::panic,
    reason = "DEC-55 tier 3"
)]

pub mod catalog;
pub mod codes {
    include!(concat!(env!("OUT_DIR"), "/module_constants.rs"));
}

pub mod crypto;
pub mod crypto_asymmetric;
pub mod crypto_csprng;
pub mod crypto_encoding;
pub mod crypto_envelope;
pub mod crypto_error;
pub mod crypto_file;
pub mod crypto_hash;
pub mod crypto_mac;
pub mod crypto_password;
pub mod crypto_policy;
pub mod crypto_secret;
pub mod crypto_sign;
pub mod locked_memory;

pub use crypto::*;
pub use crypto_error::CryptoFailure;
pub use crypto_policy::CryptoPolicy;
