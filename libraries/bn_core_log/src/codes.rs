// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Legacy `BNLog` error codes retained for `bn_web` until `BNWeb` moves to
//! pure Basic Next.

pub const INVALID_ARGUMENT: i32 = 1;
pub const DUPLICATE: i32 = 2;
pub const LIMIT: i32 = 3;
pub const CLOSED: i32 = 4;
pub const IO_FAILED: i32 = 5;
pub const CAPABILITY_REQUIRED: i32 = 6;
pub const TIMEOUT: i32 = 7;
pub const UNAVAILABLE: i32 = 8;

pub const ALL: &[(&str, i32)] = &[
    ("INVALID_ARGUMENT", INVALID_ARGUMENT),
    ("DUPLICATE", DUPLICATE),
    ("LIMIT", LIMIT),
    ("CLOSED", CLOSED),
    ("IO_FAILED", IO_FAILED),
    ("CAPABILITY_REQUIRED", CAPABILITY_REQUIRED),
    ("TIMEOUT", TIMEOUT),
    ("UNAVAILABLE", UNAVAILABLE),
];

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    #[test]
    fn the_codes_are_positive_and_distinct() {
        let mut seen = BTreeSet::new();
        for &(name, value) in super::ALL {
            assert!(value > 0, "error code {name} must be positive");
            assert!(
                seen.insert(value),
                "duplicate error code {value} for {name}"
            );
        }
        assert_eq!(seen.len(), 8, "all 8 legacy codes must be present");
    }
}
