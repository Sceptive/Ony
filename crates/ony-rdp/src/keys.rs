// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Mac keys to what a Windows server reads, ported from mRemoteNXT's `RDPView.swift`
//! (`handleKey`, `flagsChanged`, the kVK tables and `KeyboardLayoutID`).
//!
//! Plain typing goes out as characters, so any Mac layout types what it shows, unless the
//! server has been told a Windows layout that matches the Mac's exactly; then it goes out as
//! key positions, which console programs such as PowerShell need. Shortcuts always go out
//! as positions: Windows reads a character event as text and ignores the modifiers held
//! with it, so Ctrl plus the character c would type a c. Command stands in for Ctrl.
//!
//! Not ported yet: typing a character through the Windows layout's own keys when the two
//! layouts only come close (`WindowsLayouts.swift`); such characters go out as characters.

use std::collections::HashSet;

/// Keys the engine sends by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialKey {
    Enter,
    Backspace,
    Tab,
    Escape,
    Space,
    Up,
    Down,
    Left,
    Right,
    Delete,
    Shift,
    Control,
    Alt,
    Command,
}

/// One thing to send to the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Special(SpecialKey, bool),
    Scancode { code: u8, extended: bool, down: bool },
    Unicode(u16, bool),
}

/// Which Command key stands in for Ctrl; the other stays the Mac's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CommandAsCtrl {
    #[default]
    Both,
    Left,
    Right,
}

impl CommandAsCtrl {
    pub fn from_pref(value: &str) -> CommandAsCtrl {
        match value {
            "left" => CommandAsCtrl::Left,
            "right" => CommandAsCtrl::Right,
            _ => CommandAsCtrl::Both,
        }
    }
}

/// The Mac's modifier keys, with the two Command keys told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub control: bool,
    pub shift: bool,
    pub option: bool,
    pub command: bool,
    pub left_command: bool,
    pub right_command: bool,
}

impl Modifiers {
    /// From `NSEvent.modifierFlags`, device bits included (NX_DEVICELCMDKEYMASK 0x08,
    /// NX_DEVICERCMDKEYMASK 0x10).
    pub fn from_ns_flags(raw: u64) -> Modifiers {
        Modifiers {
            shift: raw & (1 << 17) != 0,
            control: raw & (1 << 18) != 0,
            option: raw & (1 << 19) != 0,
            command: raw & (1 << 20) != 0,
            left_command: raw & 0x08 != 0,
            right_command: raw & 0x10 != 0,
        }
    }
}

/// How keys are sent, from Settings and the session.
#[derive(Clone, Copy, Debug, Default)]
pub struct KeySettings {
    /// Off: Option only types what the Mac layout puts on it, and never reaches the server as Alt.
    pub option_sends_alt: bool,
    pub command_as_ctrl: CommandAsCtrl,
    /// A Windows layout that matches the Mac's on both levels was announced: type by position.
    pub layout_exact: bool,
    /// The keyboard has the ISO shape (the extra key left of Z).
    pub iso: bool,
}

/// One key event from the Mac: its virtual key code and what it types.
#[derive(Clone, Debug, Default)]
pub struct MacKey {
    pub code: u16,
    pub down: bool,
    pub modifiers: Modifiers,
    /// `characters`: what the layout types, Option included. Empty for a dead key.
    pub characters: String,
    /// `charactersIgnoringModifiers`.
    pub characters_ignoring: String,
}

/// The modifiers as the server last heard them, and keys whose release must be swallowed.
#[derive(Default, Debug)]
pub struct KeyState {
    sent_ctrl: bool,
    sent_shift: bool,
    sent_alt: bool,
    tapped: HashSet<u16>,
}

const KVK_DELETE: u16 = 51;

impl KeyState {
    fn redirected_command(m: Modifiers, s: &KeySettings) -> bool {
        m.command
            && match s.command_as_ctrl {
                CommandAsCtrl::Both => true,
                CommandAsCtrl::Left => m.left_command,
                CommandAsCtrl::Right => m.right_command,
            }
    }

