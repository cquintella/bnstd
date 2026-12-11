// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::sync::Arc;

use super::{MAX_STRING_BYTES, StringLimitError, StringValue};
use crate::{CaseMapping, ParsedNumber};

fn make(text: &str) -> StringValue {
    match StringValue::new(text) {
        Ok(value) => value,
        Err(error) => unreachable!("small test string exceeded limit: {error:?}"),
    }
}

#[test]
fn unicode_scalar_length_char_at_and_index_of() {
    assert!(make("").is_empty(), "empty string is_empty");
    assert!(!make(" ").is_empty(), "whitespace string is not empty");
    assert!(!make("\0").is_empty(), "embedded NUL string is not empty");
    assert!(!make("😀").is_empty(), "Unicode scalar string is not empty");
    assert!(
        make(" \t\r\n ").trim_ascii().is_empty(),
        "trimmed whitespace string becomes empty"
    );

    let text = make("açaí😀z");
    assert!(!text.is_empty(), "non-empty text is not empty");
    assert_eq!(text.scalar_len(), 6, "scalar length counts Unicode scalars");
    assert_eq!(text.char_at(-1), None, "negative index is out of bounds");
    assert_eq!(text.char_at(0), Some('a'), "scalar 0");
    assert_eq!(text.char_at(1), Some('ç'), "scalar 1");
    assert_eq!(text.char_at(4), Some('😀'), "scalar 4");
    assert_eq!(text.char_at(5), Some('z'), "scalar 5");
    assert_eq!(text.char_at(6), None, "index == len is out of bounds");

    assert_eq!(text.index_of(""), Some(0), "empty needle matches at 0");
    assert_eq!(
        text.index_of("ça"),
        Some(1),
        "multibyte needle scalar index"
    );
    assert_eq!(text.index_of("😀"), Some(4), "4-byte emoji scalar index");
    assert_eq!(text.index_of("z"), Some(5), "trailing scalar index");
    assert_eq!(text.index_of("missing"), None, "missing needle is None");
    assert!(text.contains("😀"), "contains matches Unicode needle");
    assert!(text.contains(""), "contains matches empty needle");
    assert!(!text.contains("nope"), "contains rejects absent needle");
}

#[test]
fn ascii_fast_paths_and_embedded_nul() {
    let ascii = make("a\0b\0c");
    assert_eq!(ascii.scalar_len(), 5, "embedded NUL counts as scalar");
    assert_eq!(ascii.char_at(1), Some('\0'), "char_at returns NUL");
    assert_eq!(ascii.index_of("\0c"), Some(3), "index_of finds NUL pattern");
    assert_eq!(ascii.as_str(), "a\0b\0c", "as_str preserves embedded NUL");

    let lower = match ascii.map_case(CaseMapping::Lower) {
        Ok(value) => value,
        Err(error) => unreachable!("ascii lowercase failed: {error:?}"),
    };
    assert!(
        Arc::ptr_eq(&ascii.shared_text(), &lower.shared_text()),
        "already-lowercase ASCII shares Arc without reallocating"
    );
}

#[test]
fn unicode_case_mapping_matches_spec() {
    let upper = match make("ação").map_case(CaseMapping::Upper) {
        Ok(value) => value,
        Err(error) => unreachable!("uppercase failed: {error:?}"),
    };
    assert_eq!(upper.as_str(), "AÇÃO", "Portuguese uppercase");

    let lower = match upper.map_case(CaseMapping::Lower) {
        Ok(value) => value,
        Err(error) => unreachable!("lowercase failed: {error:?}"),
    };
    assert_eq!(lower.as_str(), "ação", "Portuguese lowercase");

    let eszett = match make("straße").map_case(CaseMapping::Upper) {
        Ok(value) => value,
        Err(error) => unreachable!("eszett uppercase failed: {error:?}"),
    };
    assert_eq!(eszett.as_str(), "STRASSE", "eszett expands to SS");
    assert_eq!(eszett.scalar_len(), 7, "expanded scalar length updates");
}

#[test]
fn str_case_1_contextual_lowercase_and_metadata_match_stored_text() {
    let lower = make("ΟΣ")
        .map_case(CaseMapping::Lower)
        .expect("lowercase within limit");
    assert_eq!(lower.as_str(), "ος", "final sigma uses its word-final form");
    assert_eq!(
        lower.scalar_len(),
        i32::try_from(lower.as_str().chars().count()).unwrap()
    );
    assert_eq!(lower.is_ascii, lower.as_str().is_ascii());

    let upper = make("straße")
        .map_case(CaseMapping::Upper)
        .expect("uppercase within limit");
    assert_eq!(
        upper.scalar_len(),
        i32::try_from(upper.as_str().chars().count()).unwrap()
    );
    assert_eq!(upper.is_ascii, upper.as_str().is_ascii());

    let trimmed = make(" \tÉ\r ").trim_ascii();
    assert_eq!(trimmed.as_str(), "É");
    assert_eq!(trimmed.is_ascii, trimmed.as_str().is_ascii());

    let expandable = "\u{0130}".repeat(MAX_STRING_BYTES / 2);
    let value = make(&expandable);
    assert!(
        value.map_case(CaseMapping::Lower).is_err(),
        "lowercase expansion past 16 MiB is rejected"
    );
}

