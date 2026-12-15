// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A result as text for somewhere else: CSV for a file, tab-separated text for the clipboard,
//! which spreadsheets paste as columns.
//!
//! Both quote a field the way RFC 4180 does, in double quotes with its own quotes doubled,
//! and only when it has to: when it holds the separator, a quote or a line break. A binary
//! value is written in full, not cut short as the grid shows it.

use std::borrow::Cow;
use std::fmt::Write;

use crate::{Column, Value};

/// The value in full, as text: the grid's text, except that a binary value is not cut short.
/// NULL is `NULL`, as on screen; [`csv`] writes it as an empty field instead.
pub fn text(value: &Value) -> Cow<'_, str> {
    match value {
        Value::Bytes(b) => {
            let mut out = String::with_capacity(2 + 2 * b.len());
            out.push_str("0x");
            for byte in b {
                let _ = write!(out, "{byte:02X}");
            }
            Cow::Owned(out)
        }
        other => other.display(),
    }
}

/// `s` as one field between `separator`s, quoted when it has to be.
fn field(out: &mut String, s: &str, separator: char) {
    if s.contains([separator, '"', '\n', '\r']) {
        out.push('"');
        out.push_str(&s.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(s);
    }
}

fn line<'a>(out: &mut String, fields: impl Iterator<Item = Cow<'a, str>>, separator: char, end: &str) {
    for (i, f) in fields.enumerate() {
        if i > 0 {
            out.push(separator);
        }
        field(out, &f, separator);
    }
    out.push_str(end);
}

/// A CSV file: the column names, then every row, each line ended by CRLF as RFC 4180 has it.
/// NULL is an empty field.
pub fn csv(columns: &[Column], rows: &[Vec<Value>]) -> String {
    let mut out = String::new();
    line(&mut out, columns.iter().map(|c| Cow::Borrowed(c.name.as_str())), ',', "\r\n");
    for row in rows {
        let fields = row.iter().map(|v| if v.is_null() { Cow::Borrowed("") } else { text(v) });
        line(&mut out, fields, ',', "\r\n");
    }
    out
}

/// Rows as tab-separated text, a line each, for the clipboard; with `columns`, their names
/// first. NULL is `NULL`, as the grid shows it. No line break after the last row, so one value
/// pastes as just itself.
pub fn tsv<'a>(columns: Option<&[Column]>, rows: impl IntoIterator<Item = &'a [Value]>) -> String {
    let mut out = String::new();
    if let Some(columns) = columns {
        line(&mut out, columns.iter().map(|c| Cow::Borrowed(c.name.as_str())), '\t', "\n");
    }
    for row in rows {
        line(&mut out, row.iter().map(text), '\t', "\n");
    }
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(names: &[&str]) -> Vec<Column> {
        names.iter().map(|n| Column { name: (*n).to_owned(), type_name: String::new() }).collect()
    }

    #[test]
    fn csv_has_the_names_then_the_rows_with_crlf() {
        let rows = vec![
            vec![Value::Int(1), Value::Text("Ada".into()), Value::Null],
            vec![Value::Int(2), Value::Text("Grace".into()), Value::Float(2.5)],
        ];
        assert_eq!(csv(&columns(&["id", "name", "score"]), &rows), "id,name,score\r\n1,Ada,\r\n2,Grace,2.5\r\n");
    }

    #[test]
    fn csv_quotes_only_what_has_to_be_quoted() {
        let rows = vec![vec![
            Value::Text("a,b".into()),
            Value::Text("say \"hi\"".into()),
            Value::Text("two\nlines".into()),
            Value::Text("plain".into()),
        ]];
        assert_eq!(
            csv(&columns(&["a", "b", "c", "d"]), &rows),
            "a,b,c,d\r\n\"a,b\",\"say \"\"hi\"\"\",\"two\nlines\",plain\r\n"
        );
    }

    #[test]
    fn csv_tells_null_from_the_text_null() {
        let rows = vec![vec![Value::Null, Value::Text("NULL".into()), Value::Text(String::new())]];
        assert_eq!(csv(&columns(&["a", "b", "c"]), &rows), "a,b,c\r\n,NULL,\r\n");
    }

    #[test]
    fn binary_values_are_written_in_full() {
        let long = Value::Bytes(vec![0xab; 100]);
        assert_eq!(text(&long).len(), 2 + 200);
        assert!(!text(&long).contains('…'));
        assert_eq!(text(&Value::Bytes(vec![0, 0xff])), "0x00FF");
    }

    #[test]
    fn tsv_separates_with_tabs_and_has_no_final_line_break() {
        let rows = [vec![Value::Int(1), Value::Null], vec![Value::Int(2), Value::Text("x\ty".into())]];
        assert_eq!(tsv(None, rows.iter().map(Vec::as_slice)), "1\tNULL\n2\t\"x\ty\"");
        assert_eq!(tsv(Some(&columns(&["id", "v"])), rows[..1].iter().map(Vec::as_slice)), "id\tv\n1\tNULL");
        assert_eq!(tsv(None, [[Value::Text("one".into())].as_slice()]), "one");
    }

    #[test]
    fn nothing_is_an_empty_string() {
        assert_eq!(tsv(None, std::iter::empty::<&[Value]>()), "");
        assert_eq!(csv(&columns(&["a"]), &[]), "a\r\n");
    }
}