    /// The Mac's modifiers changed (`flagsChanged`).
    pub fn modifiers_changed(&mut self, m: Modifiers, s: &KeySettings) -> Vec<Action> {
        let mut out = Vec::new();
        let ctrl = m.control || Self::redirected_command(m, s);
        if ctrl != self.sent_ctrl {
            out.push(Action::Special(SpecialKey::Control, ctrl));
            self.sent_ctrl = ctrl;
        }
        if m.shift != self.sent_shift {
            out.push(Action::Special(SpecialKey::Shift, m.shift));
            self.sent_shift = m.shift;
        }
        let alt = m.option && s.option_sends_alt;
        if alt != self.sent_alt {
            out.push(Action::Special(SpecialKey::Alt, alt));
            self.sent_alt = alt;
        }
        out
    }

    /// Lets go of every modifier the server holds: the session lost the keyboard.
    pub fn release_all(&mut self) -> Vec<Action> {
        let m = Modifiers::default();
        self.tapped.clear();
        self.modifiers_changed(m, &KeySettings::default())
    }

    /// A key went down or up (`handleKey`).
    pub fn key(&mut self, e: &MacKey, s: &KeySettings) -> Vec<Action> {
        let mut out = Vec::new();
        let m = e.modifiers;
        let redirected = Self::redirected_command(m, s);
        // A Command key that does not stand in for Ctrl belongs to the Mac.
        if m.command && !redirected {
            return out;
        }
        let ctrl_held = m.control || redirected;
        // Ctrl+Option+Delete is the Mac spelling of Ctrl+Alt+Del.
        if e.code == KVK_DELETE && ctrl_held && m.option {
            if e.down {
                if !self.sent_alt {
                    out.push(Action::Special(SpecialKey::Alt, true));
                }
                out.push(Action::Special(SpecialKey::Delete, true));
                out.push(Action::Special(SpecialKey::Delete, false));
                if !self.sent_alt {
                    out.push(Action::Special(SpecialKey::Alt, false));
                }
            }
            return out;
        }
        if let Some(special) = special_key(e.code) {
            out.push(Action::Special(special, e.down));
            return out;
        }
        if let Some((code, extended)) = extra_key(e.code) {
            out.push(Action::Scancode { code, extended, down: e.down });
            return out;
        }
        // Shortcuts go out as positions.
        if ctrl_held {
            if let Some(code) = scancode(e.code, s.iso) {
                out.push(Action::Scancode { code, extended: false, down: e.down });
                return out;
            }
        }
        let option_composes = m.option && e.characters != e.characters_ignoring;
        if !e.down && self.tapped.remove(&e.code) {
            return out;
        }
        if s.layout_exact && !option_composes {
            if let Some(code) = scancode(e.code, s.iso) {
                out.push(Action::Scancode { code, extended: false, down: e.down });
                return out;
            }
        }
        // The character the layout produces, Option included. None: a dead key, whose
        // character comes with the next press.
        let Some(ch) = e.characters.chars().next() else { return out };
        // Alt is down on the server for Option; a composed character would arrive as an
        // accelerator. Let go of it for the character.
        if e.down && self.sent_alt && option_composes {
            out.push(Action::Special(SpecialKey::Alt, false));
            self.sent_alt = false;
        }
        let mut units = [0u16; 2];
        for unit in ch.encode_utf16(&mut units).iter() {
            out.push(Action::Unicode(*unit, e.down));
        }
        out
    }
}

/// macOS virtual key code to PC set-1 scancode for the main typing block, by position.
pub fn scancode(code: u16, iso: bool) -> Option<u8> {
    Some(match code {
        0 => 0x1E,
        11 => 0x30,
        8 => 0x2E,
        2 => 0x20,
        14 => 0x12,
        3 => 0x21,
        5 => 0x22,
        4 => 0x23,
        34 => 0x17,
        38 => 0x24,
        40 => 0x25,
        37 => 0x26,
        46 => 0x32,
        45 => 0x31,
        31 => 0x18,
        35 => 0x19,
        12 => 0x10,
        15 => 0x13,
        1 => 0x1F,
        17 => 0x14,
        32 => 0x16,
        9 => 0x2F,
        13 => 0x11,
        7 => 0x2D,
        16 => 0x15,
        6 => 0x2C,
        29 => 0x0B,
        18 => 0x02,
        19 => 0x03,
        20 => 0x04,
        21 => 0x05,
        23 => 0x06,
        22 => 0x07,
        26 => 0x08,
        28 => 0x09,
        25 => 0x0A,
        27 => 0x0C,
        24 => 0x0D,
        33 => 0x1A,
        30 => 0x1B,
        42 => 0x2B,
        41 => 0x27,
        39 => 0x28,
        // kVK_ANSI_Grave: on an ISO keyboard the extra key left of Z (the PC's 102nd key).
        50 => {
            if iso {
                0x56
            } else {
                0x29
            }
        }
        // kVK_ISO_Section: the key left of 1 on an ISO keyboard.
        10 => 0x29,
        43 => 0x33,
        47 => 0x34,
        44 => 0x35,
        _ => return None,
    })
}

