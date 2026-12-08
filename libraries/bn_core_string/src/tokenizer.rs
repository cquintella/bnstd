// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Linear-time separator tokenizer over an immutable shared string buffer.

use std::sync::Arc;

use crate::string_value::{StringLimitError, check_byte_limit};

/// Stateful cursor over separator-delimited fields in a UTF-8 string.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TokenizerState {
    text: Arc<str>,
    sep: Box<str>,
    byte_pos: usize,
    done: bool,
}

impl TokenizerState {
    /// Creates a tokenizer copying `text` and `sep`. An empty `sep` marks the
    /// iterator finished immediately (fail-closed, no infinite loop).
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if `text` or `sep` exceeds
    /// [`crate::MAX_STRING_BYTES`].
    pub fn new(text: &str, sep: &str) -> Result<Self, StringLimitError> {
        check_byte_limit(text.len())?;
        check_byte_limit(sep.len())?;
        Ok(Self {
            text: Arc::from(text),
            sep: Box::from(sep),
            byte_pos: 0,
            done: sep.is_empty(),
        })
    }

    /// Builds a tokenizer from host-allocated strings without rejecting inputs
    /// larger than [`crate::MAX_STRING_BYTES`]; an empty `sep` still finishes
    /// immediately (fail-closed).
    #[must_use]
    pub fn from_host_unbounded(text: &str, sep: &str) -> Self {
        Self {
            text: Arc::from(text),
            sep: Box::from(sep),
            byte_pos: 0,
            done: sep.is_empty(),
        }
    }

    /// Creates a tokenizer sharing `text` in O(1) without copying its bytes.
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if `text` or `sep` exceeds
    /// [`crate::MAX_STRING_BYTES`].
    pub fn from_shared(text: Arc<str>, sep: &str) -> Result<Self, StringLimitError> {
        check_byte_limit(text.len())?;
        check_byte_limit(sep.len())?;
        Ok(Self {
            text,
            sep: Box::from(sep),
            byte_pos: 0,
            done: sep.is_empty(),
        })
    }

    /// Rewinds the tokenizer to the start of the text.
    pub fn reset(&mut self) {
        self.byte_pos = 0;
        self.done = self.sep.is_empty();
    }

    /// Returns the next token slice, or `None` once exhausted (`EOF`).
    ///
    /// A trailing separator produces one final empty field `""` before `None`,
    /// and an empty input text produces one `""` before `None`, matching the
    /// `BNString.Tokenizer` contract.
    pub fn next_token(&mut self) -> Option<&str> {
        if self.done {
            return None;
        }
        if self.sep.is_empty() {
            self.done = true;
            return None;
        }
        let Some(tail) = self.text.get(self.byte_pos..) else {
            self.done = true;
            return None;
        };
        if tail.is_empty() {
            self.done = true;
            return Some("");
        }
        if let Some(rel) = tail.find(self.sep.as_ref()) {
            let token = tail.get(..rel)?;
            self.byte_pos = self
                .byte_pos
                .saturating_add(rel)
                .saturating_add(self.sep.len());
            return Some(token);
        }
        self.done = true;
        Some(tail)
    }
}

#[cfg(test)]
#[path = "tokenizer_tests.rs"]
mod tests;
