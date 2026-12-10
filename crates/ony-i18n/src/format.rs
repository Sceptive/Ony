// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! `String(format:)` for the specifiers the interface text uses.

/// Fills `%@`, `%d` (and the other integer conversions), `%N$@` and `%%` from `args`, in
/// order or by position. The external tools' macros (`%Host%` and the rest) are left as
/// they are.
pub fn format(text: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut next = 0;
    let mut rest = text;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(stripped) = after.strip_prefix('%') {
            out.push('%');
            rest = stripped;
            continue;
        }
        if let Some(macro_len) = macro_token(after) {
            out.push('%');
            out.push_str(&after[..macro_len]);
            rest = &after[macro_len..];
            continue;
        }
        match spec(after) {
            Some((position, len)) => {
                let index = position.map(|p| p - 1).unwrap_or_else(|| {
                    next += 1;
                    next - 1
                });
                out.push_str(args.get(index).copied().unwrap_or(""));
                rest = &after[len..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The specifiers `text` consumes, as (argument position, conversion), sorted; for checking
/// that a translation reads the same arguments as English.
pub fn specifiers(text: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut sequential = 0;
    let mut rest = text;
    while let Some(i) = rest.find('%') {
        let after = &rest[i + 1..];
        if let Some(stripped) = after.strip_prefix('%') {
            rest = stripped;
            continue;
        }
        if let Some(macro_len) = macro_token(after) {
            rest = &after[macro_len..];
            continue;
        }
        match spec(after) {
            Some((position, len)) => {
                sequential += 1;
                let conversion = after[..len].trim_start_matches(|c: char| c.is_ascii_digit() || c == '$');
                found.push((position.unwrap_or(sequential), conversion.to_owned()));
                rest = &after[len..];
            }
            None => rest = after,
        }
    }
    found.sort();
    found
}

const MACROS: &[&str] = &["Host", "Hostname", "Username", "User", "Port", "Password", "Domain", "Name", "Description"];

/// The length of `Host%` and the like after a `%`.
fn macro_token(after: &str) -> Option<usize> {
    MACROS.iter().find(|m| after.starts_with(*m) && after[m.len()..].starts_with('%')).map(|m| m.len() + 1)
}

/// A specifier after `%`: its explicit position, and its length.
fn spec(after: &str) -> Option<(Option<usize>, usize)> {
    if macro_token(after).is_some() {
        return None;
    }
    let b = after.as_bytes();
    let mut i = 0;
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    let mut position = None;
    if digits > 0 && b.get(digits) == Some(&b'$') {
        position = after[..digits].parse::<usize>().ok().filter(|p| *p > 0);
        i = digits + 1;
    }
    for length in ["ll", "l", "q", "z", "h"] {
        if after[i..].starts_with(length) {
            i += length.len();
            break;
        }
    }
    match b.get(i) {
        Some(b'@' | b'd' | b'i' | b'u' | b'D' | b'U' | b's') => Some((position, i + 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_string_format() {
        assert_eq!(format("Delete \"%@\"?", &["web"]), "Delete \"web\"?");
        assert_eq!(
            format("Port %1$@ → %2$@: it was the %3$@ default.", &["22", "3389", "SSH2"]),
            "Port 22 → 3389: it was the SSH2 default."
        );
        assert_eq!(format("%2$@ before %1$@", &["a", "b"]), "b before a");
        assert_eq!(format("%@ copy %d", &["a", "2"]), "a copy 2");
        assert_eq!(format("%ld items, 50%% done", &["3"]), "3 items, 50% done");
        assert_eq!(format("ssh %Username%@%Host%", &[]), "ssh %Username%@%Host%");
    }

    #[test]
    fn reads_specifiers_by_position() {
        assert_eq!(specifiers("%@ and %d"), vec![(1, "@".into()), (2, "d".into())]);
        assert_eq!(specifiers("%2$@ %1$d"), vec![(1, "d".into()), (2, "@".into())]);
        assert_eq!(specifiers("%Username% 100%%"), vec![]);
    }
}