/// Keys the engine sends by name.
pub fn special_key(code: u16) -> Option<SpecialKey> {
    Some(match code {
        36 | 76 => SpecialKey::Enter,
        51 => SpecialKey::Backspace,
        117 => SpecialKey::Delete,
        48 => SpecialKey::Tab,
        53 => SpecialKey::Escape,
        49 => SpecialKey::Space,
        126 => SpecialKey::Up,
        125 => SpecialKey::Down,
        123 => SpecialKey::Left,
        124 => SpecialKey::Right,
        _ => return None,
    })
}

/// Keys mRemoteNXT left out: function keys and the navigation block, as set-1 scancodes
/// (extended where Windows marks them so). Ony: added.
pub fn extra_key(code: u16) -> Option<(u8, bool)> {
    Some(match code {
        122 => (0x3B, false), // F1
        120 => (0x3C, false),
        99 => (0x3D, false),
        118 => (0x3E, false),
        96 => (0x3F, false),
        97 => (0x40, false),
        98 => (0x41, false),
        100 => (0x42, false),
        101 => (0x43, false),
        109 => (0x44, false), // F10
        103 => (0x57, false), // F11
        111 => (0x58, false), // F12
        115 => (0x47, true),  // Home
        119 => (0x4F, true),  // End
        116 => (0x49, true),  // Page Up
        121 => (0x51, true),  // Page Down
        114 => (0x52, true),  // Help, where PC keyboards have Insert
        _ => return None,
    })
}

/// How well a Windows layout matches the Mac's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// Every key of the base and Shift levels agrees.
    Exact,
    /// Letters and digits agree, some punctuation does not.
    Closest,
}

