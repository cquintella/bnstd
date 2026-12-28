// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0.

use super::DataFailure;

/// Parses CSV text without depending on the interpreter's `Value` model.
///
/// # Errors
///
/// Returns an error when the input ends inside a quoted field.
pub fn parse_csv(text: &str, separator: char) -> Result<Vec<Vec<String>>, DataFailure> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut field_started = false;
    let mut row_had_quoted = false;
    let mut last_row_had_quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            match ch {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(ch),
            }
        } else {
            match ch {
                '"' if !field_started => {
                    quoted = true;
                    field_started = true;
                    row_had_quoted = true;
                }
                c if c == separator => {
                    row.push(std::mem::take(&mut field));
                    field_started = false;
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                    last_row_had_quoted = row_had_quoted;
                    field_started = false;
                    row_had_quoted = false;
                }
                '\r' => {
                    if chars.peek() != Some(&'\n') {
                        row.push(std::mem::take(&mut field));
                        rows.push(std::mem::take(&mut row));
                        last_row_had_quoted = row_had_quoted;
                        field_started = false;
                        row_had_quoted = false;
                    }
                }
                _ => {
                    field.push(ch);
                    field_started = true;
                }
            }
        }
    }
    if quoted {
        return Err(DataFailure::UnterminatedQuotedField);
    }
    if field_started || !row.is_empty() {
        row.push(field);
    }
    if !row.is_empty() {
        rows.push(row);
        last_row_had_quoted = row_had_quoted;
    }
    if !last_row_had_quoted
        && let [.., previous, last] = rows.as_slice()
        && last.len() == 1
        && last[0].is_empty()
        && previous.len() != 1
    {
        rows.pop();
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::{DataFailure, parse_csv};

    #[test]
    fn parses_quoted_fields_and_crlf() {
        assert_eq!(
            parse_csv("name,value\r\n\"Ana, A\",1\r\n", ',').expect("CSV"),
            vec![
                vec![String::from("name"), String::from("value")],
                vec![String::from("Ana, A"), String::from("1")]
            ]
        );
    }

    #[test]
    fn rejects_unterminated_fields() {
        assert!(matches!(
            parse_csv("\"unterminated", ','),
            Err(DataFailure::UnterminatedQuotedField)
        ));
    }

    #[test]
    fn preserves_final_quoted_empty_record_with_and_without_newline() {
        assert_eq!(
            parse_csv("name\n\"\"", ',').expect("CSV without LF"),
            vec![vec![String::from("name")], vec![String::new()]]
        );
        assert_eq!(
            parse_csv("name\n\"\"\n", ',').expect("CSV with LF"),
            vec![vec![String::from("name")], vec![String::new()]]
        );
        assert_eq!(
            parse_csv("\"\"", ',').expect("single quoted empty cell"),
            vec![vec![String::new()]]
        );
        assert_eq!(
            parse_csv("a,b\n1,2\n\"\"", ',').expect("ragged quoted empty row preserved"),
            vec![
                vec![String::from("a"), String::from("b")],
                vec![String::from("1"), String::from("2")],
                vec![String::new()],
            ]
        );
    }
}
