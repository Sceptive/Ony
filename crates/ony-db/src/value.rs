// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! A value in a result, whatever engine it came from.

use std::borrow::Cow;
use std::fmt::Write;

/// A cell. Exact numbers that do not fit a float (`decimal`, `numeric`, Oracle's `NUMBER`)
/// and dates and times are kept as the text the engine gives, so nothing is rounded or moved
/// to another time zone on the way to the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Decimal(String),
    Text(String),
    Bytes(Vec<u8>),
    /// A date, time or timestamp, as ISO 8601 text.
    Temporal(String),
}

/// The most bytes of a binary value shown before "…".
const BYTES_SHOWN: usize = 64;

impl Value {
    /// The value as the grid shows it. NULL is `NULL`, which a text value of that spelling
    /// can only be told from by [`Value::is_null`]: the grid draws the two differently.
    pub fn display(&self) -> Cow<'_, str> {
        match self {
            Value::Null => Cow::Borrowed("NULL"),
            Value::Bool(b) => Cow::Borrowed(if *b { "true" } else { "false" }),
            Value::Int(i) => Cow::Owned(i.to_string()),
            Value::Float(f) => Cow::Owned(f.to_string()),
            Value::Decimal(s) | Value::Text(s) | Value::Temporal(s) => Cow::Borrowed(s),
            Value::Bytes(b) => {
                let mut out = String::with_capacity(2 + 2 * b.len().min(BYTES_SHOWN) + 1);
                out.push_str("0x");
                for byte in b.iter().take(BYTES_SHOWN) {
                    let _ = write!(out, "{byte:02X}");
                }
                if b.len() > BYTES_SHOWN {
                    out.push('…');
                }
                Cow::Owned(out)
            }
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_show_as_the_grid_draws_them() {
        assert_eq!(Value::Null.display(), "NULL");
        assert_eq!(Value::Bool(true).display(), "true");
        assert_eq!(Value::Int(-42).display(), "-42");
        assert_eq!(Value::Float(1.5).display(), "1.5");
        assert_eq!(Value::Decimal("12345678901234567890.12".into()).display(), "12345678901234567890.12");
        assert_eq!(Value::Temporal("2026-12-13T09:30:00".into()).display(), "2026-12-13T09:30:00");
        assert_eq!(Value::Bytes(vec![0xde, 0xad, 0x01]).display(), "0xDEAD01");
    }

    #[test]
    fn a_long_binary_value_is_cut_short() {
        let shown = Value::Bytes(vec![0xab; 1000]).display().into_owned();
        assert_eq!(shown.len(), 2 + 2 * BYTES_SHOWN + '…'.len_utf8());
        assert!(shown.ends_with('…'));
    }

    #[test]
    fn null_and_the_text_null_are_told_apart() {
        assert!(Value::Null.is_null());
        assert!(!Value::Text("NULL".into()).is_null());
    }
}