/// The Windows layout (KLID) for a macOS input source id (`com.apple.keylayout.<name>`),
/// as mRemoteNXT checked them. None: none close enough; typing goes out as characters.
pub fn klid_for_input_source(id: &str) -> Option<(u32, Match)> {
    use Match::*;
    let name = id.strip_prefix("com.apple.keylayout.")?;
    Some(match name {
        "US" | "ABC" | "USExtended" | "Australian" | "Canadian" | "Dutch" | "Brazilian" => (0x0000_0409, Exact),
        "ABC-India" => (0x0000_0409, Closest),
        "USInternational-PC" | "Brazilian-Pro" => (0x0002_0409, Exact),
        "Dvorak" | "DVORAK-QWERTYCMD" => (0x0001_0409, Exact),
        "Dvorak-Left" => (0x0003_0409, Exact),
        "Dvorak-Right" => (0x0004_0409, Exact),
        "Maori" => (0x0000_0481, Exact),
        "NewZealand" => (0x0000_0481, Closest),
        "Maltese" => (0x0000_043A, Closest),
        "British-PC" => (0x0000_0809, Exact),
        "British" => (0x0000_0809, Closest),
        "Irish" | "IrishExtended" => (0x0000_1809, Closest),
        "Welsh" => (0x0000_0452, Closest),
        "Canadian-CSA" => (0x0001_1009, Exact),
        "CanadianFrench-PC" => (0x0000_1009, Closest),
        "German" | "German-DIN-2137" | "ABC-QWERTZ" | "Austrian" => (0x0000_0407, Exact),
        "SwissGerman" => (0x0000_0807, Exact),
        "SwissFrench" => (0x0000_100C, Exact),
        "French" | "French-numerical" | "ABC-AZERTY" | "Belgian" => (0x0000_080C, Exact),
        "French-PC" => (0x0000_040C, Exact),
        "Italian-Pro" => (0x0000_0410, Exact),
        "Spanish-ISO" => (0x0000_040A, Exact),
        "Spanish" => (0x0000_040A, Closest),
        "LatinAmerican" => (0x0000_080A, Exact),
        "Portuguese" => (0x0000_0816, Closest),
        "Brazilian-ABNT2" => (0x0001_0416, Exact),
        "Swedish" | "Swedish-Pro" | "SwedishSami-PC" => (0x0000_041D, Exact),
        "Finnish" => (0x0000_040B, Exact),
        "FinnishExtended" => (0x0002_083B, Exact),
        "FinnishSami-PC" => (0x0001_083B, Exact),
        "Danish" => (0x0000_0406, Exact),
        "Norwegian" | "NorwegianExtended" | "NorwegianSami-PC" => (0x0000_0414, Closest),
        "Icelandic" => (0x0000_040F, Exact),
        "Faroese" => (0x0000_0438, Exact),
        "PolishPro" => (0x0000_0415, Exact),
        "Polish" => (0x0001_0415, Closest),
        "Czech" => (0x0000_0405, Exact),
        "Czech-QWERTY" => (0x0001_0405, Exact),
        "Slovak" => (0x0000_041B, Exact),
        "Slovak-QWERTY" => (0x0001_041B, Exact),
        "Hungarian" => (0x0000_040E, Exact),
        "Croatian-PC" => (0x0000_041A, Exact),
        "Romanian-Standard" => (0x0001_0418, Exact),
        "Romanian" => (0x0001_0418, Closest),
        "Albanian" => (0x0000_041C, Closest),
        "Estonian" => (0x0000_0425, Exact),
        "Lithuanian" => (0x0001_0427, Exact),
        "Lithuanian-LST1582" => (0x0002_0427, Closest),
        "Latvian" => (0x0001_0426, Closest),
        "Turkish-Standard" => (0x0001_041F, Exact),
        "Turkish" => (0x0001_041F, Closest),
        "Turkish-QWERTY-PC" => (0x0000_041F, Exact),
        "Turkish-QWERTY" => (0x0000_041F, Closest),
        "Azeri" => (0x0000_042C, Exact),
        "RussianWin" => (0x0000_0419, Exact),
        "Russian" => (0x0000_0419, Closest),
        "Russian-Phonetic" => (0x0002_0419, Exact),
        "Ukrainian-PC" => (0x0000_0422, Exact),
        "Ukrainian" => (0x0000_0422, Closest),
        "Byelorussian" => (0x0000_0423, Exact),
        "Bulgarian" => (0x0000_0402, Exact),
        "Bulgarian-Phonetic" => (0x0004_0402, Exact),
        "Serbian" => (0x0000_0C1A, Exact),
        "Macedonian" => (0x0000_042F, Closest),
        "Kazakh" => (0x0000_043F, Closest),
        "Greek" => (0x0000_0408, Exact),
        "GreekPolytonic" => (0x0006_0408, Closest),
        "Hebrew-PC" => (0x0000_040D, Exact),
        "Hebrew" => (0x0000_040D, Closest),
        "ArabicPC" | "Arabic" => (0x0000_0401, Closest),
        "Persian-ISIRI2901" => (0x0005_0429, Exact),
        "Persian" => (0x0005_0429, Closest),
        "Georgian-QWERTY" => (0x0001_0437, Exact),
        "Thai" => (0x0000_041E, Exact),
        "Thai-PattaChote" => (0x0001_041E, Exact),
        "Vietnamese" => (0x0000_042A, Exact),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;
    use SpecialKey::*;

    fn key(code: u16, down: bool, m: Modifiers, chars: &str, ignoring: &str) -> MacKey {
        MacKey { code, down, modifiers: m, characters: chars.into(), characters_ignoring: ignoring.into() }
    }

    fn settings() -> KeySettings {
        KeySettings { option_sends_alt: true, ..Default::default() }
    }

    #[test]
    fn command_stands_in_for_ctrl_and_shortcuts_go_by_position() {
        let mut k = KeyState::default();
        let s = settings();
        let cmd = Modifiers { command: true, left_command: true, ..Default::default() };
        assert_eq!(k.modifiers_changed(cmd, &s), vec![Special(Control, true)]);
        assert_eq!(k.key(&key(8, true, cmd, "c", "c"), &s), vec![Scancode { code: 0x2E, extended: false, down: true }]);
        assert_eq!(
            k.key(&key(8, false, cmd, "c", "c"), &s),
            vec![Scancode { code: 0x2E, extended: false, down: false }]
        );
        assert_eq!(k.modifiers_changed(Modifiers::default(), &s), vec![Special(Control, false)]);
    }

    #[test]
    fn a_command_key_kept_for_the_mac_sends_nothing() {
        let mut k = KeyState::default();
        let s = KeySettings { command_as_ctrl: CommandAsCtrl::Left, ..settings() };
        let right = Modifiers { command: true, right_command: true, ..Default::default() };
        assert_eq!(k.modifiers_changed(right, &s), vec![]);
        assert_eq!(k.key(&key(8, true, right, "c", "c"), &s), vec![]);
    }

    #[test]
    fn plain_typing_goes_as_characters_unless_the_layout_matches() {
        let mut k = KeyState::default();
        let s = settings();
        // Turkish Q: the key of i types ı.
        assert_eq!(k.key(&key(34, true, Modifiers::default(), "ı", "ı"), &s), vec![Unicode(0x0131, true)]);
        let exact = KeySettings { layout_exact: true, ..settings() };
        assert_eq!(
            k.key(&key(34, true, Modifiers::default(), "ı", "ı"), &exact),
            vec![Scancode { code: 0x17, extended: false, down: true }]
        );
    }

    #[test]
    fn option_composed_characters_let_go_of_alt() {
        let mut k = KeyState::default();
        let s = settings();
        let opt = Modifiers { option: true, ..Default::default() };
        assert_eq!(k.modifiers_changed(opt, &s), vec![Special(Alt, true)]);
        // German Mac: Option+L types @.
        assert_eq!(k.key(&key(37, true, opt, "@", "l"), &s), vec![Special(Alt, false), Unicode(0x40, true)]);
        assert_eq!(k.key(&key(37, false, opt, "@", "l"), &s), vec![Unicode(0x40, false)]);
        assert_eq!(k.modifiers_changed(Modifiers::default(), &s), vec![]);
    }

    #[test]
    fn ctrl_option_delete_is_ctrl_alt_del() {
        let mut k = KeyState::default();
        let s = KeySettings { option_sends_alt: false, ..settings() };
        let m = Modifiers { control: true, option: true, ..Default::default() };
        k.modifiers_changed(m, &s);
        assert_eq!(
            k.key(&key(51, true, m, "", ""), &s),
            vec![Special(Alt, true), Special(Delete, true), Special(Delete, false), Special(Alt, false)]
        );
        assert_eq!(k.key(&key(51, false, m, "", ""), &s), vec![]);
    }

    #[test]
    fn special_and_extra_keys() {
        let mut k = KeyState::default();
        let s = settings();
        assert_eq!(k.key(&key(36, true, Modifiers::default(), "\r", "\r"), &s), vec![Special(Enter, true)]);
        assert_eq!(k.key(&key(123, false, Modifiers::default(), "", ""), &s), vec![Special(Left, false)]);
        assert_eq!(
            k.key(&key(115, true, Modifiers::default(), "", ""), &s),
            vec![Scancode { code: 0x47, extended: true, down: true }]
        );
        assert_eq!(
            k.key(&key(122, true, Modifiers::default(), "", ""), &s),
            vec![Scancode { code: 0x3B, extended: false, down: true }]
        );
    }

    #[test]
    fn a_dead_key_waits_and_astral_characters_go_as_two_units() {
        let mut k = KeyState::default();
        let s = settings();
        assert_eq!(k.key(&key(33, true, Modifiers::default(), "", "´"), &s), vec![]);
        assert_eq!(
            k.key(&key(0, true, Modifiers::default(), "😀", "a"), &s),
            vec![Unicode(0xD83D, true), Unicode(0xDE00, true)]
        );
    }

    #[test]
    fn iso_keyboards_swap_the_two_keys_left_of_one_and_z() {
        assert_eq!(scancode(50, false), Some(0x29));
        assert_eq!(scancode(50, true), Some(0x56));
        assert_eq!(scancode(10, true), Some(0x29));
    }

    #[test]
    fn layouts() {
        assert_eq!(klid_for_input_source("com.apple.keylayout.US"), Some((0x409, Match::Exact)));
        assert_eq!(klid_for_input_source("com.apple.keylayout.Romanian-Standard"), Some((0x0001_0418, Match::Exact)));
        assert_eq!(klid_for_input_source("com.apple.keylayout.Turkish"), Some((0x0001_041F, Match::Closest)));
        assert_eq!(klid_for_input_source("com.apple.keylayout.Colemak"), None);
        assert_eq!(klid_for_input_source("com.apple.inputmethod.Kotoeri"), None);
    }

    #[test]
    fn flags() {
        let m = Modifiers::from_ns_flags((1 << 20) | 0x10 | (1 << 17));
        assert!(m.command && m.right_command && !m.left_command && m.shift && !m.option);
    }
}
