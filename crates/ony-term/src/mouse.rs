// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Mouse reports for programs that ask for the mouse (vim, htop, tmux): xterm's encodings,
//! the SGR one (`ESC [ < b ; x ; y M`) and the original one, which stops at column 223.

use alacritty_terminal::term::TermMode;

use crate::keys::Modifiers;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    /// Motion with no button held.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Press,
    Release,
    Motion,
}

/// What the program asked to be told about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reporting {
    /// Presses and releases.
    pub clicks: bool,
    /// Motion while a button is held.
    pub drags: bool,
    /// All motion.
    pub motion: bool,
    pub sgr: bool,
}

impl Reporting {
    pub fn from_mode(mode: TermMode) -> Reporting {
        Reporting {
            clicks: mode.intersects(TermMode::MOUSE_MODE),
            drags: mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
            motion: mode.contains(TermMode::MOUSE_MOTION),
            sgr: mode.contains(TermMode::SGR_MOUSE),
        }
    }

    pub fn active(&self) -> bool {
        self.clicks
    }
}

/// The bytes for one event at a cell (counted from 0), or none when the program did not ask
/// for it or the original encoding cannot say where.
pub fn encode(
    reporting: Reporting,
    button: Button,
    action: Action,
    column: usize,
    line: usize,
    held: Option<Button>,
    m: Modifiers,
) -> Option<Vec<u8>> {
    if !reporting.clicks {
        return None;
    }
    if action == Action::Motion {
        let wanted = if held.is_some() { reporting.drags } else { reporting.motion };
        if !wanted {
            return None;
        }
    }
    let shown = if action == Action::Motion { held.unwrap_or(Button::None) } else { button };
    let mut code: u32 = match shown {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::None => 3,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    if m.shift {
        code += 4;
    }
    if m.alt {
        code += 8;
    }
    if m.control {
        code += 16;
    }
    if action == Action::Motion {
        code += 32;
    }
    let (x, y) = (column + 1, line + 1);
    if reporting.sgr {
        let last = if action == Action::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{x};{y}{last}").into_bytes());
    }
    // The original encoding has no release of a particular button, and no wheel release.
    if action == Action::Release {
        if matches!(button, Button::WheelUp | Button::WheelDown) {
            return None;
        }
        code = (code & !3) | 3;
    }
    if x > 223 || y > 223 {
        return None;
    }
    Some(vec![0x1b, b'[', b'M', (32 + code) as u8, (32 + x) as u8, (32 + y) as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Reporting = Reporting { clicks: true, drags: true, motion: false, sgr: true };

    #[test]
    fn sgr_press_release_and_drag() {
        let m = Modifiers::default();
        assert_eq!(encode(ALL, Button::Left, Action::Press, 4, 9, None, m).unwrap(), b"\x1b[<0;5;10M");
        assert_eq!(encode(ALL, Button::Left, Action::Release, 4, 9, None, m).unwrap(), b"\x1b[<0;5;10m");
        assert_eq!(encode(ALL, Button::Left, Action::Motion, 5, 9, Some(Button::Left), m).unwrap(), b"\x1b[<32;6;10M");
        let ctrl = Modifiers { control: true, ..Default::default() };
        assert_eq!(encode(ALL, Button::WheelDown, Action::Press, 0, 0, None, ctrl).unwrap(), b"\x1b[<81;1;1M");
        assert!(encode(ALL, Button::None, Action::Motion, 1, 1, None, m).is_none());
    }

    #[test]
    fn original_encoding() {
        let r = Reporting { sgr: false, ..ALL };
        let m = Modifiers::default();
        assert_eq!(encode(r, Button::Right, Action::Press, 0, 0, None, m).unwrap(), vec![0x1b, b'[', b'M', 34, 33, 33]);
        assert_eq!(
            encode(r, Button::Right, Action::Release, 0, 0, None, m).unwrap(),
            vec![0x1b, b'[', b'M', 35, 33, 33]
        );
        assert!(encode(r, Button::Left, Action::Press, 300, 0, None, m).is_none());
        assert!(encode(Reporting::default(), Button::Left, Action::Press, 0, 0, None, m).is_none());
    }
}
