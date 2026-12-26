// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Civil time has one owner, `bn_core_text`: the conversions of `BNMath`
//! give its results at the edges of the civil range and around the epoch,
//! and `scalar.rs` has no calendar arithmetic of its own.

use bn_core_text::civil;

const FIRST_INSTANT: i64 = -62_135_596_800_000;
const LAST_INSTANT: i64 = 253_402_300_799_999;
const LAST_MILLISECOND_OF_DAY: u32 = 86_399_999;

/// The first and last instant of years 1 and 9999, their neighbours, the
/// epoch and the limits of the type.
const INSTANTS: [i64; 17] = [
    i64::MIN,
    FIRST_INSTANT - 1,
    FIRST_INSTANT,
    FIRST_INSTANT + 1,
    -62_104_060_800_001,
    -62_104_060_800_000,
    -86_400_001,
    -86_400_000,
    -1,
    0,
    1,
    86_399_999,
    86_400_000,
    253_370_764_800_000,
    LAST_INSTANT,
    LAST_INSTANT + 1,
    i64::MAX,
];

#[test]
fn the_civil_range_ends_at_years_1_and_9999() {
    let first = civil::days_from_civil(1, 1, 1).map(|days| (days, 0));
    let last = civil::days_from_civil(9999, 12, 31).map(|days| (days, LAST_MILLISECOND_OF_DAY));
    assert_eq!(bn_core_math::civil_split(FIRST_INSTANT), first);
    assert_eq!(bn_core_math::civil_split(LAST_INSTANT), last);
    assert_eq!(bn_core_math::civil_split(FIRST_INSTANT - 1), None);
    assert_eq!(bn_core_math::civil_split(LAST_INSTANT + 1), None);
    assert_eq!(
        bn_core_math::civil_split(-1),
        Some((-1, LAST_MILLISECOND_OF_DAY))
    );
    assert_eq!(bn_core_math::civil_split(0), Some((0, 0)));
}

#[test]
fn every_conversion_gives_the_result_of_the_owner() {
    for instant in INSTANTS {
        let split = bn_core_math::civil_split(instant);
        assert_eq!(split, civil::split(instant), "{instant}");
        if let Some((days, millis)) = split {
            let millis = i32::try_from(millis).unwrap_or(i32::MAX);
            assert_eq!(bn_core_math::civil_totimestamp(days, millis), instant);
            assert_eq!(civil::totimestamp(days, millis), instant);
        }
        assert_eq!(bn_core_math::tohour(instant), civil::hour(instant));
        assert_eq!(
            bn_core_math::toweekday(instant),
            civil::iso_weekday(instant)
        );
    }
}

#[test]
fn the_hour_and_the_weekday_are_those_of_the_calendar() {
    // 1970-01-01 was a Thursday; 0001-01-01 and 9999-12-31 of the proleptic
    // Gregorian calendar are a Monday and a Friday.
    for (instant, weekday, hour) in [
        (0, 4, 0),
        (-1, 3, 23),
        (FIRST_INSTANT, 1, 0),
        (LAST_INSTANT, 5, 23),
    ] {
        assert_eq!(bn_core_math::toweekday(instant), weekday, "{instant}");
        assert_eq!(bn_core_math::tohour(instant), hour, "{instant}");
    }
}

#[test]
fn scalar_has_no_calendar_arithmetic() {
    let source = include_str!("../src/scalar.rs");
    for constant in ["86_400_000", "3_600_000", "146_097", "719_468", "9999"] {
        assert!(!source.contains(constant), "scalar.rs holds {constant}");
    }
}
