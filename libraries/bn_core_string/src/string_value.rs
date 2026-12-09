// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Immutable UTF-8 string value with cached Unicode scalar length, ASCII fast
//! paths, and bounded allocation checks.

use std::sync::Arc;

use crate::number_parse::{ParsedNumber, parse_number};

/// Maximum UTF-8 byte length accepted for a `BNString` value, matching
/// `bn_abi::HOST_STRING_MAX_BYTES` (16 MiB).
pub const MAX_STRING_BYTES: usize = 16 * 1024 * 1024;

/// Failure returned when constructing or transforming a string would exceed
/// [`MAX_STRING_BYTES`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StringLimitError {
    /// Requested byte length (saturated to `usize::MAX` on arithmetic overflow).
    pub requested: usize,
    /// Maximum permitted byte length.
    pub max: usize,
}

/// Checks that `byte_len` fits within [`MAX_STRING_BYTES`].
pub(crate) const fn check_byte_limit(byte_len: usize) -> Result<(), StringLimitError> {
    if byte_len > MAX_STRING_BYTES {
        return Err(StringLimitError {
            requested: byte_len,
            max: MAX_STRING_BYTES,
        });
    }
    Ok(())
}

/// Immutable payload backing `BNString.String`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StringValue {
    text: Arc<str>,
    scalar_len: usize,
    is_ascii: bool,
}

impl StringValue {
    /// Builds a `StringValue` from a borrowed UTF-8 slice, rejecting inputs
    /// larger than [`MAX_STRING_BYTES`].
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if `text.len() > MAX_STRING_BYTES`.
    pub fn new(text: &str) -> Result<Self, StringLimitError> {
        check_byte_limit(text.len())?;
        Ok(Self::from_checked_arc(Arc::from(text)))
    }

    /// Builds a `StringValue` from an owned `String`, rejecting inputs larger
    /// than [`MAX_STRING_BYTES`].
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if `text.len() > MAX_STRING_BYTES`.
    pub fn from_owned(text: String) -> Result<Self, StringLimitError> {
        check_byte_limit(text.len())?;
        Ok(Self::from_checked_arc(Arc::from(text)))
    }

    /// Builds a `StringValue` from a pre-validated `Arc<str>` with known
    /// `scalar_len` and `is_ascii` flags, avoiding redundant rescans.
    const fn from_parts(text: Arc<str>, scalar_len: usize, is_ascii: bool) -> Self {
        Self {
            text,
            scalar_len,
            is_ascii,
        }
    }

    fn from_checked_arc(text: Arc<str>) -> Self {
        let is_ascii = text.is_ascii();
        let scalar_len = if is_ascii {
            text.len()
        } else {
            text.chars().count()
        };
        Self::from_parts(text, scalar_len, is_ascii)
    }

    /// Borrows the underlying UTF-8 text (embedded U+0000 preserved).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Returns a cheap O(1) shared reference to the underlying text for
    /// zero-copy tokenization.
    #[must_use]
    pub fn shared_text(&self) -> Arc<str> {
        Arc::clone(&self.text)
    }

    /// Number of Unicode scalar values (`INTEGER` / `INT32`).
    ///
    /// Because `scalar_len <= byte_len <= MAX_STRING_BYTES (16 MiB) << i32::MAX`,
    /// the conversion never truncates.
    #[must_use]
    pub fn scalar_len(&self) -> i32 {
        i32::try_from(self.scalar_len).unwrap_or(i32::MAX)
    }

