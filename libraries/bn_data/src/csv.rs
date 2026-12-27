// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! CSV text to and from a frame (`bndata.md`, "CSV"). The file I/O runs in
//! BN over `FS.File`; this module only parses and formats the text.

use std::fmt::Write as _;

use bn_core_data::{DataFailure, StoredValue};

use crate::frame::Frame;

/// The separator `ReadCSV` and `WriteCSV` accept: one character, neither a
/// quote nor a line break.
pub(crate) fn separator(text: &str) -> Result<char, DataFailure> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(separator), None) if !matches!(separator, '"' | '\n' | '\r') => Ok(separator),
        _ => Err(DataFailure::InvalidSeparator(text.to_owned())),
    }
}

/// A frame of `STRING` columns from CSV text.
pub(crate) fn parse(text: &str, has_header: bool, separator: char) -> Result<Frame, DataFailure> {
    let rows = bn_core_data::parse_csv(text, separator)?;
    bn_core_data::frame_from_csv_rows(rows, has_header, |value| {
        StoredValue::String(value.into_bytes())
    })
}

/// One cell as text (used by `Transpose` for column labels).
pub(crate) fn render_value(value: &StoredValue) -> String {
    match value {
        StoredValue::Boolean(v) => v.to_string(),
        StoredValue::Integer(v) => v.to_string(),
        StoredValue::Float(v) => v.to_string(),
        StoredValue::String(v) | StoredValue::Bytes(v) => String::from_utf8_lossy(v).into_owned(),
        StoredValue::Null => "NULL".into(),
        StoredValue::NotAvailable => "NA".into(),
        StoredValue::EndOfFile => "EOF".into(),
        StoredValue::Handle(v) => v.to_string(),
        // A table with a vector column is refused before its cells are read.
        StoredValue::Vector(_) => String::new(),
    }
}

/// Pushes `field` to `output`, enclosed in `"` when it holds the separator, a
/// `"`, a line feed or a carriage return, with each embedded `"` doubled, so
/// [`parse`] reads it back (bndata.md, "CSV").
fn push_field(output: &mut String, field: &str, separator: char) {
    if !field.contains([separator, '"', '\n', '\r']) {
        output.push_str(field);
        return;
    }
    output.push('"');
    for character in field.chars() {
        if character == '"' {
            output.push('"');
        }
        output.push(character);
    }
    output.push('"');
}

/// Writes one cell directly into `output` without intermediate heap strings.
fn push_cell(output: &mut String, value: &StoredValue, separator: char) {
    match value {
        StoredValue::Boolean(v) => {
            write!(output, "{v}").ok();
        }
        StoredValue::Integer(v) => {
            write!(output, "{v}").ok();
        }
        StoredValue::Float(v) => {
            write!(output, "{v}").ok();
        }
        StoredValue::String(v) | StoredValue::Bytes(v) => match std::str::from_utf8(v) {
            Ok(text) => push_field(output, text, separator),
            Err(_) => push_field(output, &String::from_utf8_lossy(v), separator),
        },
        StoredValue::Null => output.push_str("NULL"),
        StoredValue::NotAvailable => output.push_str("NA"),
        StoredValue::EndOfFile => output.push_str("EOF"),
        StoredValue::Handle(v) => {
            write!(output, "{v}").ok();
        }
        // Refused before, as in `render_value`.
        StoredValue::Vector(_) => {}
    }
}

/// The whole frame as CSV text, written by `WriteCSV` in one host write.
pub(crate) fn format(source: &Frame, write_header: bool, separator: char) -> String {
    let rows = source
        .columns
        .first()
        .map_or(0, |column| column.values.len());
    let estimated = rows
        .saturating_add(usize::from(write_header))
        .saturating_mul(source.columns.len().saturating_mul(8));
    let mut output = String::with_capacity(estimated.min(1024 * 1024));
    if write_header {
        for (index, column) in source.columns.iter().enumerate() {
            if index > 0 {
                output.push(separator);
            }
            push_field(&mut output, &column.name, separator);
        }
        output.push('\n');
    }
    for row in 0..rows {
        for (index, column) in source.columns.iter().enumerate() {
            if index > 0 {
                output.push(separator);
            }
            if let Some(cell) = column.values.get(row) {
                push_cell(&mut output, cell, separator);
            }
        }
        output.push('\n');
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{format, parse, separator};
    use bn_core_data::DataFailure;

    #[test]
    fn a_separator_is_one_character_other_than_a_quote_or_a_line_break() {
        assert_eq!(separator(";"), Ok(';'));
        assert_eq!(separator("é"), Ok('é'));
        for refused in ["", ";;", "\"", "\n", "\r"] {
            assert_eq!(
                separator(refused),
                Err(DataFailure::InvalidSeparator(refused.to_owned())),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn csv_text_round_trips_through_a_frame() {
        let frame = parse("a;b\n1;x\n2;y\n", true, ';').expect("parse");
        assert_eq!(format(&frame, true, ';'), "a;b\n1;x\n2;y\n");
        assert_eq!(format(&frame, false, ','), "1,x\n2,y\n");
    }

    #[test]
    fn a_field_holding_the_separator_a_quote_or_a_line_break_is_quoted_and_reads_back() {
        let source = "\"a;b\";\"x\"\"y\"\n\"one\ntwo\";\"\r\"\n;plain\n";
        let frame = parse(source, true, ';').expect("parse");
        let written = format(&frame, true, ';');
        assert_eq!(written, "\"a;b\";\"x\"\"y\"\n\"one\ntwo\";\"\r\"\n;plain\n");
        let back = parse(&written, true, ';').expect("read back");
        assert_eq!(format(&back, true, ';'), written);
        // Another separator: the same cells need no quotes but the quote.
        assert_eq!(
            format(&frame, true, ','),
            "a;b,\"x\"\"y\"\n\"one\ntwo\",\"\r\"\n,plain\n"
        );
    }
}
