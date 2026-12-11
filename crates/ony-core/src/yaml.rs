// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! How a string becomes a YAML scalar.
//!
//! Every value in a `.ony` file is a string, and the reader never interprets types, so a plain
//! unquoted scalar is safe: `Port: 22` reads back as `"22"`, exactly as the same attribute reads
//! from `confCons.xml`. That is what lets the file stay pleasant to read instead of quoting every
//! number. The rule here decides when plain is *not* safe. See `docs/ONY_FORMAT.md`.

use std::borrow::Cow;

/// Characters a plain scalar may not begin with. Some of them (`-`, `?`, `:`) only matter when a
/// space follows, and others only in flow context, but refusing them outright costs a pair of
/// quotes and saves having to be right about which.
const LEADERS: &[char] =
    &['-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`', '='];

/// YAML's plain spellings of "nothing". This reader would hand them back as the strings they are,
/// but another tool reading a `.ony` file would turn them into a null and appear to lose the
/// attribute, so they are quoted.
const NULLISH: [&str; 4] = ["~", "null", "Null", "NULL"];

/// The document markers. Plain, at the start of a line, they would end the document; our scalars
/// are always indented, but a key is the first thing on its line and that is close enough to
/// warrant the quotes.
const MARKERS: [&str; 2] = ["---", "..."];

/// `s` as a YAML scalar: plain when it reads back unchanged, double-quoted when it would not.
pub(crate) fn scalar(s: &str) -> Cow<'_, str> {
    if is_plain(s) {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(quoted(s))
    }
}

fn is_plain(s: &str) -> bool {
    if s.is_empty() || NULLISH.contains(&s) || MARKERS.contains(&s) {
        return false;
    }
    let mut chars = s.chars();
    // `s` is not empty, so both of these are there.
    let first = chars.next().unwrap_or(' ');
    let last = s.chars().next_back().unwrap_or(' ');
    if first.is_whitespace() || LEADERS.contains(&first) {
        return false;
    }
    if last.is_whitespace() || last == ':' {
        return false;
    }
    // A comment or a mapping would start inside the value.
    if s.contains(": ") || s.contains(" #") {
        return false;
    }
    !s.chars().any(|c| c.is_control() || c == '\u{FEFF}')
}

fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            // Everything left that a plain scalar refuses. All of them are below U+10000, so
            // YAML's four-digit \u escape is enough.
            c if c.is_control() || c == '\u{FEFF}' => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_where_it_is_safe() {
        for s in ["a", "web-01", "22", "2.8", "true", "false", "10.0.0.5", "a b", "a-b", "x:y", "a#b", "SSH2"] {
            assert_eq!(scalar(s), *s, "{s:?} should be plain");
        }
    }

    #[test]
    fn quoted_where_plain_would_not_read_back() {
        for s in [
            "",
            " ",
            "a ",
            " a",
            "a:",
            "a: b",
            "a #b",
            "- a",
            "#c",
            "*r",
            "&a",
            "!t",
            "%y",
            "@x",
            "~",
            "null",
            "NULL",
            "---",
            "...",
            "\t",
            "\r\n",
            "a\u{FEFF}b",
            "\u{1}",
        ] {
            let out = scalar(s);
            assert!(out.starts_with('"') && out.ends_with('"'), "{s:?} should be quoted, got {out}");
        }
    }

    #[test]
    fn escapes_are_the_ones_yaml_knows() {
        assert_eq!(scalar("a\tb"), "\"a\\tb\"");
        assert_eq!(scalar("a\nb"), "\"a\\nb\"");
        assert_eq!(scalar("a\rb"), "\"a\\rb\"");
        // A quote or a backslash is only an indicator at the start, so these are plain; the
        // leading space is what forces the quoting that shows the escape.
        assert_eq!(scalar("a\"b"), "a\"b");
        assert_eq!(scalar(" a\"b"), "\" a\\\"b\"");
        assert_eq!(scalar(" a\\b"), "\" a\\\\b\"");
        assert_eq!(scalar("\u{FEFF}"), "\"\\uFEFF\"");
        assert_eq!(scalar("\u{0}"), "\"\\u0000\"");
    }

    #[test]
    fn text_passes_through_a_quoted_scalar_unchanged() {
        // Quoting is forced by the leading space, but the emoji and the accents are not escaped.
        assert_eq!(scalar(" héllo 😀"), "\" héllo 😀\"");
    }
}
