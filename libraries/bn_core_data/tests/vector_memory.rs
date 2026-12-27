// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What 100,000 vectors of 768 take: `FLOAT32` values and little more
//! (`bndata.md`, "Vector columns"). A counting global allocator measures it.

#![allow(unsafe_code, reason = "counts the bytes the table holds")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use bn_core_data::{DataFrameResource, add_vector_column};

const ROWS: usize = 100_000;
const SIZE: i32 = 768;
/// The values alone, at 4 bytes each.
const VALUE_BYTES: usize = 307_200_000;

/// Bytes allocated and not freed, and the most there were.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: every operation goes unchanged to the system allocator; the counters
// are atomic numbers that allocate nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(live, Ordering::Relaxed);
        // SAFETY: forwards the layout of the caller.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: forwards the block and layout of the caller.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn vectors_take_little_more_than_their_values() {
    let limit = VALUE_BYTES / 10 * 11;
    let mut frame = DataFrameResource {
        columns: Vec::new(),
    };
    let before = LIVE.load(Ordering::Relaxed);
    let values = std::iter::repeat_n(0.5, VALUE_BYTES / 4);
    let added = add_vector_column(&mut frame, "v", values, SIZE);
    assert_eq!(added, Ok(()));
    let held = LIVE.load(Ordering::Relaxed) - before;
    let peak = PEAK.load(Ordering::Relaxed) - before;
    assert_eq!(frame.columns[0].values.len(), ROWS);
    assert!(held >= VALUE_BYTES, "the values are held: {held}");
    assert!(
        peak <= limit,
        "{peak} bytes at most, {held} held; limit {limit}"
    );
    drop(frame);
    assert!(
        LIVE.load(Ordering::Relaxed) <= before + VALUE_BYTES / 100,
        "freed"
    );
}
