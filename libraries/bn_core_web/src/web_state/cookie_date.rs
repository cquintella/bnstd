// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The date of a cookie's `Expires` (RFC 6265, section 5.1.1): its parts come
//! in any order, between any delimiters.

use bn_core_text::{civil, temporal};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
/// The first year a cookie date may name.
const FIRST_YEAR: i32 = 1601;

/// The number `token` begins with, when it has `least` to `most` digits.
fn leading_number(token: &str, least: usize, most: usize) -> Option<i32> {
    let end = token
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(token.len());
    (least..=most)
        .contains(&end)
        .then(|| token[..end].parse().ok())?
}

/// Milliseconds since midnight of `hour:minute:second`, one or two digits each.
fn time_of_day(token: &str) -> Option<u32> {
    let mut fields = token.splitn(3, ':');
    let mut field = || leading_number(fields.next()?, 1, 2);
    let (hour, minute, second) = (field()?, field()?, field()?);
    temporal::parse_hms(&format!("{hour:02}:{minute:02}:{second:02}"), false)
}

fn month_number(token: &str) -> Option<u32> {
    let name = token.get(..3)?.to_ascii_lowercase();
    MONTHS
        .iter()
        .zip(1..)
        .find_map(|(month, number)| (*month == name).then_some(number))
}

fn full_year(year: i32) -> i32 {
    match year {
        0..=69 => year + 2000,
        70..=99 => year + 1900,
        _ => year,
    }
}

/// `text` in milliseconds since the Unix epoch; `None` when it is no date.
pub(super) fn parse(text: &str) -> Option<i64> {
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    let is_delimiter = |character: char| {
        character == '\t'
            || (character.is_ascii_graphic() || character == ' ')
                && !character.is_ascii_alphanumeric()
                && character != ':'
    };
    for token in text.split(is_delimiter).filter(|token| !token.is_empty()) {
        if time.is_none() && token.contains(':') {
            time = Some(time_of_day(token)?);
        } else if day.is_none() && leading_number(token, 1, 2).is_some() {
            day = leading_number(token, 1, 2);
        } else if month.is_none() && month_number(token).is_some() {
            month = month_number(token);
        } else if year.is_none() {
            year = leading_number(token, 2, 4).map(full_year);
        }
    }
    let year = year.filter(|year| *year >= FIRST_YEAR)?;
    let days = civil::days_from_civil(year, month?, u32::try_from(day?).ok()?)?;
    Some(civil::totimestamp(days, i32::try_from(time?).ok()?))
}
