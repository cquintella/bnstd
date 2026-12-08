// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Pure Rust RFC 3339 parsing/formatting and civil-date conversion (Howard
//! Hinnant's Euclidean affine algorithm) with zero external dependencies.

use crate::catalog;

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_MINUTE: i64 = 60 * MILLIS_PER_SECOND;
const MILLIS_PER_HOUR: i64 = 60 * MILLIS_PER_MINUTE;
const MILLIS_PER_DAY: i64 = 24 * MILLIS_PER_HOUR;

/// Civil calendar date in the proleptic Gregorian calendar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CivilDate {
    year: i32,
    month: u32,
    day: u32,
}

const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

const fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Days since 1970-01-01 (Howard Hinnant `days_from_civil`).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Proleptic Gregorian date from days since 1970-01-01 (Howard Hinnant
/// `civil_from_days`).
fn civil_from_days(days: i64) -> Option<CivilDate> {
    let z = days.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = i32::try_from(y + i64::from(m <= 2)).ok()?;
    let month = u32::try_from(m).ok()?;
    let day = u32::try_from(d).ok()?;
    Some(CivilDate { year, month, day })
}

/// Formats UTC epoch milliseconds as RFC 3339 (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
#[must_use]
pub fn format_rfc3339(epoch_ms: i64) -> String {
    let days = epoch_ms.div_euclid(MILLIS_PER_DAY);
    let millis_of_day = epoch_ms.rem_euclid(MILLIS_PER_DAY);
    let Some(date) = civil_from_days(days) else {
        return String::new();
    };
    let hours = millis_of_day / MILLIS_PER_HOUR;
    let minutes = (millis_of_day % MILLIS_PER_HOUR) / MILLIS_PER_MINUTE;
    let seconds = (millis_of_day % MILLIS_PER_MINUTE) / MILLIS_PER_SECOND;
    let millis = millis_of_day % MILLIS_PER_SECOND;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        date.year, date.month, date.day, hours, minutes, seconds, millis
    )
}

fn parse_ascii_digits(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut value: u32 = 0;
    for &byte in bytes {
        value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
    }
    Some(value)
}

/// Parses an RFC 3339 timestamp into UTC epoch milliseconds.
#[must_use]
pub fn parse_rfc3339(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    // Minimum: YYYY-MM-DDTHH:MM:SSZ (20 bytes)
    if bytes.len() < 20 {
        return None;
    }
    if bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || !matches!(bytes.get(10), Some(b'T' | b't' | b' '))
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
    {
        return None;
    }
    let year = i32::try_from(parse_ascii_digits(bytes.get(0..4)?)?).ok()?;
    let month = parse_ascii_digits(bytes.get(5..7)?)?;
    let day = parse_ascii_digits(bytes.get(8..10)?)?;
    let hour = parse_ascii_digits(bytes.get(11..13)?)?;
    let minute = parse_ascii_digits(bytes.get(14..16)?)?;
    let second = parse_ascii_digits(bytes.get(17..19)?)?;

    if !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }

    let mut pos = 19usize;
    let mut millis: i64 = 0;
    if bytes.get(pos) == Some(&b'.') {
        pos += 1;
        let frac_start = pos;
        while bytes.get(pos).is_some_and(u8::is_ascii_digit) {
            pos += 1;
        }
        if pos == frac_start {
            return None;
        }
        let frac = bytes.get(frac_start..pos)?;
        let mut scale = 100i64;
        for &byte in frac.iter().take(3) {
            millis += i64::from(byte - b'0') * scale;
            scale /= 10;
        }
    }

    let offset_ms: i64 = match bytes.get(pos) {
        Some(b'Z' | b'z') => {
            if pos + 1 != bytes.len() {
                return None;
            }
            0
        }
        Some(&sign @ (b'+' | b'-')) => {
            if pos + 6 != bytes.len() || bytes.get(pos + 3) != Some(&b':') {
                return None;
            }
            let off_h = parse_ascii_digits(bytes.get(pos + 1..pos + 3)?)?;
            let off_m = parse_ascii_digits(bytes.get(pos + 4..pos + 6)?)?;
            if off_h > 23 || off_m > 59 {
                return None;
            }
            let total = i64::from(off_h) * MILLIS_PER_HOUR + i64::from(off_m) * MILLIS_PER_MINUTE;
            if sign == b'+' { total } else { -total }
        }
        _ => return None,
    };

    let days = days_from_civil(year, month, day);
    let local_ms = days
        .checked_mul(MILLIS_PER_DAY)?
        .checked_add(i64::from(hour) * MILLIS_PER_HOUR)?
        .checked_add(i64::from(minute) * MILLIS_PER_MINUTE)?
        .checked_add(i64::from(second) * MILLIS_PER_SECOND)?
        .checked_add(millis)?;
    local_ms.checked_sub(offset_ms)
}

/// Formats an RFC 3339 record timestamp as Apache Combined Log Format UTC
/// time (`dd/Mon/yyyy:HH:MM:SS +0000`).
#[must_use]
pub(crate) fn apache_time(timestamp: &str) -> Option<String> {
    let epoch_ms = parse_rfc3339(timestamp)?;
    let days = epoch_ms.div_euclid(MILLIS_PER_DAY);
    let millis = epoch_ms.rem_euclid(MILLIS_PER_DAY);
    let date = civil_from_days(days)?;
    let month_idx = usize::try_from(date.month).ok()?.checked_sub(1)?;
    let month = catalog::words("apache.month").nth(month_idx)?;
    let seconds = millis / MILLIS_PER_SECOND;
    Some(format!(
        "{:02}/{month}/{:04}:{:02}:{:02}:{:02} {}",
        date.day,
        date.year,
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60,
        catalog::text("apache.zone"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_round_trip_and_apache_formatting() {
        assert_eq!(format_rfc3339(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(
            apache_time("2026-10-08T09:05:03.250Z").as_deref(),
            Some("08/Oct/2026:09:05:03 +0000")
        );
        // Offset conversion to UTC
        assert_eq!(
            apache_time("2026-10-08T06:05:03-03:00").as_deref(),
            Some("08/Oct/2026:09:05:03 +0000")
        );
        // Pre-epoch negative timestamp
        let pre = parse_rfc3339("1969-12-31T23:59:59.500Z");
        assert_eq!(pre, Some(-500));
        assert_eq!(format_rfc3339(-500), "1969-12-31T23:59:59.500Z");
        // Leap-year validation
        assert!(parse_rfc3339("2000-02-29T00:00:00Z").is_some());
        assert!(parse_rfc3339("2024-02-29T00:00:00Z").is_some());
        assert!(parse_rfc3339("1900-02-29T00:00:00Z").is_none());
        assert!(parse_rfc3339("not-a-time").is_none());
    }
}
