// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Pure, safe Rust core for `BNString`: immutable string operations, linear
//! tokenization, pieces of a text that overlap, and strict decimal literal parsing (`ToNumber`).
//!
//! This crate intentionally has zero dependencies on `basicnext` so it can be
//! audited and tested independently of any FFI or runtime layer.

#![forbid(unsafe_code)]

pub mod base64;
mod case_mapping;
mod chunker;
mod number_parse;
mod string_value;
mod tokenizer;

pub use case_mapping::{CaseMapping, MappedText};
pub use chunker::{Chunk, ChunkSize, ChunkerState};
pub use number_parse::{ParsedNumber, parse_number};
pub use string_value::{MAX_STRING_BYTES, StringLimitError, StringValue};
pub use tokenizer::{TokenPreview, TokenizerState};

/// Returns the longest UTF-8 prefix no longer than `max_bytes`.
#[must_use]
pub fn bounded_utf8_prefix(text: &str, max_bytes: usize) -> &str {
    let mut end = text.len().min(max_bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or("")
}
