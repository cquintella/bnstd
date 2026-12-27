// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A `Chunker` refuses sizes and handles outside the contract, and keeps the
//! piece whose text the host refuses.

use std::sync::{Arc, Mutex, PoisonError};

use bn_core_string::{Chunk, ChunkSize, ChunkerState};

use super::super::{bn_string_chunker_native_next, bn_string_chunker_new};
use super::*;

extern "C" fn resolve_chunker(host: *mut c_void, handle: u64, _: *const c_char) -> *mut c_void {
    if handle == 1 { host } else { ptr::null_mut() }
}

fn two_words() -> Mutex<ChunkerState> {
    ChunkSize::new(4, 0)
        .and_then(|sizes| ChunkerState::new(Arc::from("one two"), sizes).ok())
        .map_or_else(|| unreachable!(), Mutex::new)
}

#[test]
fn a_refused_text_keeps_the_piece_and_the_position() {
    let mut state = two_words();
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_chunker;
    host.string_new = super::tokenizer::exhausted_string_new;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();
    for _ in 0..2 {
        let mut out = ptr::without_provenance_mut::<c_char>(8);
        assert_eq!(
            bn_string_chunker_native_next(&raw const ctx, 1, &raw mut out),
            BN_STOP
        );
        assert!(out.is_null());
        assert_eq!(bn_string_chunker_native_has_next(&raw const ctx, 1), Ok(1));
        assert_eq!(bn_string_chunker_position(&raw const ctx, 1), Ok(0));
    }
    let state = state.get_mut().unwrap_or_else(PoisonError::into_inner);
    let first = state.next();
    assert_eq!(first.as_ref().and_then(Chunk::text), Some("one "));
}

#[test]
fn a_null_context_and_a_dead_handle_stop() {
    let mut state = two_words();
    let mut host = minimal_host_table();
    host.arc_resolve = resolve_chunker;
    let mut report = empty_report();
    let mut ctx = make_ctx(&raw const host, &raw mut report);
    ctx.host_context = (&raw mut state).cast::<c_void>();
    for (ctx, handle) in [(ptr::null(), 1), (&raw const ctx, 99)] {
        let mut out = ptr::without_provenance_mut::<c_char>(8);
        assert_eq!(bn_string_chunker_native_has_next(ctx, handle), Err(BN_STOP));
        assert_eq!(bn_string_chunker_position(ctx, handle), Err(BN_STOP));
        assert_eq!(
            bn_string_chunker_native_next(ctx, handle, &raw mut out),
            BN_STOP
        );
        assert!(out.is_null());
    }
}

#[test]
fn sizes_the_module_never_sends_stop() {
    let host = minimal_host_table();
    let mut report = empty_report();
    let ctx = make_ctx(&raw const host, &raw mut report);
    for (size, overlap) in [(0, 0), (-1, 0), (3, -1), (3, 3)] {
        let mut out = 7_u64;
        assert_eq!(
            bn_string_chunker_new(&raw const ctx, ptr::null(), size, overlap, &raw mut out),
            BN_STOP
        );
        assert_eq!(out, 0, "{size}, {overlap}");
    }
}
