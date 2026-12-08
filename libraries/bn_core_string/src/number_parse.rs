// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Strict decimal numeric literal parser for `BNString.ToNumber`.

/// Typed result of parsing a strict decimal numeric literal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParsedNumber {
    /// Decimal integer literal fitting signed 32-bit `INTEGER` (`INT32`).
    Int32(i32),
    /// Decimal integer literal outside `INT32` fitting signed 64-bit `INT64`.
    Int64(i64),
    /// Decimal floating-point literal (with `.` and/or `e`/`E` exponent)
    /// yielding a finite `FLOAT64`.
    Float64(f64),
    /// Not a valid strict decimal numeric literal, or out of range.
    Na,
}

/// Parses `text` as a strict decimal numeric literal without trimming:
/// - Optional leading `+` or `-`.
/// - One or more ASCII digits.
/// - Without `.` or `e`/`E`: `Int32` if it fits `i32`, else `Int64` if it fits
///   `i64`, else `Na`.
/// - With `.` (followed by 1+ digits) and/or `e`/`E` (optional `+`/`-` + 1+
///   digits): `Float64` if finite, else `Na`.
/// - Anything else (empty, whitespace, `,`, `NAN`, `INF`, `0x`/`0b`/`0o`, `_`,
///   trailing characters, bare `.5` or `1.`) returns `Na`.
#[must_use]
pub fn parse_number(text: &str) -> ParsedNumber {
    if text.is_empty() || !text.is_ascii() {
        return ParsedNumber::Na;
    }
    let bytes = text.as_bytes();
    let mut index = usize::from(
        bytes
            .first()
            .is_some_and(|byte| matches!(byte, b'+' | b'-')),
    );

    let int_start = index;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    if index == int_start {
        return ParsedNumber::Na;
    }

    if index == bytes.len() {
        if let Ok(value) = text.parse::<i32>() {
            return ParsedNumber::Int32(value);
        }
        if let Ok(value) = text.parse::<i64>() {
            return ParsedNumber::Int64(value);
        }
        return ParsedNumber::Na;
    }

    let mut is_float = false;
    if bytes.get(index) == Some(&b'.') {
        is_float = true;
        index += 1;
        let frac_start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if index == frac_start {
            return ParsedNumber::Na;
        }
    }

    if bytes
        .get(index)
        .is_some_and(|byte| matches!(byte, b'e' | b'E'))
    {
        is_float = true;
        index += 1;
        if bytes
            .get(index)
            .is_some_and(|byte| matches!(byte, b'+' | b'-'))
        {
            index += 1;
        }
        let exp_start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if index == exp_start {
            return ParsedNumber::Na;
        }
    }

    if !is_float || index != bytes.len() {
        return ParsedNumber::Na;
    }

    match text.parse::<f64>() {
        Ok(value) if value.is_finite() => ParsedNumber::Float64(value),
        _ => ParsedNumber::Na,
    }
}

#[cfg(test)]
#[path = "number_parse_tests.rs"]
mod tests;
