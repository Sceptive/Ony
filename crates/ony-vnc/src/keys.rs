// SPDX-License-Identifier: GPL-2.0-or-later
// Ony — after mRemoteNXT's App/VNCView.swift (the keyboard: flagsChanged, handleKey,
// releaseInput and the keysym tables)
// mRemoteNXT — Copyright (c) 2026 Razvan Cremenescu

//! Keys to X11 keysyms, which is how RFB names every key (RFC 6143, 7.5.4).
//!
//! Modifiers go out as keys of their own as they change. A key that types no character goes
//! by name (Return, the arrows, F1…); any other goes as the character it types, or, held with
//! Ctrl (or Command toward a Mac), as the key's own character, which is how a shortcut is
//! read. Each press is remembered with the keysym it sent, so its release names the same key
//! even when the modifiers changed in between, and everything still held can be let go when
//! the tab loses the keyboard.
//!
//! Toward a Mac (Screen Sharing), Command goes as Command (Super); toward anything else it
//! stands in for Ctrl, as in RDP, and the app says which Command key counts
//! ([`Modifiers::redirected_command`]).
//!
//! The Mac's keys come with their key codes (`mac_key`); elsewhere GPUI names them
//! (`named_key`), with the same rules.

use std::collections::HashMap;

/// X11 keysyms (keysymdef.h) of the keys sent by name.
pub mod keysym {
    pub const BACKSPACE: u32 = 0xff08;
    pub const TAB: u32 = 0xff09;
    pub const RETURN: u32 = 0xff0d;
    pub const ESCAPE: u32 = 0xff1b;
    pub const HOME: u32 = 0xff50;
    pub const LEFT: u32 = 0xff51;
    pub const UP: u32 = 0xff52;
    pub const RIGHT: u32 = 0xff53;
    pub const DOWN: u32 = 0xff54;
    pub const PAGE_UP: u32 = 0xff55;
    pub const PAGE_DOWN: u32 = 0xff56;
    pub const END: u32 = 0xff57;
    pub const INSERT: u32 = 0xff63;
    pub const MENU: u32 = 0xff67;
    pub const KP_ENTER: u32 = 0xff8d;
    pub const F1: u32 = 0xffbe;
    pub const SHIFT_L: u32 = 0xffe1;
    pub const CONTROL_L: u32 = 0xffe3;
    pub const ALT_L: u32 = 0xffe9;
    pub const SUPER_L: u32 = 0xffeb;
    pub const DELETE: u32 = 0xffff;
}

/// The modifiers held with a key, as the app reads them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub control: bool,
    pub shift: bool,
    /// Option on a Mac, Alt elsewhere.
    pub option: bool,
    /// Command on a Mac. Elsewhere the system's own key (Windows, Super), which never
    /// reaches a session: leave it false.
    pub command: bool,
    /// A Command key held that stands in for Ctrl, by Settings' choice of which.
    pub redirected_command: bool,
}

/// One key event, sent as keysyms: (keysym, down).
pub type Keys = Vec<(u32, bool)>;

/// What identifies a key between its press and its release.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum KeyId {
    Code(u16),
    Name(String),
}

/// The input as the server last heard it.
#[derive(Default, Debug)]
pub struct KeyState {
    ctrl: bool,
    shift: bool,
    alt: bool,
    super_: bool,
    pressed: HashMap<KeyId, u32>,
}

const KVK_DELETE: u16 = 51;

impl KeyState {
    fn set(out: &mut Keys, state: &mut bool, wanted: bool, keysym: u32) {
        if *state != wanted {
            out.push((keysym, wanted));
            *state = wanted;
        }
    }

    /// The modifiers changed (`flagsChanged`).
    pub fn modifiers_changed(&mut self, m: Modifiers, server_is_mac: bool) -> Keys {
        let mut out = Keys::new();
        let ctrl = m.control || (!server_is_mac && m.redirected_command);
        Self::set(&mut out, &mut self.ctrl, ctrl, keysym::CONTROL_L);
        Self::set(&mut out, &mut self.shift, m.shift, keysym::SHIFT_L);
        Self::set(&mut out, &mut self.alt, m.option, keysym::ALT_L);
        Self::set(&mut out, &mut self.super_, server_is_mac && m.command, keysym::SUPER_L);
        out
    }

