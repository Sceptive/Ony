// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Apple's `.strings` format: `"key" = "value";`, with `/* */` and `//` comments.

use std::fmt;

/// Where and why a table does not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: &'static str,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

struct Reader<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    line: usize,
}

impl Reader<'_> {
    fn next(&mut self) -> Option<char> {
        let c = self.chars.next();
        if c == Some('\n') {
            self.line += 1;
        }
        c
    }

    fn fail<T>(&self, message: &'static str) -> Result<T, ParseError> {
        Err(ParseError { line: self.line, message })
    }

    /// Skips whitespace and comments.
    fn skip(&mut self) -> Result<(), ParseError> {
        loop {
            match self.chars.peek() {
                Some(c) if c.is_whitespace() || *c == '\u{feff}' => {
                    self.next();
                }
                Some('/') => {
                    self.next();
                    match self.next() {
                        Some('/') => while !matches!(self.next(), Some('\n') | None) {},
                        Some('*') => {
                            let mut star = false;
                            loop {
                                match self.next() {
                                    Some('/') if star => break,
                                    Some(c) => star = c == '*',
                                    None => return self.fail("unterminated comment"),
                                }
                            }
                        }
                        _ => return self.fail("unexpected '/'"),
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn quoted(&mut self) -> Result<String, ParseError> {
        if self.next() != Some('"') {
            return self.fail("expected '\"'");
        }
        let mut s = String::new();
        loop {
            match self.next() {
                Some('"') => return Ok(s),
                Some('\\') => match self.next() {
                    Some('n') => s.push('\n'),
                    Some('t') => s.push('\t'),
                    Some('r') => s.push('\r'),
                    Some('U' | 'u') => {
                        let hex: String = (0..4).filter_map(|_| self.next()).collect();
                        match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            Some(c) => s.push(c),
                            None => return self.fail("bad \\U escape"),
                        }
                    }
                    Some(c) => s.push(c),
                    None => return self.fail("unterminated string"),
                },
                Some(c) => s.push(c),
                None => return self.fail("unterminated string"),
            }
        }
    }
}

/// The pairs of a table, in file order.
pub fn parse(text: &str) -> Result<Vec<(String, String)>, ParseError> {
    let mut r = Reader { chars: text.chars().peekable(), line: 1 };
    let mut out = Vec::new();
    loop {
        r.skip()?;
        if r.chars.peek().is_none() {
            return Ok(out);
        }
        let key = r.quoted()?;
        r.skip()?;
        if r.next() != Some('=') {
            return r.fail("expected '='");
        }
        r.skip()?;
        let value = r.quoted()?;
        r.skip()?;
        if r.next() != Some(';') {
            return r.fail("expected ';'");
        }
        out.push((key, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_comments_escapes_and_lines() {
        let text = "/* a */\n\"A\" = \"one \\\"two\\\"\\n\\U00e9\";\n// b\n\"B\"=\"x\ny\";";
        assert_eq!(parse(text).unwrap(), vec![("A".into(), "one \"two\"\né".into()), ("B".into(), "x\ny".into())]);
    }

    #[test]
    fn names_the_line_it_fails_on() {
        assert_eq!(parse("\"A\" = \"x\";\n\"B\" \"y\";").unwrap_err().line, 2);
    }
}
