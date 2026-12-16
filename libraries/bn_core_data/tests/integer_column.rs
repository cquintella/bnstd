// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! B138: an integer column holds `INT64`; a `UINT64` element above
//! `i64::MAX` is `Data.OUT_OF_RANGE`, never its bits read as a negative.

use bn_core_data::{DataFailure, codes, integer_cell_from_u64};

#[test]
fn a_uint64_element_up_to_the_int64_maximum_is_kept() {
    assert_eq!(integer_cell_from_u64(0, "n"), Ok(0));
    assert_eq!(
        integer_cell_from_u64(i64::MAX.unsigned_abs(), "n"),
        Ok(i64::MAX)
    );
}

#[test]
fn a_uint64_element_above_the_int64_maximum_is_out_of_range() {
    let first_beyond = i64::MAX.unsigned_abs() + 1;
    for value in [first_beyond, u64::MAX] {
        let failure = integer_cell_from_u64(value, "Count").expect_err("out of range");
        assert_eq!(
            failure,
            DataFailure::IntegerOutOfRange {
                column: "Count".into(),
                value
            }
        );
        assert_eq!(failure.code(), codes::OUT_OF_RANGE);
        assert_eq!(
            failure.message(),
            format!("value {value} for the INTEGER column \"Count\" is above the INT64 maximum")
        );
        assert_eq!(
            failure.cause(),
            "an integer column holds INT64 values; a UINT64 element must not exceed 9223372036854775807"
        );
    }
}