    /// Lets go of every key and modifier the server still holds: the tab lost the keyboard,
    /// and their releases would go elsewhere.
    pub fn release_all(&mut self) -> Keys {
        let mut out: Keys = self.pressed.drain().map(|(_, k)| (k, false)).collect();
        out.sort_unstable();
        for (state, keysym) in [
            (&mut self.ctrl, keysym::CONTROL_L),
            (&mut self.shift, keysym::SHIFT_L),
            (&mut self.alt, keysym::ALT_L),
            (&mut self.super_, keysym::SUPER_L),
        ] {
            if std::mem::take(state) {
                out.push((keysym, false));
            }
        }
        out
    }

    /// Ctrl+Alt+Del, from the tab's menu, whatever is held.
    pub fn ctrl_alt_del() -> Keys {
        vec![
            (keysym::CONTROL_L, true),
            (keysym::ALT_L, true),
            (keysym::DELETE, true),
            (keysym::DELETE, false),
            (keysym::ALT_L, false),
            (keysym::CONTROL_L, false),
        ]
    }

    fn release(&mut self, id: &KeyId) -> Keys {
        self.pressed.remove(id).map(|k| vec![(k, false)]).unwrap_or_default()
    }

    /// Ctrl is down on the server; Alt may not be, after a character Option composed let go
    /// of it.
    fn ctrl_alt_delete(&self) -> Keys {
        let mut out = Keys::new();
        if !self.alt {
            out.push((keysym::ALT_L, true));
        }
        out.extend([(keysym::DELETE, true), (keysym::DELETE, false)]);
        if !self.alt {
            out.push((keysym::ALT_L, false));
        }
        out
    }

    fn press(&mut self, id: KeyId, keysym: u32) -> Keys {
        // A press still held (key repeat) is sent again, as keyboards do.
        self.pressed.insert(id, keysym);
        vec![(keysym, true)]
    }

    /// A Mac key (`handleKey`): its key code, what the layout types with it
    /// (`characters`, Option included; empty for a dead key) and what the key types alone
    /// (`charactersIgnoringModifiers`).
    pub fn mac_key(
        &mut self,
        code: u16,
        down: bool,
        m: Modifiers,
        characters: &str,
        characters_ignoring: &str,
        server_is_mac: bool,
    ) -> Keys {
        let id = KeyId::Code(code);
        if !down {
            return self.release(&id);
        }
        let command_to_server = if server_is_mac { m.command } else { m.redirected_command };
        // A Command key that stays with the Mac: whatever reaches the tab with it held was
        // not a menu shortcut, and typing the bare letter would be wrong.
        if m.command && !command_to_server {
            return Keys::new();
        }
        let ctrl_held = m.control || (!server_is_mac && command_to_server);
        // Ctrl+Option+Delete is the Mac spelling of Ctrl+Alt+Del, as in RDP: the Mac's
        // Delete is the PC's Backspace.
        if code == KVK_DELETE && ctrl_held && m.option {
            return self.ctrl_alt_delete();
        }
        if let Some(k) = mac_code_keysym(code) {
            return self.press(id, k);
        }
        // A shortcut goes by the key's own character (Ctrl+C, Command+C toward a Mac);
        // typing by the character the layout produces, Option included.
        let shortcut = ctrl_held || (server_is_mac && m.command);
        let chars = if shortcut { characters_ignoring } else { characters };
        let Some(k) = chars.chars().next().and_then(char_keysym) else { return Keys::new() };
        let mut out = Keys::new();
        // A character Option composed goes as itself; Alt held on the server would turn it
        // into a shortcut there. modifiers_changed sends Alt again when Option is next
        // pressed; a duplicate release is harmless, a stuck Alt is not.
        if !shortcut && self.alt && m.option && characters != characters_ignoring {
            out.push((keysym::ALT_L, false));
            self.alt = false;
        }
        out.extend(self.press(id, k));
        out
    }

