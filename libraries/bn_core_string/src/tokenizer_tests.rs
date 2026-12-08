// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::sync::Arc;

use super::TokenizerState;
use crate::StringValue;

fn collect_all(tokenizer: &mut TokenizerState) -> Vec<String> {
    let mut items = Vec::new();
    while let Some(token) = tokenizer.next_token() {
        items.push(token.to_owned());
    }
    items
}

#[test]
fn splits_fields_and_rewinds_with_reset() {
    let mut tok = match TokenizerState::new("hello,world,bn", ",") {
        Ok(state) => state,
        Err(error) => unreachable!("tokenizer creation failed: {error:?}"),
    };
    assert_eq!(
        collect_all(&mut tok),
        vec!["hello", "world", "bn"],
        "first pass tokens"
    );
    assert_eq!(tok.next_token(), None, "exhausted stays None");

    tok.reset();
    assert_eq!(
        collect_all(&mut tok),
        vec!["hello", "world", "bn"],
        "second pass after reset"
    );
}

#[test]
fn trailing_separator_and_empty_text_match_bnstring_contract() {
    let mut trailing = match TokenizerState::new("a,b,", ",") {
        Ok(state) => state,
        Err(error) => unreachable!("trailing tokenizer failed: {error:?}"),
    };
    assert_eq!(
        collect_all(&mut trailing),
        vec!["a", "b", ""],
        "trailing separator produces one final empty token"
    );

    let mut empty = match TokenizerState::new("", ",") {
        Ok(state) => state,
        Err(error) => unreachable!("empty tokenizer failed: {error:?}"),
    };
    assert_eq!(
        collect_all(&mut empty),
        vec![""],
        "empty text produces one empty token then EOF"
    );

    let mut multi = match TokenizerState::new("a::b::::c", "::") {
        Ok(state) => state,
        Err(error) => unreachable!("multi-char sep tokenizer failed: {error:?}"),
    };
    assert_eq!(
        collect_all(&mut multi),
        vec!["a", "b", "", "c"],
        "multi-character separator handles consecutive delimiters"
    );
}

#[test]
fn empty_separator_terminates_immediately_without_infinite_loop() {
    let mut tok = match TokenizerState::new("abc", "") {
        Ok(state) => state,
        Err(error) => unreachable!("empty sep tokenizer failed: {error:?}"),
    };
    assert_eq!(
        tok.next_token(),
        None,
        "empty separator immediately returns None (EOF)"
    );
    tok.reset();
    assert_eq!(
        tok.next_token(),
        None,
        "empty separator still returns None after reset"
    );
}

#[test]
fn from_shared_shares_arc_zero_copy() {
    let value = match StringValue::new("x|y|z") {
        Ok(v) => v,
        Err(error) => unreachable!("string creation failed: {error:?}"),
    };
    let shared = value.shared_text();
    let mut tok = match TokenizerState::from_shared(Arc::clone(&shared), "|") {
        Ok(state) => state,
        Err(error) => unreachable!("shared tokenizer failed: {error:?}"),
    };
    assert_eq!(
        Arc::strong_count(&shared),
        3,
        "StringValue, local handle, and TokenizerState share one Arc<str>"
    );
    assert_eq!(collect_all(&mut tok), vec!["x", "y", "z"], "shared tokens");
}
