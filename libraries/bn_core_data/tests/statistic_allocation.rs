// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! A refused working copy becomes a named Data error and permits a retry.

#![allow(unsafe_code, reason = "refuses one real allocation on the test thread")]
#![allow(
    clippy::expect_used,
    reason = "asserts the result of the tested operations"
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ptr;

use bn_core_data::{
    DataFailure, DataFrameColumn, DataFrameResource, ScalarType, codes, dataframe_reduce_column,
    zscore_column,
};

const COLUMN: &str = "Price";
const ROWS: u16 = 257;

thread_local! {
    static REFUSE: Cell<Option<usize>> = const { Cell::new(None) };
}

struct CopyAllocator;

// SAFETY: requests are forwarded unchanged, or refused with a null pointer.
// The thread-local cell needs no allocation and isolates parallel tests.
unsafe impl GlobalAlloc for CopyAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let copy = Layout::array::<f64>(usize::from(ROWS)).ok();
        if Some(layout) == copy
            && REFUSE
                .try_with(|remaining| match remaining.get() {
                    Some(1) => {
                        remaining.set(Some(0));
                        true
                    }
                    Some(n) if n > 1 => {
                        remaining.set(Some(n - 1));
                        false
                    }
                    _ => false,
                })
                .unwrap_or(false)
        {
            return ptr::null_mut();
        }
        // SAFETY: forwards the caller's layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: forwards the caller's live allocation and layout.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CopyAllocator = CopyAllocator;

fn frame() -> DataFrameResource<f64> {
    DataFrameResource {
        columns: vec![DataFrameColumn {
            name: COLUMN.to_owned(),
            vector_size: None,
            scalar_type: Some(ScalarType::Float),
            values: (0..ROWS).map(f64::from).collect(),
        }],
    }
}

fn refuse_copy<T: std::fmt::Debug>(
    copy: usize,
    operation: impl FnOnce() -> Result<T, DataFailure>,
) -> DataFailure {
    REFUSE.set(Some(copy));
    let result = operation();
    assert_eq!(
        REFUSE.replace(None),
        Some(0),
        "copy {copy} was never refused"
    );
    result.expect_err("the operation must report the refused copy")
}

fn check_failure(failure: &DataFailure, method: &str) {
    assert_eq!(
        failure.code(),
        codes::ALLOCATION_TOO_LARGE,
        "{method} must report the allocation error"
    );
    let message = failure.message();
    assert!(
        message.contains(COLUMN) && message.contains(method),
        "{message}"
    );
}

#[test]
fn column_statistics_report_each_refused_copy() {
    let frame = frame();
    for method in [
        "Mean",
        "Median",
        "Quartile1",
        "Quartile3",
        "Mode",
        "Stdev",
        "Variance",
        "Range",
        "Min",
        "Max",
    ] {
        let statistic = || dataframe_reduce_column(&frame, COLUMN, method, |cell| Ok(Some(*cell)));
        check_failure(&refuse_copy(1, statistic), method);
        if matches!(method, "Median" | "Quartile1" | "Quartile3" | "Mode") {
            check_failure(&refuse_copy(2, statistic), method);
        }
        statistic().expect("the statistic still runs after allocation failure");
    }
}

#[test]
fn zscore_reports_a_refused_working_or_result_copy() {
    let frame = frame();
    let statistic = || zscore_column(&frame, COLUMN, |cell| Some(*cell), |cell| cell, &f64::NAN);
    for copy in 1..=2 {
        check_failure(&refuse_copy(copy, statistic), "ZScore");
    }
    let result = statistic().expect("ZScore still runs after allocation failure");
    assert_eq!(result.columns[0].values.len(), usize::from(ROWS));
}
