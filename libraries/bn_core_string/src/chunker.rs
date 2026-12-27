// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Cuts a text into pieces that overlap, at the end of a paragraph, a sentence
//! or a word when there is one.

use std::ops::Range;
use std::sync::Arc;

use crate::string_value::{StringLimitError, check_byte_limit, is_trimmed};

/// The characters that end a sentence when white space follows them.
const SENTENCE_ENDS: [char; 4] = ['.', '!', '?', '…'];

/// The sizes of the pieces: `overlap` is always less than `size`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkSize {
    size: usize,
    overlap: usize,
}

impl ChunkSize {
    /// `None` when `size < 1`, `overlap < 0` or `overlap >= size`.
    #[must_use]
    pub fn new(size: i32, overlap: i32) -> Option<Self> {
        let size = usize::try_from(size).ok()?;
        let overlap = usize::try_from(overlap).ok()?;
        (overlap < size).then_some(Self { size, overlap })
    }

    /// The characters each piece after the first repeats.
    #[must_use]
    pub const fn overlap(self) -> usize {
        self.overlap
    }

    /// The fewest pieces a text of `characters` can have: each one full.
    #[must_use]
    pub const fn fewest_pieces(self, characters: usize) -> usize {
        if characters <= self.size {
            return if characters == 0 { 0 } else { 1 };
        }
        (characters - self.overlap).div_ceil(self.size - self.overlap)
    }
}

/// Where a piece begins, in bytes and in characters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Start {
    byte: usize,
    scalar: usize,
}

/// Cursor over the pieces of a shared text.
#[derive(Clone, Debug)]
pub struct ChunkerState {
    text: Arc<str>,
    sizes: ChunkSize,
    next: Option<Start>,
    last: Start,
}

/// A piece inspected without advancing the cursor.
#[derive(Clone, Debug)]
pub struct Chunk {
    text: Arc<str>,
    range: Range<usize>,
    start: Start,
    next: Option<Start>,
}

impl Chunk {
    /// The characters of the piece.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.get(self.range.clone())
    }

    /// The index, in characters, of the first character of the piece.
    #[must_use]
    pub const fn position(&self) -> usize {
        self.start.scalar
    }
}

/// Where a piece may end, the preferred kind first.
#[derive(Clone, Copy)]
enum End {
    Paragraph,
    Sentence,
    Space,
}

/// What the characters read so far say about the next one.
#[derive(Default)]
struct Reader {
    after_sentence: bool,
    line_ended: bool,
}

impl Reader {
    /// Reads `c` and says which kind of end follows it, if any.
    fn read(&mut self, c: char) -> Option<End> {
        let end = if c == '\n' && self.line_ended {
            Some(End::Paragraph)
        } else if is_trimmed(c) && self.after_sentence {
            Some(End::Sentence)
        } else {
            is_trimmed(c).then_some(End::Space)
        };
        self.after_sentence = SENTENCE_ENDS.contains(&c);
        self.line_ended = c == '\n' || (c == '\r' && self.line_ended);
        end
    }
}

impl ChunkerState {
    /// Shares `text`, without a copy of its bytes.
    ///
    /// # Errors
    ///
    /// Returns [`StringLimitError`] if `text` exceeds
    /// [`crate::MAX_STRING_BYTES`].
    pub fn new(text: Arc<str>, sizes: ChunkSize) -> Result<Self, StringLimitError> {
        check_byte_limit(text.len())?;
        let next = (!text.is_empty()).then(Start::default);
        Ok(Self {
            text,
            sizes,
            next,
            last: Start::default(),
        })
    }

    /// Whether a piece is left, so that [`Self::preview`] yields one.
    #[must_use]
    pub const fn has_next(&self) -> bool {
        self.next.is_some()
    }

    /// The index, in characters, of the first character of the last piece taken.
    #[must_use]
    pub const fn last_position(&self) -> usize {
        self.last.scalar
    }

    /// Inspects the next piece without changing the cursor.
    #[must_use]
    pub fn preview(&self) -> Option<Chunk> {
        let start = self.next?;
        let tail = self.text.get(start.byte..)?;
        let length = self.cut(tail);
        let piece = tail.get(..length.byte)?;
        let next = (length.byte < tail.len()).then(|| {
            let kept: usize = piece
                .chars()
                .rev()
                .take(self.sizes.overlap)
                .map(char::len_utf8)
                .sum();
            Start {
                byte: start.byte + length.byte - kept,
                scalar: start.scalar + length.scalar - self.sizes.overlap,
            }
        });
        Some(Chunk {
            text: Arc::clone(&self.text),
            range: start.byte..start.byte + length.byte,
            start,
            next,
        })
    }

    /// The length of the piece at the beginning of `tail`. Only an end past the
    /// overlap counts, so every piece moves the cursor.
    fn cut(&self, tail: &str) -> Start {
        // The last end of each kind, in the order of `End`.
        let mut ends = [None; 3];
        let mut reader = Reader::default();
        let mut length = Start::default();
        for c in tail.chars().take(self.sizes.size) {
            length.byte += c.len_utf8();
            length.scalar += 1;
            if let Some(end) = reader.read(c)
                && length.scalar > self.sizes.overlap
                && let Some(last) = ends.get_mut(end as usize)
            {
                *last = Some(length);
            }
        }
        if length.byte == tail.len() {
            return length;
        }
        ends.into_iter().flatten().next().unwrap_or(length)
    }

    /// Takes a piece, only if no other was taken since it was inspected.
    pub fn commit(&mut self, chunk: &Chunk) -> bool {
        if self.next != Some(chunk.start) {
            return false;
        }
        self.last = chunk.start;
        self.next = chunk.next;
        true
    }
}

impl Iterator for ChunkerState {
    type Item = Chunk;

    fn next(&mut self) -> Option<Chunk> {
        let chunk = self.preview()?;
        self.commit(&chunk).then_some(chunk)
    }
}

#[cfg(test)]
#[path = "chunker_tests.rs"]
mod tests;
