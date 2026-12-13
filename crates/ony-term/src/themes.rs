// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! The terminal colour themes, mRemoteNXT's (`TerminalThemes.swift`), under the same names
//! so the `terminalTheme` preference carries over. "Implicit", the default, follows the
//! interface: the application gives it the background, text and cursor colours of its theme
//! ([`implicit`]), with xterm's colours on a dark background and mRemoteNXT's "macOS Light"
//! ones on a light background.

use crate::screen::{Rgb8, Theme};

/// The names, in the order the settings list them.
pub const THEME_NAMES: [&str; 6] = ["Implicit", "macOS Light", "Solarized Dark", "Dracula", "Nord", "Solarized Light"];

const SOLARIZED_ANSI: [u32; 16] = [
    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5, 0x002b36, 0xcb4b16, 0x586e75,
    0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
];

fn rgb(v: u32) -> Rgb8 {
    Rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn make(background: u32, foreground: u32, cursor: u32, ansi: [u32; 16]) -> Theme {
    Theme { background: rgb(background), foreground: rgb(foreground), cursor: rgb(cursor), ansi: ansi.map(rgb) }
}

/// The theme called `name`; "Implicit", and a name Ony does not know, with the interface's
/// colours (`background`, `foreground`, `cursor` as 0xRRGGBB).
pub fn theme_for(name: &str, background: u32, foreground: u32, cursor: u32) -> Theme {
    if THEME_NAMES[1..].contains(&name) {
        theme(name)
    } else {
        implicit(background, foreground, cursor)
    }
}

/// "Implicit" on the interface's colours. The ANSI colours are those of the interface's
/// theme, Tokyo Night or Tokyo Night Light, by the background's brightness.
pub fn implicit(background: u32, foreground: u32, cursor: u32) -> Theme {
    let channel = |shift: u32| ((background >> shift) & 0xff) as f32;
    let luma = 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0);
    let ansi = if luma < 128. { TOKYO_NIGHT_ANSI } else { TOKYO_NIGHT_LIGHT_ANSI }.map(rgb);
    Theme { background: rgb(background), foreground: rgb(foreground), cursor: rgb(cursor), ansi }
}

/// Tokyo Night's terminal colours and Tokyo Night Light's, by enkia (MIT,
/// https://github.com/enkia/tokyo-night-vscode-theme).
const TOKYO_NIGHT_ANSI: [u32; 16] = [
    0x363b54, 0xf7768e, 0x73daca, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0x787c99, 0x363b54, 0xf7768e, 0x73daca,
    0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xacb0d0,
];
const TOKYO_NIGHT_LIGHT_ANSI: [u32; 16] = [
    0x343b58, 0x8c4351, 0x33635c, 0x8f5e15, 0x2959aa, 0x7b43ba, 0x006c86, 0x707280, 0x343b58, 0x8c4351, 0x33635c,
    0x8f5e15, 0x2959aa, 0x7b43ba, 0x006c86, 0x707280,
];

const MACOS_LIGHT_ANSI: [u32; 16] = [
    0x000000, 0x990000, 0x00a600, 0x999900, 0x0000b2, 0xb200b2, 0x00a6b2, 0xbfbfbf, 0x666666, 0xe50000, 0x00d900,
    0xe5e500, 0x0000ff, 0xe500e5, 0x00e5e5, 0xe5e5e5,
];

/// The theme called `name`; xterm's dark colours for "Implicit" and for a name Ony does not
/// know, when there is no interface to take colours from.
pub fn theme(name: &str) -> Theme {
    match name {
        "macOS Light" => make(0xf2f2f2, 0x000000, 0x000000, MACOS_LIGHT_ANSI),
        "Solarized Dark" => make(0x002b36, 0x839496, 0x93a1a1, SOLARIZED_ANSI),
        "Dracula" => make(
            0x282a36,
            0xf8f8f2,
            0xf8f8f2,
            [
                0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2, 0x6272a4, 0xff6e6e,
                0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
            ],
        ),
        "Nord" => make(
            0x2e3440,
            0xd8dee9,
            0xd8dee9,
            [
                0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0, 0x4c566a, 0xbf616a,
                0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
            ],
        ),
        "Solarized Light" => make(0xfdf6e3, 0x657b83, 0x586e75, SOLARIZED_ANSI),
        _ => Theme::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_resolve_and_unknown_is_implicit() {
        assert_eq!(theme("Dracula").background, Rgb8(0x28, 0x2a, 0x36));
        assert_eq!(theme("Solarized Light").ansi[1], Rgb8(0xdc, 0x32, 0x2f));
        assert_eq!(theme("No such"), Theme::default());
        let light = theme_for("Implicit", 0xe6e7ed, 0x343b59, 0x343b59);
        assert_eq!(light.background, Rgb8(0xe6, 0xe7, 0xed));
        assert_eq!(light.ansi, TOKYO_NIGHT_LIGHT_ANSI.map(rgb), "light background, Tokyo Night Light");
        let dark = theme_for("Implicit", 0x1a1b26, 0xc0caf5, 0xc0caf5);
        assert_eq!(dark.ansi, TOKYO_NIGHT_ANSI.map(rgb), "dark background, Tokyo Night");
        assert_eq!(theme_for("Dracula", 0xffffff, 0, 0), theme("Dracula"), "only Implicit follows the interface");
        for n in THEME_NAMES {
            let _ = theme(n);
        }
    }
}
