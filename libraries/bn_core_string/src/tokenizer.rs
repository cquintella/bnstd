// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Linear-time separator tokenizer over an immutable shared string buffer.

use std::ops::Range;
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

/// A token inspected without advancing the cursor. Its shared text remains
/// alive while a host callback runs outside the tokenizer lock.
#[derive(Clone, Debug)]
pub struct TokenPreview {
    text: Arc<str>,
    range: Range<usize>,
    start_pos: usize,
    start_done: bool,
    next_pos: usize,
    next_done: bool,
}

impl TokenPreview {
    /// The selected token, including an empty trailing field.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.get(self.range.clone())
    }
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

    /// Whether a field is left, so that [`Self::preview`] yields one.
    #[must_use]
    pub const fn has_next(&self) -> bool {
        !self.done
    }

    /// Inspects the next field without changing cursor state.
    #[must_use]
    pub fn preview(&self) -> Option<TokenPreview> {
        if !self.has_next() {
            return None;
        }
        let tail = self.text.get(self.byte_pos..)?;
        let (end, next_pos, next_done) = if tail.is_empty() {
            (self.byte_pos, self.byte_pos, true)
        } else if let Some(relative) = tail.find(self.sep.as_ref()) {
            let end = self.byte_pos.checked_add(relative)?;
            let next_pos = end.checked_add(self.sep.len())?;
            (end, next_pos, false)
        } else {
            (self.text.len(), self.text.len(), true)
        };
        Some(TokenPreview {
            text: Arc::clone(&self.text),
            range: self.byte_pos..end,
            start_pos: self.byte_pos,
            start_done: self.done,
            next_pos,
            next_done,
        })
    }

    /// Commits a preview only if Reset or another advance has not changed
    /// the cursor in the meantime.
    pub fn commit(&mut self, preview: &TokenPreview) -> bool {
        if self.byte_pos != preview.start_pos || self.done != preview.start_done {
            return false;
        }
        self.byte_pos = preview.next_pos;
        self.done = preview.next_done;
        true
    }

    /// Returns the next token slice, or `None` once exhausted (`EOF`).
    ///
    /// A trailing separator produces one final empty field `""` before `None`,
    /// and an empty input text produces one `""` before `None`, matching the
    /// `BNString.Tokenizer` contract.
    pub fn next_token(&mut self) -> Option<&str> {
        let preview = self.preview()?;
        let range = preview.range.clone();
        if !self.commit(&preview) {
            return None;
        }
        self.text.get(range)
    }
}

#[cfg(test)]
#[path = "tokenizer_tests.rs"]
mod tests;
