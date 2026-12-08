// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use super::{ParsedNumber, parse_number};

#[test]
fn parses_int32_boundaries() {
    assert_eq!(parse_number("0"), ParsedNumber::Int32(0), "zero");
    assert_eq!(
        parse_number("-0"),
        ParsedNumber::Int32(0),
        "negative zero int"
    );
    assert_eq!(
        parse_number("+42"),
        ParsedNumber::Int32(42),
        "explicit plus"
    );
    assert_eq!(
        parse_number("-42"),
        ParsedNumber::Int32(-42),
        "negative int"
    );
    assert_eq!(
        parse_number("2147483647"),
        ParsedNumber::Int32(i32::MAX),
        "i32::MAX"
    );
    assert_eq!(
        parse_number("-2147483648"),
        ParsedNumber::Int32(i32::MIN),
        "i32::MIN"
    );
}

#[test]
fn parses_int64_outside_int32() {
    assert_eq!(
        parse_number("2147483648"),
        ParsedNumber::Int64(2_147_483_648),
        "i32::MAX + 1 promotes to Int64"
    );
    assert_eq!(
        parse_number("-2147483649"),
        ParsedNumber::Int64(-2_147_483_649),
        "i32::MIN - 1 promotes to Int64"
    );
    assert_eq!(
        parse_number("9223372036854775807"),
        ParsedNumber::Int64(i64::MAX),
        "i64::MAX"
    );
    assert_eq!(
        parse_number("-9223372036854775808"),
        ParsedNumber::Int64(i64::MIN),
        "i64::MIN"
    );
    assert_eq!(
        parse_number("9223372036854775808"),
        ParsedNumber::Na,
        "i64 overflow returns Na"
    );
    assert_eq!(
        parse_number("-9223372036854775809"),
        ParsedNumber::Na,
        "i64 underflow returns Na"
    );
}

#[test]
fn parses_decimal_and_scientific_floats() {
    assert_eq!(
        parse_number("10.0"),
        ParsedNumber::Float64(10.0),
        "decimal with trailing zero is Float64"
    );
    assert_eq!(
        parse_number("-12.75"),
        ParsedNumber::Float64(-12.75),
        "negative float"
    );
    assert_eq!(
        parse_number("+0.25"),
        ParsedNumber::Float64(0.25),
        "signed positive float"
    );
    assert_eq!(
        parse_number("1e5"),
        ParsedNumber::Float64(1e5),
        "lowercase exponent"
    );
    assert_eq!(
        parse_number("1.5E-3"),
        ParsedNumber::Float64(1.5e-3),
        "uppercase negative exponent"
    );
    assert_eq!(
        parse_number("2E+4"),
        ParsedNumber::Float64(2e4),
        "uppercase positive exponent"
    );
    assert_eq!(
        parse_number("1e309"),
        ParsedNumber::Na,
        "float overflow to infinity returns Na"
    );
}

#[test]
fn rejects_non_strict_inputs() {
    for invalid in [
        "", " ", " 10", "10 ", " 10.0 ", "\t42", "12abc", "3,14", "NAN", "NaN", "INF", "-INF",
        "Infinity", "0x10", "0b101", "0o77", "1_000", ".5", "1.", "1.e5", "1e", "1e+", "1e-", "+",
        "-", ".", "1.2.3", "١٢٣", "10\0",
    ] {
        assert_eq!(
            parse_number(invalid),
            ParsedNumber::Na,
            "must reject non-strict input: {invalid:?}"
        );
    }
}
