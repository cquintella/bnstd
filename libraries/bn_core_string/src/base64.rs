// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The Base64 encodings of RFC 4648, the one encoder of the libraries: the
//! standard alphabet with padding (section 4), and the URL-safe one without
//! (section 5).

const STANDARD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL_SAFE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
/// Bytes and characters of one quantum.
const QUANTUM_BYTES: usize = 3;
const QUANTUM_CHARS: usize = 4;

/// Encodes `bytes` with the standard alphabet and `=` padding.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut out = encoded(bytes, STANDARD);
    while !out.len().is_multiple_of(QUANTUM_CHARS) {
        out.push('=');
    }
    out
}

/// Encodes `bytes` with the URL-safe alphabet, without padding.
#[must_use]
pub fn encode_url_unpadded(bytes: &[u8]) -> String {
    encoded(bytes, URL_SAFE)
}

/// Room for the padded text is reserved at once, so a secret leaves no copy
/// behind in a smaller buffer.
fn encoded(bytes: &[u8], alphabet: &[u8; 64]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(QUANTUM_BYTES) * QUANTUM_CHARS);
    for chunk in bytes.chunks(QUANTUM_BYTES) {
        let byte = |at: usize| chunk.get(at).copied().unwrap_or(0);
        let sextets = [
            byte(0) >> 2,
            (byte(0) & 0x03) << 4 | byte(1) >> 4,
            (byte(1) & 0x0f) << 2 | byte(2) >> 6,
            byte(2) & 0x3f,
        ];
        // One byte fills two characters, two bytes three.
        for sextet in sextets.iter().take(chunk.len() + 1) {
            out.push(char::from(alphabet[usize::from(*sextet)]));
        }
    }
    out
}
