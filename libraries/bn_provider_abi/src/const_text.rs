// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Catalog texts in the constant forms an ABI needs: a NUL-terminated name
//! and a name built from two parts.

use crate::catalog::generated::provider as txt;

/// `text` followed by a NUL. `N` is `text.len() + 1`.
///
/// # Panics
///
/// At compile time, when `N` has another value.
#[must_use]
pub const fn terminated<const N: usize>(text: &str) -> [u8; N] {
    assert!(N == text.len() + 1, "{}", txt::CHECK_TEXT_LENGTH);
    joined(text, "\0")
}

/// `head` followed by `tail`. `N` is the sum of their lengths.
///
/// # Panics
///
/// At compile time, when `N` has another value.
#[must_use]
#[allow(
    clippy::indexing_slicing,
    reason = "evaluated at compile time: each index is below a checked length"
)]
pub const fn joined<const N: usize>(head: &str, tail: &str) -> [u8; N] {
    let (head, tail) = (head.as_bytes(), tail.as_bytes());
    assert!(N == head.len() + tail.len(), "{}", txt::CHECK_TEXT_LENGTH);
    let mut bytes = [0; N];
    let mut index = 0;
    while index < N {
        bytes[index] = if index < head.len() {
            head[index]
        } else {
            tail[index - head.len()]
        };
        index += 1;
    }
    bytes
}

/// A constant text as a constant `&CStr`. A text with a NUL inside does not
/// compile.
#[macro_export]
macro_rules! c_text {
    ($text:expr) => {{
        const TEXT: &str = $text;
        const BYTES: [u8; TEXT.len() + 1] = $crate::const_text::terminated(TEXT);
        const NAME: &::std::ffi::CStr = match ::std::ffi::CStr::from_bytes_with_nul(&BYTES) {
            Ok(name) => name,
            Err(_) => unreachable!(),
        };
        NAME
    }};
}

/// Two constant texts as one constant `&str`.
#[macro_export]
macro_rules! joined_text {
    ($head:expr, $tail:expr) => {{
        const HEAD: &str = $head;
        const TAIL: &str = $tail;
        const BYTES: [u8; HEAD.len() + TAIL.len()] = $crate::const_text::joined(HEAD, TAIL);
        const TEXT: &str = match ::std::str::from_utf8(&BYTES) {
            Ok(text) => text,
            Err(_) => unreachable!(),
        };
        TEXT
    }};
}

#[cfg(test)]
mod tests {
    #[test]
    fn constant_texts_keep_every_byte() {
        assert_eq!(c_text!("BN\u{e9}").to_bytes_with_nul(), b"BN\xc3\xa9\0");
        assert_eq!(c_text!("").to_bytes_with_nul(), b"\0");
        assert_eq!(joined_text!("a.", "b"), "a.b");
        assert_eq!(joined_text!("", ""), "");
    }
}