    /// Returns `true` when the string has zero Unicode scalar values (`""`).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.scalar_len == 0
    }

    /// Unicode lowercase (`str::to_lowercase`), checking the expanded UTF-8
    /// byte length against [`MAX_STRING_BYTES`] incrementally in one pass.
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if Unicode expansion exceeds
    /// [`MAX_STRING_BYTES`].
    pub fn low_caps(&self) -> Result<Self, StringLimitError> {
        if self.is_ascii {
            if !self.text.bytes().any(|byte| byte.is_ascii_uppercase()) {
                return Ok(self.clone());
            }
            check_byte_limit(self.text.len())?;
            return Ok(Self::from_parts(
                Arc::from(self.text.to_ascii_lowercase()),
                self.scalar_len,
                true,
            ));
        }
        let mut total_bytes: usize = 0;
        let mut scalar_len: usize = 0;
        let mut is_ascii = true;
        for ch in self.text.chars() {
            for mapped in ch.to_lowercase() {
                total_bytes =
                    total_bytes
                        .checked_add(mapped.len_utf8())
                        .ok_or(StringLimitError {
                            requested: usize::MAX,
                            max: MAX_STRING_BYTES,
                        })?;
                check_byte_limit(total_bytes)?;
                scalar_len += 1;
                is_ascii &= mapped.is_ascii();
            }
        }
        let lowered = self.text.to_lowercase();
        check_byte_limit(lowered.len())?;
        Ok(Self::from_parts(Arc::from(lowered), scalar_len, is_ascii))
    }

    /// Unicode uppercase (`str::to_uppercase`), checking the expanded UTF-8
    /// byte length against [`MAX_STRING_BYTES`] incrementally in one pass.
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if Unicode expansion exceeds
    /// [`MAX_STRING_BYTES`].
    pub fn hi_caps(&self) -> Result<Self, StringLimitError> {
        if self.is_ascii {
            if !self.text.bytes().any(|byte| byte.is_ascii_lowercase()) {
                return Ok(self.clone());
            }
            check_byte_limit(self.text.len())?;
            return Ok(Self::from_parts(
                Arc::from(self.text.to_ascii_uppercase()),
                self.scalar_len,
                true,
            ));
        }
        let mut out = String::with_capacity(self.text.len());
        let mut scalar_len: usize = 0;
        let mut is_ascii = true;
        for ch in self.text.chars() {
            for mapped in ch.to_uppercase() {
                let next_len =
                    out.len()
                        .checked_add(mapped.len_utf8())
                        .ok_or(StringLimitError {
                            requested: usize::MAX,
                            max: MAX_STRING_BYTES,
                        })?;
                check_byte_limit(next_len)?;
                out.push(mapped);
                scalar_len += 1;
                is_ascii &= mapped.is_ascii();
            }
        }
        Ok(Self::from_parts(Arc::from(out), scalar_len, is_ascii))
    }

    /// One Unicode scalar at 0-based `index`, or `None` if out of bounds.
    #[must_use]
    pub fn char_at(&self, index: i32) -> Option<char> {
        let position = usize::try_from(index).ok()?;
        if position >= self.scalar_len {
            return None;
        }
        if self.is_ascii {
            let byte = *self.text.as_bytes().get(position)?;
            return Some(char::from(byte));
        }
        self.text.chars().nth(position)
    }

    /// Concatenates `other` onto this string, checking [`MAX_STRING_BYTES`]
    /// before allocating and updating cached metadata without rescanning `self`.
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if the combined byte length exceeds
    /// [`MAX_STRING_BYTES`].
    pub fn concat(&self, other: &str) -> Result<Self, StringLimitError> {
        let total = self
            .text
            .len()
            .checked_add(other.len())
            .ok_or(StringLimitError {
                requested: usize::MAX,
                max: MAX_STRING_BYTES,
            })?;
        check_byte_limit(total)?;
        if other.is_empty() {
            return Ok(self.clone());
        }
        let other_is_ascii = other.is_ascii();
        let other_scalars = if other_is_ascii {
            other.len()
        } else {
            other.chars().count()
        };
        let mut combined = String::with_capacity(total);
        combined.push_str(&self.text);
        combined.push_str(other);
        Ok(Self::from_parts(
            Arc::from(combined),
            self.scalar_len + other_scalars,
            self.is_ascii && other_is_ascii,
        ))
    }

    /// Substring membership test (`""` is always contained).
    #[must_use]
    pub fn contains(&self, needle: &str) -> bool {
        self.text.contains(needle)
    }

    /// First 0-based Unicode scalar index of `needle` (`""` → `Some(0)`), or
    /// `None` if absent.
    #[must_use]
    pub fn index_of(&self, needle: &str) -> Option<i32> {
        if needle.is_empty() {
            return Some(0);
        }
        let byte_index = self.text.find(needle)?;
        let scalar_index = if self.is_ascii {
            byte_index
        } else {
            self.text.get(..byte_index)?.chars().count()
        };
        i32::try_from(scalar_index).ok()
    }

    /// Strips leading and trailing ASCII space/tab/LF/CR (codes 32, 9, 10, 13)
    /// as specified in `bnstring.md`, updating `scalar_len` in O(1) since every
    /// stripped byte is a single ASCII scalar.
    #[must_use]
    pub fn trim_ascii(&self) -> Self {
        let trimmed = self
            .text
            .trim_matches(|ch| matches!(ch, ' ' | '\t' | '\n' | '\r'));
        if trimmed.len() == self.text.len() {
            return self.clone();
        }
        let removed_ascii = self.text.len().saturating_sub(trimmed.len());
        let scalar_len = self.scalar_len.saturating_sub(removed_ascii);
        let is_ascii = self.is_ascii || trimmed.is_ascii();
        Self::from_parts(Arc::from(trimmed), scalar_len, is_ascii)
    }

    /// Strict decimal numeric literal parse (`ToNumber`).
    #[must_use]
    pub fn to_number(&self) -> ParsedNumber {
        parse_number(&self.text)
    }
}

#[cfg(test)]
#[path = "string_value_tests.rs"]
mod tests;
