// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The destructors of `BNString` free their payload with the guard every
//! provider shares (`bn_provider_abi::host::destroy_arc_payload`), and have no
//! guard of their own.

#![allow(
    unsafe_code,
    reason = "counts the bytes the destructors give back to the allocator"
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::ptr;
use std::sync::{Arc, Mutex};

use bn_core_string::{ChunkSize, ChunkerState, StringValue, TokenizerState};
use bn_string::{bn_string_chunker_destroy, bn_string_string_destroy, bn_string_tokenizer_destroy};

thread_local! {
    /// Blocks this thread holds: allocated and not freed.
    static LIVE_BLOCKS: Cell<i64> = const { Cell::new(0) };
}

fn count(change: i64) {
    LIVE_BLOCKS
        .try_with(|live| live.set(live.get() + change))
        .unwrap_or_default();
}

struct Counting;

// SAFETY: every operation goes unchanged to the system allocator; the counter
// is a thread-local number that allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(1);
        // SAFETY: forwards the layout of the caller.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        count(-1);
        // SAFETY: forwards the block and layout of the caller.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn live_blocks() -> i64 {
    LIVE_BLOCKS.with(Cell::get)
}

/// `destroy` gives back every block of the payload `make` builds.
fn assert_frees_once<T>(make: impl FnOnce() -> Option<T>, destroy: extern "C" fn(*mut c_void)) {
    let before = live_blocks();
    let Some(payload) = make() else {
        unreachable!("the payload is small");
    };
    let payload: *mut c_void = Box::into_raw(Box::new(payload)).cast();
    assert!(live_blocks() > before, "the payload holds memory");
    destroy(payload);
    assert_eq!(live_blocks(), before, "blocks left, or freed twice");
}

#[test]
fn destructor_guard_frees_each_payload_once() {
    assert_frees_once(|| StringValue::new("ação").ok(), bn_string_string_destroy);
    assert_frees_once(
        || TokenizerState::new("a,b", ",").ok().map(Mutex::new),
        bn_string_tokenizer_destroy,
    );
    let chunker = || ChunkerState::new(Arc::from("ação"), ChunkSize::new(2, 1)?).ok();
    assert_frees_once(|| chunker().map(Mutex::new), bn_string_chunker_destroy);
}

#[test]
fn destructor_guard_ignores_what_is_no_payload() {
    let before = live_blocks();
    for destroy in [
        bn_string_string_destroy,
        bn_string_tokenizer_destroy,
        bn_string_chunker_destroy,
    ] {
        destroy(ptr::null_mut());
        destroy(ptr::without_provenance_mut(1));
    }
    assert_eq!(live_blocks(), before);
}

#[test]
fn destructor_guard_is_the_shared_one() {
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut read = 0;
    for entry in fs::read_dir(sources).into_iter().flatten().flatten() {
        let text = fs::read_to_string(entry.path()).unwrap_or_default();
        read += usize::from(!text.is_empty());
        assert!(
            !text.contains("catch_unwind"),
            "{} has a guard of its own",
            entry.path().display()
        );
    }
    assert!(read > 0, "no source was read");
}
