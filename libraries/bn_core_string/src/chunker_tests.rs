// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{ChunkSize, ChunkerState};
use crate::MAX_STRING_BYTES;

fn sizes(size: i32, overlap: i32) -> ChunkSize {
    ChunkSize::new(size, overlap).unwrap_or_else(|| unreachable!("valid sizes"))
}

fn chunker(text: &str, size: i32, overlap: i32) -> ChunkerState {
    ChunkerState::new(Arc::from(text), sizes(size, overlap))
        .unwrap_or_else(|error| unreachable!("{error:?}"))
}

fn pieces(text: &str, size: i32, overlap: i32) -> Vec<(usize, String)> {
    chunker(text, size, overlap)
        .map(|chunk| {
            let piece = chunk.text().unwrap_or_else(|| unreachable!()).to_owned();
            (chunk.position(), piece)
        })
        .collect()
}

fn texts(text: &str, size: i32, overlap: i32) -> Vec<String> {
    pieces(text, size, overlap)
        .into_iter()
        .map(|(_, piece)| piece)
        .collect()
}

#[test]
fn sizes_outside_the_contract_are_refused() {
    for (size, overlap) in [(0, 0), (-1, 0), (3, -1), (3, 3), (3, 4), (0, -1)] {
        assert_eq!(ChunkSize::new(size, overlap), None, "{size}, {overlap}");
    }
    assert!(ChunkSize::new(1, 0).is_some());
    assert!(ChunkSize::new(i32::MAX, i32::MAX - 1).is_some());
}

#[test]
fn a_cut_prefers_a_paragraph_then_a_sentence_then_a_space() {
    assert_eq!(texts("A. b\n\nC. d e", 10, 0), ["A. b\n\n", "C. d e"]);
    assert_eq!(texts("A. b\r\n\r\nC. d", 10, 0), ["A. b\r\n\r\n", "C. d"]);
    assert_eq!(texts("One. Two. Three.", 10, 0), ["One. Two. ", "Three."]);
    assert_eq!(
        texts("Is it? No! So… yes", 7, 0),
        ["Is it? ", "No! ", "So… yes"]
    );
    assert_eq!(texts("one two three", 9, 0), ["one two ", "three"]);
    assert_eq!(texts("abcdefgh", 3, 0), ["abc", "def", "gh"]);
}

#[test]
fn one_line_end_and_a_point_inside_a_number_are_no_end_of_their_kind() {
    assert_eq!(texts("a b\nc d e", 6, 0), ["a b\nc ", "d e"]);
    assert_eq!(texts("pi 3.14 is", 9, 0), ["pi 3.14 ", "is"]);
}

#[test]
fn a_text_that_fits_is_one_piece_and_an_empty_one_has_none() {
    assert_eq!(pieces("a. b", 4, 2), [(0, "a. b".to_owned())]);
    assert_eq!(pieces("a. b", i32::MAX, 0), [(0, "a. b".to_owned())]);
    assert_eq!(pieces("", 4, 2), []);
    assert!(!chunker("", 4, 2).has_next());
}

#[test]
fn an_overlap_repeats_whole_characters_and_moves_the_position() {
    assert_eq!(
        pieces("ação🙂é", 3, 1),
        [
            (0, "açã".to_owned()),
            (2, "ão🙂".to_owned()),
            (4, "🙂é".to_owned())
        ]
    );
}

/// The only end is inside the overlap: it would leave nothing new.
#[test]
fn an_end_inside_the_overlap_does_not_count() {
    assert_eq!(texts("a bcdefg", 4, 2), ["a bc", "bcde", "defg"]);
}

/// Every text of up to seven characters of an alphabet with each kind of end,
/// for every size: the rules of the contract hold.
#[test]
fn the_rules_hold_for_every_short_text() {
    const ALPHABET: [char; 5] = ['a', 'ç', ' ', '.', '\n'];
    let mut all = vec![String::new()];
    let mut from = 0;
    for _ in 0..7 {
        let until = all.len();
        for at in from..until {
            for c in ALPHABET {
                let longer = format!("{}{c}", all[at]);
                all.push(longer);
            }
        }
        from = until;
    }
    for text in &all {
        for size in 1..5_i32 {
            for overlap in 0..size {
                assert_rules(text, size, overlap);
            }
        }
    }
}

fn assert_rules(text: &str, size: i32, overlap: i32) {
    let label = format!("{text:?}, {size}, {overlap}");
    let found = pieces(text, size, overlap);
    let overlap = usize::try_from(overlap).unwrap_or_default();
    let limit = usize::try_from(size).unwrap_or_default();
    let mut joined = String::new();
    for (index, (position, piece)) in found.iter().enumerate() {
        let length = piece.chars().count();
        assert!((1..=limit).contains(&length), "{label}");
        let at: String = text.chars().skip(*position).take(length).collect();
        assert_eq!(&at, piece, "{label}");
        let kept = if index == 0 { 0 } else { overlap };
        assert_eq!(*position + kept, joined.chars().count(), "{label}");
        assert!(length > kept, "{label}: nothing new in {piece:?}");
        joined.extend(piece.chars().skip(kept));
    }
    assert_eq!(joined, text, "{label}");
    let fewest = sizes(size, i32::try_from(overlap).unwrap_or_default());
    let fewest = fewest.fewest_pieces(text.chars().count());
    let no_end = !text.contains([' ', '\n']);
    assert!(fewest <= found.len(), "{label}: at least {fewest}");
    assert!(
        !no_end || fewest == found.len(),
        "{label}: exactly {fewest}"
    );
}

#[test]
fn a_piece_is_taken_once_and_position_follows_it() {
    let mut state = chunker("one two", 4, 0);
    assert_eq!(state.last_position(), 0);
    let (first, same) = (state.preview(), state.preview());
    let (Some(first), Some(same)) = (first, same) else {
        unreachable!("two previews of one piece");
    };
    assert!(state.commit(&first));
    assert!(!state.commit(&same), "the cursor moved");
    assert_eq!(state.next().map(|chunk| chunk.position()), Some(4));
    assert_eq!(state.last_position(), 4);
    assert!(state.next().is_none());
    assert_eq!(state.last_position(), 4, "the end keeps the last piece");
}

#[test]
fn a_text_above_the_limit_is_refused() {
    let long = Arc::from("a".repeat(MAX_STRING_BYTES + 1));
    assert!(ChunkerState::new(long, sizes(10, 0)).is_err());
}

/// The largest text, with and without an end to cut at. A debug build takes
/// about a second; a cost that grew with the square would take hours.
#[test]
fn the_largest_text_is_cut_in_linear_time() {
    let started = Instant::now();
    for unit in ["a", "word ", "ç", "\n\n"] {
        let text = unit.repeat(MAX_STRING_BYTES / unit.len());
        let characters = text.chars().count();
        let last = chunker(&text, 1000, 200).last();
        let end =
            last.map(|chunk| chunk.position() + chunk.text().unwrap_or_default().chars().count());
        assert_eq!(end, Some(characters), "{unit:?}");
    }
    let took = started.elapsed();
    assert!(took < Duration::from_secs(60), "{took:?}");
}
