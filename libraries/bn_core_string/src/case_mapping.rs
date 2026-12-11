// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Unicode default case mapping shared by every `BNString` case operation
//! (`ToLower`/`ToUpper`, module functions and `String` methods).

use crate::string_value::{MAX_STRING_BYTES, StringLimitError, check_byte_limit};

/// Direction of a Unicode default case mapping (not locale-tailored).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaseMapping {
    /// `ToLower`: `str::to_lowercase`, including the contextual final sigma.
    Lower,
    /// `ToUpper`: `str::to_uppercase`.
    Upper,
}

/// A mapped text with the metadata measured while sizing it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappedText {
    /// The mapped UTF-8 text, at most [`MAX_STRING_BYTES`] bytes.
    pub text: String,
    /// Count of Unicode scalar values in `text`.
    pub scalar_len: usize,
    /// `true` when `text` is ASCII.
    pub is_ascii: bool,
}

/// GREEK CAPITAL LETTER SIGMA, the one scalar whose lowercase depends on context.
const CAPITAL_SIGMA: char = '\u{3A3}';
/// GREEK SMALL LETTER SIGMA.
const SMALL_SIGMA: char = '\u{3C3}';
/// GREEK SMALL LETTER FINAL SIGMA.
const FINAL_SIGMA: char = '\u{3C2}';

/// What the sizing pass learns before any output is allocated.
struct MappedSize {
    bytes: usize,
    scalars: usize,
    is_ascii: bool,
}

impl CaseMapping {
    /// `true` when this mapping changes the ASCII byte `byte`.
    const fn changes_ascii(self, byte: u8) -> bool {
        match self {
            Self::Lower => byte.is_ascii_uppercase(),
            Self::Upper => byte.is_ascii_lowercase(),
        }
    }

    /// `true` when this mapping leaves `text` unchanged. Exact for ASCII;
    /// for other text it is `false` so the caller maps it.
    #[must_use]
    pub fn leaves_unchanged(self, text: &str, is_ascii: bool) -> bool {
        is_ascii && !text.bytes().any(|byte| self.changes_ascii(byte))
    }

    /// Maps `text`, sizing the result before allocating it so no request
    /// exceeds [`MAX_STRING_BYTES`].
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if the mapped text would exceed
    /// [`MAX_STRING_BYTES`].
    pub fn apply(self, text: &str, is_ascii: bool) -> Result<MappedText, StringLimitError> {
        if is_ascii {
            // ASCII maps byte for byte: same length, same scalar count.
            check_byte_limit(text.len())?;
            let mapped = match self {
                Self::Lower => text.to_ascii_lowercase(),
                Self::Upper => text.to_ascii_uppercase(),
            };
            return Ok(MappedText {
                text: mapped,
                scalar_len: text.len(),
                is_ascii: true,
            });
        }
        let size = self.measure(text)?;
        // Built at its measured size: no capacity growth past MAX_STRING_BYTES.
        let mut mapped = String::with_capacity(size.bytes);
        for (index, ch) in text.char_indices() {
            match self {
                Self::Upper => mapped.extend(ch.to_uppercase()),
                Self::Lower if ch == CAPITAL_SIGMA => mapped.push(final_sigma(text, index)),
                Self::Lower => mapped.extend(ch.to_lowercase()),
            }
        }
        check_byte_limit(mapped.len())?;
        Ok(MappedText {
            text: mapped,
            scalar_len: size.scalars,
            is_ascii: size.is_ascii,
        })
    }

    /// One pass over `text`: byte length, scalar count and ASCII flag of the
    /// mapped text, stopping as soon as the byte length passes the limit.
    fn measure(self, text: &str) -> Result<MappedSize, StringLimitError> {
        let mut size = MappedSize {
            bytes: 0,
            scalars: 0,
            is_ascii: true,
        };
        for ch in text.chars() {
            match self {
                Self::Lower => ch.to_lowercase().try_for_each(|mapped| size.add(mapped)),
                Self::Upper => ch.to_uppercase().try_for_each(|mapped| size.add(mapped)),
            }?;
        }
        Ok(size)
    }
}

impl MappedSize {
    fn add(&mut self, mapped: char) -> Result<(), StringLimitError> {
        self.bytes = self
            .bytes
            .checked_add(mapped.len_utf8())
            .ok_or(StringLimitError {
                requested: usize::MAX,
                max: MAX_STRING_BYTES,
            })?;
        check_byte_limit(self.bytes)?;
        self.scalars += 1;
        self.is_ascii &= mapped.is_ascii();
        Ok(())
    }
}

/// Lowercase of the capital sigma at byte `index` of `text`, by the Unicode
/// `Final_Sigma` condition: a cased letter before it and none after it, skipping
/// case-ignorable scalars on both sides. Same result as `str::to_lowercase`.
fn final_sigma(text: &str, index: usize) -> char {
    let before = text.get(..index).unwrap_or_default().chars().rev();
    let after = text
        .get(index + CAPITAL_SIGMA.len_utf8()..)
        .unwrap_or_default()
        .chars();
    if first_significant_is_cased(before) && !first_significant_is_cased(after) {
        FINAL_SIGMA
    } else {
        SMALL_SIGMA
    }
}

/// `true` when the first scalar of `scalars` that is not case-ignorable is
/// cased. Every capital sigma is cased, so a scan stops at the next one.
fn first_significant_is_cased(scalars: impl Iterator<Item = char>) -> bool {
    for ch in scalars {
        if is_cased(ch) {
            return true;
        }
        if !is_case_ignorable(ch) {
            return false;
        }
    }
    false
}

/// Unicode Cased: Lowercase, Uppercase, or a titlecase letter (one whose
/// lowercase and uppercase both differ from it).
fn is_cased(ch: char) -> bool {
    ch.is_lowercase()
        || ch.is_uppercase()
        || (!ch.to_lowercase().eq(std::iter::once(ch))
            && !ch.to_uppercase().eq(std::iter::once(ch)))
}

/// Unicode `Case_Ignorable` for a scalar that is not cased, read from the
/// standard library's own `Final_Sigma` rule: after `A`, a capital sigma at the
/// end lowercases to the final form only when `ch` is skipped.
fn is_case_ignorable(ch: char) -> bool {
    let mut probe = String::with_capacity(PROBE_CAPACITY);
    probe.push('A');
    probe.push(ch);
    probe.push(CAPITAL_SIGMA);
    probe.to_lowercase().ends_with(FINAL_SIGMA)
}

/// `A`, one scalar and a capital sigma: at most 1 + 4 + 2 bytes.
const PROBE_CAPACITY: usize = 7;
