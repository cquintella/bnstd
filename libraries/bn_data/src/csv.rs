// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! CSV text to and from a frame (`bndata.md`, "CSV"). The file I/O runs in
//! BN over `FS.File`; this module only parses and formats the text.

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

/// One cell as CSV text.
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
    }
}

/// The whole frame as CSV text, written by `WriteCSV` in one host write.
pub(crate) fn format(source: &Frame, write_header: bool, separator: char) -> String {
    let mut output = String::new();
    if write_header {
        for (index, column) in source.columns.iter().enumerate() {
            if index > 0 {
                output.push(separator);
            }
            output.push_str(&column.name);
        }
        output.push('\n');
    }
    let rows = source
        .columns
        .first()
        .map_or(0, |column| column.values.len());
    for row in 0..rows {
        for (index, column) in source.columns.iter().enumerate() {
            if index > 0 {
                output.push(separator);
            }
            if let Some(cell) = column.values.get(row) {
                output.push_str(&render_value(cell));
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
}