    /// A key named by GPUI (Windows, Linux): its name ("a", "enter", "f5") and what the
    /// layout types with it (GPUI's `key_char`; empty when it types nothing).
    pub fn named_key(&mut self, name: &str, down: bool, m: Modifiers, text: &str, server_is_mac: bool) -> Keys {
        let id = KeyId::Name(name.to_owned());
        if !down {
            return self.release(&id);
        }
        let ctrl_held = m.control || (!server_is_mac && m.redirected_command);
        if let Some(k) = name_keysym(name) {
            return self.press(id, k);
        }
        // AltGr, which Windows reports as Ctrl and Alt held: the character it composes goes
        // as itself, without the two the server would read as a shortcut.
        let altgr = m.control && m.option && !text.is_empty() && !text.eq_ignore_ascii_case(name);
        let shortcut = (ctrl_held || (server_is_mac && m.command)) && !altgr;
        let chars = if shortcut { name } else { text };
        let k = match chars {
            "space" => Some(0x20),
            c => {
                let mut it = c.chars();
                match (it.next(), it.next()) {
                    (Some(ch), None) => char_keysym(ch),
                    _ => None,
                }
            }
        };
        let Some(k) = k else { return Keys::new() };
        let mut out = Keys::new();
        if altgr {
            if self.ctrl {
                out.push((keysym::CONTROL_L, false));
                self.ctrl = false;
            }
            if self.alt {
                out.push((keysym::ALT_L, false));
                self.alt = false;
            }
        } else if !shortcut && self.alt && m.option && !text.is_empty() && !text.eq_ignore_ascii_case(name) {
            out.push((keysym::ALT_L, false));
            self.alt = false;
        }
        out.extend(self.press(id, k));
        out
    }
}

/// Keys that type no character, by macOS key code.
pub fn mac_code_keysym(code: u16) -> Option<u32> {
    use keysym::*;
    Some(match code {
        36 => RETURN,
        76 => KP_ENTER,
        51 => BACKSPACE, // Delete, the PC's Backspace
        117 => DELETE,   // forward Delete
        48 => TAB,
        53 => ESCAPE,
        123 => LEFT,
        126 => UP,
        124 => RIGHT,
        125 => DOWN,
        115 => HOME,
        119 => END,
        116 => PAGE_UP,
        121 => PAGE_DOWN,
        114 => INSERT, // Help, where PC keyboards have Insert
        122 => F1,
        120 => F1 + 1,
        99 => F1 + 2,
        118 => F1 + 3,
        96 => F1 + 4,
        97 => F1 + 5,
        98 => F1 + 6,
        100 => F1 + 7,
        101 => F1 + 8,
        109 => F1 + 9,
        103 => F1 + 10,
        111 => F1 + 11,
        _ => return None,
    })
}

/// Keys that type no character, by GPUI's name. Ony: added for the systems that name keys.
pub fn name_keysym(name: &str) -> Option<u32> {
    use keysym::*;
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then(|| F1 + n - 1);
    }
    Some(match name {
        "enter" => RETURN,
        "backspace" => BACKSPACE,
        "delete" => DELETE,
        "tab" => TAB,
        "escape" => ESCAPE,
        "left" => LEFT,
        "up" => UP,
        "right" => RIGHT,
        "down" => DOWN,
        "home" => HOME,
        "end" => END,
        "pageup" => PAGE_UP,
        "pagedown" => PAGE_DOWN,
        "insert" => INSERT,
        "menu" => MENU,
        _ => return None,
    })
}

