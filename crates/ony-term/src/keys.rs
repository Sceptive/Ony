// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Keys and pasted text as the bytes a terminal program expects (xterm's encoding, which is
//! what TERM=xterm-256color promises). Independent of the interface toolkit: the interface
//! turns its key events into [`Key`] and [`Modifiers`].

/// A key that is not text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1 to F12.
    F(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Named(Named),
    /// What the key types, with the layout applied but without Control: "a", "A", "é", " ".
    Text(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    /// Option on a Mac, Alt elsewhere. Sends ESC before the key when `alt_is_meta`.
    pub alt: bool,
    pub control: bool,
}

/// The terminal modes that change what keys send.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM: arrows send `ESC O A` rather than `ESC [ A`.
    pub app_cursor: bool,
    /// Option/Alt as Meta (mRemoteNXT's `optionAsMetaKey`).
    pub alt_is_meta: bool,
}

/// The bytes for one key press, or `None` for a key that sends nothing.
pub fn encode(key: &Key, m: Modifiers, modes: Modes) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match key {
        Key::Named(n) => named(*n, m, modes, &mut out),
        Key::Text(t) => {
            if t.is_empty() {
                return None;
            }
            if m.alt && modes.alt_is_meta {
                out.push(0x1b);
            }
            match (m.control, control_byte(t)) {
                (true, Some(b)) => out.push(b),
                _ => out.extend_from_slice(t.as_bytes()),
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Control plus a character: the C0 control code, as a VT100 keyboard makes it.
fn control_byte(t: &str) -> Option<u8> {
    let mut chars = t.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 - b'a' + 1,
        '@' | ' ' | '2' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// xterm's modifier parameter: 1 + Shift + 2·Alt + 4·Control, or `None` for no modifier.
fn param(m: Modifiers) -> Option<u8> {
    let p = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
    (p > 1).then_some(p)
}

fn named(n: Named, m: Modifiers, modes: Modes, out: &mut Vec<u8>) {
    let meta = |out: &mut Vec<u8>| {
        if m.alt && modes.alt_is_meta {
            out.push(0x1b);
        }
    };
    match n {
        Named::Enter => {
            meta(out);
            out.push(b'\r');
        }
        Named::Backspace => {
            meta(out);
            out.push(if m.control { 0x08 } else { 0x7f });
        }
        Named::Tab if m.shift => out.extend_from_slice(b"\x1b[Z"),
        Named::Tab => {
            meta(out);
            out.push(b'\t');
        }
        Named::Escape => {
            meta(out);
            out.push(0x1b);
        }
        Named::Up | Named::Down | Named::Right | Named::Left | Named::Home | Named::End => {
            let letter = match n {
                Named::Up => b'A',
                Named::Down => b'B',
                Named::Right => b'C',
                Named::Left => b'D',
                Named::Home => b'H',
                _ => b'F',
            };
            match param(m) {
                Some(p) => out.extend_from_slice(format!("\x1b[1;{p}{}", letter as char).as_bytes()),
                None if modes.app_cursor => out.extend_from_slice(&[0x1b, b'O', letter]),
                None => out.extend_from_slice(&[0x1b, b'[', letter]),
            }
        }
        Named::PageUp | Named::PageDown | Named::Insert | Named::Delete => {
            let code = match n {
                Named::Insert => 2,
                Named::Delete => 3,
                Named::PageUp => 5,
                _ => 6,
            };
            tilde(code, m, out);
        }
        Named::F(k @ 1..=4) => {
            let letter = b"PQRS"[(k - 1) as usize];
            match param(m) {
                Some(p) => out.extend_from_slice(format!("\x1b[1;{p}{}", letter as char).as_bytes()),
                None => out.extend_from_slice(&[0x1b, b'O', letter]),
            }
        }
        Named::F(k @ 5..=12) => {
            let code = [15, 17, 18, 19, 20, 21, 23, 24][(k - 5) as usize];
            tilde(code, m, out);
        }
        Named::F(_) => {}
    }
}

fn tilde(code: u8, m: Modifiers, out: &mut Vec<u8>) {
    match param(m) {
        Some(p) => out.extend_from_slice(format!("\x1b[{code};{p}~").as_bytes()),
        None => out.extend_from_slice(format!("\x1b[{code}~").as_bytes()),
    }
}

/// Pasted text. With bracketed paste on, the program is told where the paste starts and ends,
/// and an ESC inside it is dropped, so that pasted text cannot end the bracket early and run
/// as typed commands. Line breaks become CR, as a typed Enter.
pub fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let inner: String = normalized.chars().filter(|&c| c != '\x1b').collect();
        format!("\x1b[200~{inner}\x1b[201~").into_bytes()
    } else {
        normalized.into_bytes()
    }
}