#[test]
fn trim_strips_only_ascii_space_tab_lf_cr() {
    let text = make(" \t\n\r hello \r\n\t ");
    assert_eq!(
        text.trim_ascii().as_str(),
        "hello",
        "strips ASCII 32/9/10/13"
    );

    let nbsp = make("\u{00A0}hello\u{000B}");
    assert_eq!(
        nbsp.trim_ascii().as_str(),
        "\u{00A0}hello\u{000B}",
        "does not strip non-ASCII NBSP or vertical tab"
    );
}

#[test]
fn concat_and_constructor_enforce_max_string_bytes() {
    let oversized = "a".repeat(MAX_STRING_BYTES + 1);
    assert_eq!(
        StringValue::new(&oversized),
        Err(StringLimitError {
            requested: MAX_STRING_BYTES + 1,
            max: MAX_STRING_BYTES,
        }),
        "new rejects string above 16 MiB"
    );

    let half = "a".repeat(MAX_STRING_BYTES / 2 + 1);
    let first = make(&half);
    assert_eq!(
        first.concat(&half),
        Err(StringLimitError {
            requested: MAX_STRING_BYTES + 2,
            max: MAX_STRING_BYTES,
        }),
        "concat rejects combined length above 16 MiB before allocating"
    );

    // Unicode expansion: Greek small letter iota with dialytika and tonos
    // (U+0390, 2 bytes) expands to 3 scalars (6 bytes) on to_uppercase.
    let expandable = "\u{0390}".repeat(MAX_STRING_BYTES / 4);
    let value = make(&expandable);
    assert!(
        value.map_case(CaseMapping::Upper).is_err(),
        "Unicode uppercase expansion past 16 MiB returns limit error"
    );
}

#[test]
fn to_number_delegates_strict_parser() {
    assert_eq!(
        make("42").to_number(),
        ParsedNumber::Int32(42),
        "int32 literal"
    );
    assert_eq!(
        make("10.0").to_number(),
        ParsedNumber::Float64(10.0),
        "float literal"
    );
    assert_eq!(
        make("  10.0  ").trim_ascii().to_number(),
        ParsedNumber::Float64(10.0),
        "trimmed float literal"
    );
    assert_eq!(
        make("  10.0  ").to_number(),
        ParsedNumber::Na,
        "untrimmed literal is NA"
    );
}

#[test]
fn str_case_3_one_mapping_routine_measures_text_and_metadata() {
    let cases = [
        (CaseMapping::Lower, "ΟΔΟΣ", "οδος", 4, false),
        (CaseMapping::Lower, "İ", "i\u{307}", 2, false),
        (CaseMapping::Lower, "ÁGUA", "água", 4, false),
        (CaseMapping::Upper, "straße", "STRASSE", 7, true),
        (CaseMapping::Upper, "bn 0.7", "BN 0.7", 6, true),
    ];
    for (mapping, input, expected, scalars, ascii) in cases {
        let mapped = mapping
            .apply(input, input.is_ascii())
            .expect("mapping within limit");
        assert_eq!(mapped.text, expected, "{mapping:?} {input}");
        assert_eq!(mapped.scalar_len, scalars, "{mapping:?} {input} scalars");
        assert_eq!(mapped.is_ascii, ascii, "{mapping:?} {input} ascii");
    }
    let over = "İ".repeat(MAX_STRING_BYTES / 2);
    assert!(CaseMapping::Lower.apply(&over, false).is_err());
    assert!(CaseMapping::Lower.leaves_unchanged("bn", true));
    assert!(!CaseMapping::Upper.leaves_unchanged("bn", true));
}

#[test]
fn str_case_3_exact_capacity_mapping_equals_the_standard_library() {
    let samples = [
        "ΟΔΟΣ",
        "ΟΔΟΣ ΚΑΙ",
        "Σ",
        "ΑΣ",
        "ΑΣΑ",
        "ΑΣ'",
        "Α'Σ",
        "ΑΣ.Β",
        "Α\u{301}Σ",
        "ΑΣ\u{301}",
        "ΑΣ\u{301}Β",
        "1Σ",
        "ǅΣ",
        "ΑΣ1",
        "ΑΣΣ",
        "ΣΑΣ ΣΑΣ.",
        "Ação İSTANBUL ΟΣ",
        "straße ǆ ᾈ ﬀ",
        "\u{0}ΑΣ\u{0}",
    ];
    for sample in samples {
        for (mapping, expected) in [
            (CaseMapping::Lower, sample.to_lowercase()),
            (CaseMapping::Upper, sample.to_uppercase()),
        ] {
            let mapped = mapping
                .apply(sample, sample.is_ascii())
                .expect("mapping within limit");
            assert_eq!(mapped.text, expected, "{mapping:?} {sample:?}");
            assert_eq!(
                mapped.text.capacity(),
                expected.len(),
                "{mapping:?} {sample:?} capacity"
            );
            assert_eq!(
                mapped.scalar_len,
                expected.chars().count(),
                "{mapping:?} {sample:?}"
            );
        }
    }
}