/// A character's keysym: Latin-1 as itself, the rest of Unicode as 0x01000000 plus the code
/// point. None for control characters and the Mac's function-key characters.
pub fn char_keysym(c: char) -> Option<u32> {
    let v = c as u32;
    match v {
        0x20..=0x7E | 0xA0..=0xFF => Some(v),
        0xF700..=0xF8FF => None,
        0x100.. => Some(0x0100_0000 | v),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::keysym::*;
    use super::*;

    fn ctrl() -> Modifiers {
        Modifiers { control: true, ..Default::default() }
    }
    fn command() -> Modifiers {
        Modifiers { command: true, redirected_command: true, ..Default::default() }
    }

    #[test]
    fn characters_and_named_keys() {
        assert_eq!(char_keysym('a'), Some(0x61));
        assert_eq!(char_keysym('é'), Some(0xE9));
        assert_eq!(char_keysym('€'), Some(0x0100_20AC));
        assert_eq!(char_keysym('\u{F700}'), None, "the Mac's Up arrow character");
        assert_eq!(char_keysym('\r'), None);
        assert_eq!(name_keysym("f12"), Some(0xffc9));
        assert_eq!(name_keysym("f25"), None);
        assert_eq!(mac_code_keysym(111), Some(0xffc9));
    }

    #[test]
    fn a_release_names_the_key_its_press_sent() {
        let mut k = KeyState::default();
        let shift = Modifiers { shift: true, ..Default::default() };
        assert_eq!(k.mac_key(0, true, shift, "A", "a", false), [(0x41, true)]);
        assert_eq!(k.mac_key(0, false, Modifiers::default(), "a", "a", false), [(0x41, false)]);
        assert_eq!(k.mac_key(0, false, Modifiers::default(), "a", "a", false), []);
    }

    #[test]
    fn command_is_ctrl_except_toward_a_mac() {
        let mut k = KeyState::default();
        assert_eq!(k.modifiers_changed(command(), false), [(CONTROL_L, true)]);
        assert_eq!(k.mac_key(8, true, command(), "c", "c", false), [(0x63, true)]);
        let mut mac = KeyState::default();
        assert_eq!(mac.modifiers_changed(command(), true), [(SUPER_L, true)]);
        assert_eq!(mac.mac_key(8, true, command(), "c", "c", true), [(0x63, true)]);
        // A Command key Settings keeps for the Mac sends nothing.
        let kept = Modifiers { command: true, ..Default::default() };
        let mut k = KeyState::default();
        assert_eq!(k.modifiers_changed(kept, false), []);
        assert_eq!(k.mac_key(8, true, kept, "c", "c", false), []);
    }

    #[test]
    fn a_shortcut_goes_by_the_keys_own_character() {
        let mut k = KeyState::default();
        k.modifiers_changed(ctrl(), false);
        // Ctrl+C: AppKit's characters is the control character; the key's own is c.
        assert_eq!(k.mac_key(8, true, ctrl(), "\u{3}", "c", false), [(0x63, true)]);
        assert_eq!(k.named_key("c", true, ctrl(), "", false), [(0x63, true)]);
    }

    #[test]
    fn ctrl_option_delete_is_ctrl_alt_del() {
        let mut k = KeyState::default();
        let m = Modifiers { control: true, option: true, ..Default::default() };
        k.modifiers_changed(m, false);
        assert_eq!(k.mac_key(51, true, m, "", "", false), [(DELETE, true), (DELETE, false)]);
    }

    #[test]
    fn a_character_option_composes_goes_without_alt() {
        let mut k = KeyState::default();
        let m = Modifiers { option: true, ..Default::default() };
        assert_eq!(k.modifiers_changed(m, false), [(ALT_L, true)]);
        assert_eq!(k.mac_key(35, true, m, "π", "p", false), [(ALT_L, false), (0x0100_03C0, true)]);
        // Option+Return types nothing of its own: Alt stays.
        assert_eq!(k.modifiers_changed(m, false), [(ALT_L, true)]);
        assert_eq!(k.mac_key(36, true, m, "\r", "\r", false), [(RETURN, true)]);
    }

    #[test]
    fn altgr_types_its_character_without_ctrl_and_alt() {
        let mut k = KeyState::default();
        let m = Modifiers { control: true, option: true, ..Default::default() };
        k.modifiers_changed(m, false);
        assert_eq!(k.named_key("q", true, m, "@", false), [(CONTROL_L, false), (ALT_L, false), (0x40, true)]);
        // Ctrl+Alt+T, a shortcut: the key's own character, both held.
        let mut k = KeyState::default();
        k.modifiers_changed(m, false);
        assert_eq!(k.named_key("t", true, m, "", false), [(0x74, true)]);
    }

    #[test]
    fn named_keys_type_what_the_layout_types() {
        let mut k = KeyState::default();
        let shift = Modifiers { shift: true, ..Default::default() };
        assert_eq!(k.named_key("2", true, shift, "\"", false), [(0x22, true)]);
        assert_eq!(k.named_key("2", false, Modifiers::default(), "", false), [(0x22, false)]);
        assert_eq!(k.named_key("space", true, Modifiers::default(), " ", false), [(0x20, true)]);
        assert_eq!(k.named_key("enter", true, Modifiers::default(), "\n", false), [(RETURN, true)]);
    }

    #[test]
    fn everything_held_is_let_go() {
        let mut k = KeyState::default();
        let m = Modifiers { control: true, shift: true, ..Default::default() };
        k.modifiers_changed(m, false);
        k.named_key("a", true, m, "", false);
        assert_eq!(k.release_all(), [(0x61, false), (CONTROL_L, false), (SHIFT_L, false)]);
        assert_eq!(k.release_all(), []);
    }
}
